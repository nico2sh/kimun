//! The items of a slot's `⋯` menu. A view adds its own items
//! ([`Workspace::view_menu_items`]); every slot then offers Zoom, "Move
//! view…" and "Close slot".

use std::rc::Rc;

use gpui_kit::{App, Context, SharedString, Window};
use kimun_notes::logic::actions::ActionShortcuts;
use kimun_notes::logic::layout_tree::{Leaf, SlotId};
use kimun_notes::logic::nav::DrawerView;

use super::Workspace;
use super::tree_view::{CLOSE_SLOT_ITEM, MOVE_VIEW_ITEM};
use crate::keymap;

/// The slot menu's item that zooms its slot.
pub(crate) const ZOOM_ITEM: &str = "Zoom";

/// What [`ZOOM_ITEM`] reads while its slot is zoomed.
pub(crate) const LEAVE_ZOOM_ITEM: &str = "Leave zoom";

/// What an item does when picked.
pub(crate) type SlotMenuRun =
    Rc<dyn Fn(&mut Workspace, SlotId, &mut Window, &mut Context<Workspace>)>;

/// One item of a slot menu.
pub(crate) struct SlotMenuItem {
    pub(crate) label: SharedString,
    pub(crate) enabled: bool,
    /// The chord that does the same, drawn at the right.
    pub(crate) chord: Option<SharedString>,
    pub(crate) run: SlotMenuRun,
}

/// One row of a slot menu.
pub(crate) enum SlotMenuEntry {
    Item(SlotMenuItem),
    Separator,
}

impl Workspace {
    /// The rows of the menu of `slot`, which shows `view`: the view's own
    /// items, a separator when there are any, then Zoom, "Move view…" and
    /// "Close slot".
    pub(crate) fn slot_menu_entries(
        &self,
        slot: SlotId,
        view: DrawerView,
        cx: &App,
    ) -> Vec<SlotMenuEntry> {
        let mut entries: Vec<SlotMenuEntry> = self
            .view_menu_items(view, cx)
            .into_iter()
            .map(SlotMenuEntry::Item)
            .collect();
        if !entries.is_empty() {
            entries.push(SlotMenuEntry::Separator);
        }
        let zoomed = self.layout.zoomed() == Some(Leaf::Slot(slot));
        entries.push(SlotMenuEntry::Item(SlotMenuItem {
            label: if zoomed { LEAVE_ZOOM_ITEM } else { ZOOM_ITEM }.into(),
            enabled: true,
            chord: keymap::chord_label(cx, &ActionShortcuts::ToggleZoom).map(Into::into),
            run: Rc::new(|ws, slot, window, cx| {
                ws.focus_slot(slot, window, cx);
                ws.toggle_zoom(window, cx);
            }),
        }));
        entries.push(SlotMenuEntry::Item(SlotMenuItem {
            label: MOVE_VIEW_ITEM.into(),
            enabled: true,
            chord: None,
            run: Rc::new(|ws, slot, window, cx| {
                ws.focus_slot(slot, window, cx);
                ws.open_move_chooser(slot, window, cx);
            }),
        }));
        entries.push(SlotMenuEntry::Item(SlotMenuItem {
            label: CLOSE_SLOT_ITEM.into(),
            enabled: !self.layout.last_on_side(slot),
            chord: None,
            run: Rc::new(|ws, slot, window, cx| ws.close_slot(slot, window, cx)),
        }));
        entries
    }

    /// The items `view` adds to the top of its slot menu. None yet.
    pub(crate) fn view_menu_items(&self, _view: DrawerView, _cx: &App) -> Vec<SlotMenuItem> {
        Vec::new()
    }
}
