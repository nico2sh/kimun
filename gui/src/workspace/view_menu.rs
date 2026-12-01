//! The items of a slot's `⋯` menu. A view adds its own items
//! ([`Workspace::view_menu_items`]); every slot then offers Zoom, "Move
//! view…" and "Close slot".

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, InteractiveElement as _, IntoElement as _, SharedString,
    Window,
};
use kimun_notes::logic::actions::ActionShortcuts;
use kimun_notes::logic::layout_tree::{Leaf, SlotId};
use kimun_notes::logic::leader_route::AskStep;
use kimun_notes::logic::nav::DrawerView;

use super::Workspace;
use super::ask::NEW_ID;
use super::tree_view::{CLOSE_SLOT_ITEM, MOVE_VIEW_ITEM};
use crate::keymap;

/// The slot menu's item that zooms its slot.
pub(crate) const ZOOM_ITEM: &str = "Zoom";

/// What [`ZOOM_ITEM`] reads while its slot is zoomed.
pub(crate) const LEAVE_ZOOM_ITEM: &str = "Leave zoom";

/// Ask's menu item that starts a new conversation, and the header's New
/// button's name and tooltip.
pub(crate) const NEW_ITEM: &str = "New conversation";

/// Ask's menu item that opens the ingest chooser.
pub(crate) const INGEST_ITEM: &str = "Ingest…";

/// Ask's menu item that starts a lint turn (wiki vaults only).
pub(crate) const LINT_ITEM: &str = "Lint wiki";

/// What an item does when picked.
pub(crate) type SlotMenuRun =
    Rc<dyn Fn(&mut Workspace, SlotId, &mut Window, &mut Context<Workspace>)>;

/// One item of a slot menu.
pub(crate) struct SlotMenuItem {
    pub(crate) label: SharedString,
    pub(crate) enabled: bool,
    /// The chord that does the same, drawn at the right.
    pub(crate) chord: Option<SharedString>,
    /// Why the item is off, shown while it is (its tooltip).
    pub(crate) tip: Option<SharedString>,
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
            tip: None,
            run: Rc::new(|ws, slot, window, cx| {
                ws.focus_slot(slot, window, cx);
                ws.toggle_zoom(window, cx);
            }),
        }));
        entries.push(SlotMenuEntry::Item(SlotMenuItem {
            label: MOVE_VIEW_ITEM.into(),
            enabled: true,
            chord: None,
            tip: None,
            run: Rc::new(|ws, slot, window, cx| {
                ws.focus_slot(slot, window, cx);
                ws.open_move_chooser(slot, window, cx);
            }),
        }));
        entries.push(SlotMenuEntry::Item(SlotMenuItem {
            label: CLOSE_SLOT_ITEM.into(),
            enabled: !self.layout.last_on_side(slot),
            chord: None,
            tip: None,
            run: Rc::new(|ws, slot, window, cx| ws.close_slot(slot, window, cx)),
        }));
        entries
    }

    /// The items `view` adds to the top of its slot menu. Only Ask has
    /// any: New, Ingest and, in a wiki vault, Lint.
    pub(crate) fn view_menu_items(&self, view: DrawerView, cx: &App) -> Vec<SlotMenuItem> {
        let (DrawerView::Ask, Some(ask)) = (view, self.ask.as_ref()) else {
            return Vec::new();
        };
        let ask = ask.read(cx);
        let actions = ask.actions(cx);
        let step = |label: &'static str,
                    enabled: bool,
                    tip: Option<&'static str>,
                    ask_step: AskStep| SlotMenuItem {
            label: label.into(),
            enabled,
            chord: None,
            tip: tip.map(Into::into),
            run: Rc::new(move |ws, slot, window, cx| {
                ws.focus_slot(slot, window, cx);
                ws.ask_step(ask_step, window, cx);
            }),
        };
        let mut items = vec![
            step(NEW_ITEM, actions.new, actions.new_tip, AskStep::New),
            step(INGEST_ITEM, actions.run, actions.run_tip, AskStep::Ingest),
        ];
        if ask.wiki() {
            items.push(step(LINT_ITEM, actions.run, actions.run_tip, AskStep::Lint));
        }
        items
    }

    /// A button `view` draws in its slot header, left of the `⋯`: the New
    /// button for Ask, nothing for the other views.
    pub(super) fn view_header_button(
        &self,
        view: DrawerView,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if view != DrawerView::Ask {
            return None;
        }
        let actions = self.ask.as_ref()?.read(cx).actions(cx);
        let tip = if actions.new { None } else { actions.new_tip };
        Some(
            Button::new(NEW_ID)
                .ghost()
                .xsmall()
                .icon(IconName::Plus)
                .accessibility_label(NEW_ITEM)
                .tooltip(tip.unwrap_or(NEW_ITEM))
                .disabled(!actions.new)
                .on_mouse_down(gpui_kit::MouseButton::Left, super::chrome::stop_press)
                .on_click(cx.listener(|ws, _: &ClickEvent, window, cx| {
                    ws.ask_step(AskStep::New, window, cx);
                }))
                .into_any_element(),
        )
    }
}
