//! Tests for dropping a view on a slot zone or a window-edge strip
//! (ADR-0054 §8): the resolution of a drop to the same steps as the move
//! chooser, with no pointer involved. A real `Workspace` in a headless
//! window.

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Modifiers, MouseButton, Point, TestAppContext, VisualTestContext, point, px,
};
use kimun_core::nfs::VaultPath;
use kimun_notes::logic::layout::{Dir, Side};
use kimun_notes::logic::layout_tree::{Focus, LayoutTree, Leaf, SlotId};
use kimun_notes::logic::nav::DrawerView;
use kimun_notes::settings::gui::GuiSettings;

use super::drop_zones::{DragFrom, DropOutcome, DropTarget, Zone, window_strip_id, zone_id};
use super::modal::ModalKind;
use super::start_tests::{Started, drive, open_started, runtime, vault_start};
use super::tests::{Shell, gui, open_shell, saved, temp_config};
use super::tree_view::{CLOSE_SLOT_ITEM, move_button_id};
use super::view_menu::SlotMenuEntry;
use super::{LayoutStore, rail_cell_id, slot_id};
use crate::shell_tree;
use crate::startup::FirstNote;
use crate::test_vault::test_vault;

/// FILES over FIND on the left (one view each), OUTLINE right of the editor.
pub(super) fn stacked_left_and_outline_right() -> GuiSettings {
    gui("[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
         { weight = 0.2, split = \"vertical\", children = [\n\
           { weight = 0.5, views = [\"files\"], shown = \"files\" },\n\
           { weight = 0.5, views = [\"find\"], shown = \"find\" },\n] },\n\
         { weight = 0.6, editor = true },\n\
         { weight = 0.2, views = [\"outline\"], shown = \"outline\" },\n]\n")
}

/// One slot left of the editor holding FILES (shown) and FIND (hidden).
fn files_over_find_hidden() -> GuiSettings {
    gui("[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
         { weight = 0.2, views = [\"files\", \"find\"], shown = \"files\" },\n\
         { weight = 0.8, editor = true },\n]\n")
}

/// One slot left of the editor holding only FILES.
fn files_alone() -> GuiSettings {
    gui("[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
         { weight = 0.2, views = [\"files\"], shown = \"files\" },\n\
         { weight = 0.8, editor = true },\n]\n")
}

fn layout(shell: &Shell, cx: &gpui_kit::App) -> LayoutTree<DrawerView> {
    shell.workspace.read(cx).layout.clone()
}

fn slots_of(shell: &Shell, side: Side, cx: &gpui_kit::App) -> Vec<SlotId> {
    shell.workspace.read(cx).side_slots(side)
}

pub(super) fn slot_of(shell: &Shell, view: DrawerView, cx: &gpui_kit::App) -> SlotId {
    layout(shell, cx).view_slot(&view).expect("view is placed")
}

/// Drop `view` on `target` as the pointer would: ask, then run.
fn drop_view(
    shell: &Shell,
    view: DrawerView,
    target: DropTarget,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> bool {
    drop_view_from(shell, view, DragFrom::Header, target, window, cx)
}

/// [`drop_view`] for a drag that started at `from`.
fn drop_view_from(
    shell: &Shell,
    view: DrawerView,
    from: DragFrom,
    target: DropTarget,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> bool {
    let allowed = shell.workspace.read(cx).drop_target_allowed(view, target);
    let ran = shell
        .workspace
        .update(cx, |w, cx| w.drop_view(view, from, target, window, cx));
    assert_eq!(allowed, ran, "highlighting and the drop agree");
    ran
}

/// The views placed in the saved layout's slots, in reading order.
fn saved_placed(path: &std::path::Path) -> Vec<Vec<DrawerView>> {
    let tree = shell_tree::restore(&saved(path), shell_tree::RESTORE_CAPS);
    tree.slots()
        .into_iter()
        .map(|s| tree.slot_views(s))
        .collect()
}

/// The centre of another slot that shows a view swaps the two: each takes
/// the other's slot, and neither slot closes.
#[gpui_kit::test]
fn centre_drop_swaps_with_the_view_shown_in_that_slot(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let files = slot_of(&shell, DrawerView::Files, cx);
        let find = slot_of(&shell, DrawerView::Find, cx);
        assert!(drop_view(
            &shell,
            DrawerView::Find,
            DropTarget::Slot(files, Zone::Centre),
            window,
            cx
        ));
        let tree = layout(&shell, cx);
        assert_eq!(tree.shown(files), Some(DrawerView::Find));
        assert_eq!(tree.slot_views(files), [DrawerView::Find]);
        assert_eq!(tree.shown(find), Some(DrawerView::Files));
        assert_eq!(tree.slot_views(find), [DrawerView::Files]);
        assert_eq!(tree.focused(), Focus::Leaf(Leaf::Slot(files)));
    })
    .unwrap();
}

/// The view a slot shows, dragged on an edge of that slot, is refused
/// whatever else the slot holds: the drop would split its own stack.
#[gpui_kit::test]
fn edge_drop_of_the_shown_view_on_its_own_slot_does_nothing(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &files_over_find_hidden(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let own = slot_of(&shell, DrawerView::Files, cx);
        let before = layout(&shell, cx);
        for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            assert!(!drop_view(
                &shell,
                DrawerView::Files,
                DropTarget::Slot(own, Zone::Edge(dir)),
                window,
                cx
            ));
        }
        assert_eq!(layout(&shell, cx), before);
    })
    .unwrap();
}

/// A view hidden in a slot can be split out on that slot's edges: it gets
/// a new slot and the view the slot shows stays.
#[gpui_kit::test]
fn edge_drop_of_a_hidden_view_on_its_own_slot_splits_it_out(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &files_over_find_hidden(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let own = slot_of(&shell, DrawerView::Find, cx);
        assert!(drop_view(
            &shell,
            DrawerView::Find,
            DropTarget::Slot(own, Zone::Edge(Dir::Down)),
            window,
            cx
        ));
        let tree = layout(&shell, cx);
        assert_eq!(tree.shown(own), Some(DrawerView::Files));
        let left = slots_of(&shell, Side::Left, cx);
        assert_eq!(left.len(), 2);
        assert_eq!(tree.shown(left[1]), Some(DrawerView::Find));
    })
    .unwrap();
}

/// A view alone in its slot has nothing to leave behind on its own edge.
#[gpui_kit::test]
fn edge_drop_of_the_only_view_of_a_slot_does_nothing(cx: &mut TestAppContext) {
    let shell = open_shell(cx, 1000., &files_alone(), "", false, LayoutStore::Off);
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let own = slot_of(&shell, DrawerView::Files, cx);
        let before = layout(&shell, cx);
        for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            assert!(!drop_view(
                &shell,
                DrawerView::Files,
                DropTarget::Slot(own, Zone::Edge(dir)),
                window,
                cx
            ));
        }
        assert_eq!(layout(&shell, cx), before);
    })
    .unwrap();
}

/// The centre of the view's own slot changes nothing.
#[gpui_kit::test]
fn centre_drop_on_own_slot_does_nothing(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &files_over_find_hidden(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let own = slot_of(&shell, DrawerView::Files, cx);
        let before = layout(&shell, cx);
        assert!(!drop_view(
            &shell,
            DrawerView::Files,
            DropTarget::Slot(own, Zone::Centre),
            window,
            cx
        ));
        assert_eq!(layout(&shell, cx), before);
    })
    .unwrap();
}

/// A view hidden in a slot is not "already there": the centre drop shows
/// it, so the zone is allowed and the drop changes the layout.
#[gpui_kit::test]
fn centre_drop_of_a_hidden_view_on_its_own_slot_shows_it(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &files_over_find_hidden(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let own = slot_of(&shell, DrawerView::Find, cx);
        assert!(drop_view(
            &shell,
            DrawerView::Find,
            DropTarget::Slot(own, Zone::Centre),
            window,
            cx
        ));
        assert_eq!(layout(&shell, cx).shown(own), Some(DrawerView::Find));
    })
    .unwrap();
}

/// While zoomed the other slots are not on screen: no drop lands.
#[gpui_kit::test]
fn drop_while_zoomed_does_nothing(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let files = slot_of(&shell, DrawerView::Files, cx);
        shell
            .workspace
            .update(cx, |w, _| w.layout.zoom(Some(Leaf::Slot(files))));
        let before = layout(&shell, cx);
        for target in [
            DropTarget::Slot(files, Zone::Edge(Dir::Down)),
            DropTarget::Slot(files, Zone::Centre),
            DropTarget::Window(Side::Right),
        ] {
            assert!(!drop_view(&shell, DrawerView::Find, target, window, cx));
        }
        assert_eq!(layout(&shell, cx), before);
    })
    .unwrap();
}

/// The window edge fills the first slot of that side, here the one kept
/// (undrawn) after its view left; the left slot FILES left closes.
#[gpui_kit::test]
fn window_edge_fills_the_kept_slot_of_an_emptied_side(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let right = slot_of(&shell, DrawerView::Outline, cx);
        shell.workspace.update(cx, |ws, _| {
            ws.layout.hide_view(&DrawerView::Outline);
        });
        assert_eq!(layout(&shell, cx).shown(right), None, "kept, undrawn");
        assert_eq!(slots_of(&shell, Side::Right, cx), [right]);

        assert!(drop_view(
            &shell,
            DrawerView::Files,
            DropTarget::Window(Side::Right),
            window,
            cx
        ));
        let tree = layout(&shell, cx);
        assert_eq!(tree.shown(right), Some(DrawerView::Files));
        assert_eq!(slots_of(&shell, Side::Right, cx), [right], "no new slot");
        assert_eq!(tree.focused(), Focus::Leaf(Leaf::Slot(right)));
    })
    .unwrap();
}

/// A side with no slot at all gets one at the editor's edge.
#[gpui_kit::test]
fn window_edge_creates_a_slot_when_the_side_has_none(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &files_over_find_hidden(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(slots_of(&shell, Side::Right, cx).is_empty());
        let old = slot_of(&shell, DrawerView::Files, cx);
        assert!(drop_view(
            &shell,
            DrawerView::Files,
            DropTarget::Window(Side::Right),
            window,
            cx
        ));
        let right = slots_of(&shell, Side::Right, cx);
        assert_eq!(right.len(), 1);
        let tree = layout(&shell, cx);
        assert_eq!(tree.shown(right[0]), Some(DrawerView::Files));
        assert_eq!(tree.shown(old), Some(DrawerView::Find));
        assert_eq!(tree.focused(), Focus::Leaf(Leaf::Slot(right[0])));

        // The left side has a drawn slot (showing FIND): FILES gets a
        // column beside the editor, not that slot.
        assert!(drop_view(
            &shell,
            DrawerView::Files,
            DropTarget::Window(Side::Left),
            window,
            cx
        ));
        let tree = layout(&shell, cx);
        assert_eq!(slots_of(&shell, Side::Left, cx).len(), 2);
        assert_eq!(tree.shown(old), Some(DrawerView::Find), "FIND kept");
    })
    .unwrap();
}

/// A side with slots stacked in a column: the strip adds a column beside
/// the editor, and no view of the stack is replaced.
#[gpui_kit::test]
fn window_edge_beside_a_stack_adds_a_column(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let files = slot_of(&shell, DrawerView::Files, cx);
        let find = slot_of(&shell, DrawerView::Find, cx);
        assert_eq!(slots_of(&shell, Side::Left, cx).len(), 2);
        assert!(drop_view(
            &shell,
            DrawerView::Outline,
            DropTarget::Window(Side::Left),
            window,
            cx
        ));
        let tree = layout(&shell, cx);
        assert_eq!(slots_of(&shell, Side::Left, cx).len(), 3);
        assert_eq!(tree.shown(files), Some(DrawerView::Files));
        assert_eq!(tree.shown(find), Some(DrawerView::Find));
        let new = tree.view_slot(&DrawerView::Outline).expect("placed");
        assert!(![files, find].contains(&new));
        assert_eq!(tree.shown(new), Some(DrawerView::Outline));
    })
    .unwrap();
}

/// A view no slot holds (a rail entry) is placed by the drop, on a zone
/// of a slot or a window edge.
#[gpui_kit::test]
fn drop_of_a_view_no_slot_holds_places_it(cx: &mut TestAppContext) {
    let shell = open_shell(cx, 1000., &files_alone(), "", false, LayoutStore::Off);
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let files = slot_of(&shell, DrawerView::Files, cx);
        assert_eq!(layout(&shell, cx).view_slot(&DrawerView::Find), None);
        assert!(drop_view(
            &shell,
            DrawerView::Find,
            DropTarget::Slot(files, Zone::Edge(Dir::Down)),
            window,
            cx
        ));
        let tree = layout(&shell, cx);
        let find = tree.view_slot(&DrawerView::Find).expect("placed");
        assert_ne!(find, files);
        assert_eq!(tree.shown(find), Some(DrawerView::Find));
        assert_eq!(tree.shown(files), Some(DrawerView::Files), "FILES stays");
        assert_eq!(tree.focused(), Focus::Leaf(Leaf::Slot(find)));

        // Another unplaced view, on a centre and on a window edge.
        assert_eq!(tree.view_slot(&DrawerView::Outline), None);
        assert!(drop_view(
            &shell,
            DrawerView::Outline,
            DropTarget::Window(Side::Right),
            window,
            cx
        ));
        let right = slots_of(&shell, Side::Right, cx);
        assert_eq!(
            layout(&shell, cx).shown(right[0]),
            Some(DrawerView::Outline)
        );
        assert!(drop_view(
            &shell,
            DrawerView::Tags,
            DropTarget::Slot(files, Zone::Centre),
            window,
            cx
        ));
        assert_eq!(
            layout(&shell, cx).shown(files),
            Some(DrawerView::Tags),
            "shown in the slot, FILES hidden there"
        );
    })
    .unwrap();
}

/// A drop is persisted: the saved layout restores the placement.
#[gpui_kit::test]
fn drop_saves_the_layout(cx: &mut TestAppContext) {
    let (_dir, path) = temp_config();
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::File(path.clone()),
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let outline = slot_of(&shell, DrawerView::Outline, cx);
        assert!(drop_view(
            &shell,
            DrawerView::Find,
            DropTarget::Slot(outline, Zone::Edge(Dir::Down)),
            window,
            cx
        ));
        window.render_frame(cx);
        assert_eq!(
            saved_placed(&path),
            [
                vec![DrawerView::Files],
                vec![DrawerView::Outline],
                vec![DrawerView::Find]
            ]
        );
    })
    .unwrap();
}

// --- Drag sources (ADR-0054 §8) ---

/// A point inside the element `id`, `dx`/`dy` from its top-left corner
/// (the centre when `None`), in a fresh frame.
fn point_in(
    shell: &Shell,
    id: impl Into<gpui_kit::ElementId>,
    offset: Option<Point<gpui_kit::Pixels>>,
    cx: &mut TestAppContext,
) -> Point<gpui_kit::Pixels> {
    let id = id.into();
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let bounds = window.find(id).bounds();
        match offset {
            Some(o) => bounds.origin + o,
            None => bounds.center(),
        }
    })
    .unwrap()
}

/// Press at `from`, then move `by` px right in small steps, the button
/// held: a drag when past the pointer threshold, else a wobble. Returns
/// the pointer's position; the button is still down.
fn press_and_move(
    shell: &Shell,
    from: Point<gpui_kit::Pixels>,
    by: f32,
    cx: &mut TestAppContext,
) -> Point<gpui_kit::Pixels> {
    let mut visual = VisualTestContext::from_window(shell.handle, cx);
    visual.simulate_mouse_move(from, None, Modifiers::default());
    visual.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    let mut at = from;
    for _ in 0..4 {
        at = point(at.x + px(by / 4.), at.y);
        visual.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
    }
    at
}

fn release(shell: &Shell, at: Point<gpui_kit::Pixels>, cx: &mut TestAppContext) {
    let mut visual = VisualTestContext::from_window(shell.handle, cx);
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
}

/// Whether the drag chip of `view` is drawn in a fresh frame (it names the
/// view the live drag carries).
fn chip_drawn(shell: &Shell, view: DrawerView, cx: &mut TestAppContext) -> bool {
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find(super::drop_zones::drag_chip_id(view))
            .is_some_and(|e| e.visible())
    })
    .unwrap()
}

/// Pressing a slot header and moving past the threshold starts a drag of
/// the view that slot shows.
#[gpui_kit::test]
fn dragging_a_header_starts_a_view_drag(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let from = files_header(&shell, cx);
    let at = press_and_move(&shell, from, 40., cx);
    assert!(cx.update(|cx| cx.has_active_drag()), "a drag is live");
    assert!(
        chip_drawn(&shell, DrawerView::Files, cx),
        "it carries FILES"
    );
    release(&shell, at, cx);
    assert!(!cx.update(|cx| cx.has_active_drag()));
}

/// Released on the header of another slot, the two views swap, as on that
/// slot's centre; the slot's own header takes no drop.
#[gpui_kit::test]
fn header_drop_swaps_with_the_view_shown_in_that_slot(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let (files, find) = cx
        .update_window(shell.handle, |_, _, cx| {
            (
                slot_of(&shell, DrawerView::Files, cx),
                slot_of(&shell, DrawerView::Find, cx),
            )
        })
        .unwrap();
    let from = point_in(&shell, "slot-find", Some(point(px(20.), px(18.))), cx);
    press_and_move(&shell, from, 40., cx);
    assert!(
        !drawn(
            &shell,
            super::drop_zones::slot_header_zone_id(DrawerView::Find),
            cx
        ),
        "a slot's own header takes no drop"
    );
    let zone = super::drop_zones::slot_header_zone_id(DrawerView::Files);
    let target = point_in(&shell, zone, None, cx);
    move_held(&shell, target, cx);
    release(&shell, target, cx);
    let tree = cx.read(|cx| layout(&shell, cx));
    assert_eq!(tree.shown(files), Some(DrawerView::Find));
    assert_eq!(tree.shown(find), Some(DrawerView::Files));
}

/// Pressing a rail cell and moving past the threshold starts a drag of
/// that view, placed or not.
#[gpui_kit::test]
fn dragging_a_rail_cell_starts_a_view_drag(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let from = point_in(&shell, rail_cell_id(DrawerView::Tags), None, cx);
    let at = press_and_move(&shell, from, 40., cx);
    assert!(cx.update(|cx| cx.has_active_drag()), "a drag is live");
    assert!(chip_drawn(&shell, DrawerView::Tags, cx), "it carries TAGS");
    release(&shell, at, cx);
}

/// A press and release on a rail cell, the pointer moving less than the
/// threshold, is still the cell's click: it toggles the view.
#[gpui_kit::test]
fn a_click_without_movement_still_activates_the_rail_cell(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let shown = |cx: &mut TestAppContext| {
        cx.read(|cx| shell.workspace.read(cx).is_shown(DrawerView::Files))
    };
    assert!(shown(cx));
    let from = point_in(&shell, rail_cell_id(DrawerView::Files), None, cx);
    let at = press_and_move(&shell, from, 1., cx);
    assert!(!cx.update(|cx| cx.has_active_drag()), "a wobble is no drag");
    release(&shell, at, cx);
    assert!(!shown(cx), "the click hid FILES");
}

/// The `⋯` button is not part of the drag source: a click opens the slot
/// menu, whose second item (after Zoom) opens the move chooser.
#[gpui_kit::test]
fn the_move_button_still_clicks(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let button = move_button_id(DrawerView::Files);
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(button, cx);
        window.render_frame(cx);
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| {
        assert!(
            shell.workspace.read(cx).move_chooser_rows(cx).is_some(),
            "the move chooser is open"
        );
    });
}

/// Pick "Close slot" in `view`'s slot menu: one `down` per item up to and
/// including it. Returns whether the item was enabled; a disabled item is
/// not reachable by `down`, so the menu is dismissed instead.
fn close_from_menu(shell: &Shell, view: DrawerView, cx: &mut TestAppContext) -> bool {
    let enabled = cx
        .update_window(shell.handle, |_, window, cx| {
            window.render_frame(cx);
            let slot = slot_of(shell, view, cx);
            let items: Vec<_> = shell
                .workspace
                .read(cx)
                .slot_menu_entries(slot, view, cx)
                .into_iter()
                .filter_map(|entry| match entry {
                    SlotMenuEntry::Item(item) => Some(item),
                    SlotMenuEntry::Separator => None,
                })
                .collect();
            let position = items
                .iter()
                .position(|item| item.label == CLOSE_SLOT_ITEM)
                .expect("the menu has Close slot");
            window.click(move_button_id(view), cx);
            window.render_frame(cx);
            if items[position].enabled {
                for _ in 0..=position {
                    window.press("down", cx);
                }
                window.press("enter", cx);
            } else {
                window.press("escape", cx);
            }
            items[position].enabled
        })
        .unwrap();
    cx.run_until_parked();
    enabled
}

/// The slot menu's "Close slot" closes that slot: its views join the slot
/// that takes over its area, hidden.
#[gpui_kit::test]
fn the_slot_menu_closes_the_slot(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let find = cx
        .update_window(shell.handle, |_, window, cx| {
            window.render_frame(cx);
            slot_of(&shell, DrawerView::Find, cx)
        })
        .unwrap();
    close_from_menu(&shell, DrawerView::Find, cx);
    shell.workspace.read_with(cx, |ws, _| {
        assert!(!ws.layout.slots().contains(&find), "FIND's slot closed");
        let files = ws.layout.view_slot(&DrawerView::Files).unwrap();
        assert_eq!(ws.layout.view_slot(&DrawerView::Find), Some(files));
        assert_eq!(ws.layout.shown(files), Some(DrawerView::Files));
    });
}

/// The last slot on its side of the editor offers no "Close slot": the
/// right slot of a layout with one slot per side stays.
#[gpui_kit::test]
fn the_last_slot_on_a_side_offers_no_close(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let before = layout_now(&shell, cx);
    assert!(!close_from_menu(&shell, DrawerView::Outline, cx));
    assert_eq!(layout_now(&shell, cx), before);
}

/// The only slot's "Close slot" is not offered: picking it changes nothing.
#[gpui_kit::test]
fn the_only_slot_offers_no_close(cx: &mut TestAppContext) {
    let shell = open_shell(cx, 1000., &files_alone(), "", false, LayoutStore::Off);
    let before = layout_now(&shell, cx);
    assert!(!close_from_menu(&shell, DrawerView::Files, cx));
    // Only the focus moved: the click on `⋯` focused the slot.
    assert_eq!(layout_now(&shell, cx), before);
}

// --- Carried over from the resolution tasks (ADR-0054 §1, §2) ---

/// FILES left of the editor, OUTLINE right of it, one view each.
fn files_left_outline_right() -> GuiSettings {
    gui("[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
         { weight = 0.2, views = [\"files\"], shown = \"files\" },\n\
         { weight = 0.6, editor = true },\n\
         { weight = 0.2, views = [\"outline\"], shown = \"outline\" },\n]\n")
}

/// The editor with OUTLINE right of it: no slot on the left at all.
fn outline_right_only() -> GuiSettings {
    gui("[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
         { weight = 0.8, editor = true },\n\
         { weight = 0.2, views = [\"outline\"], shown = \"outline\" },\n]\n")
}

/// A view alone in its slot, dropped on an edge of ANOTHER slot, moves
/// there; the slot it left, holding nothing and not the last on its side,
/// closes (§1, §2: only its own edges are refused).
#[gpui_kit::test]
fn a_lone_view_dropped_on_another_slots_edge_moves_and_its_slot_closes(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let files = slot_of(&shell, DrawerView::Files, cx);
        let find = slot_of(&shell, DrawerView::Find, cx);
        assert!(drop_view(
            &shell,
            DrawerView::Files,
            DropTarget::Slot(find, Zone::Edge(Dir::Down)),
            window,
            cx
        ));
        let tree = layout(&shell, cx);
        assert!(!tree.slots().contains(&files), "the vacated slot closed");
        let left = slots_of(&shell, Side::Left, cx);
        assert_eq!(left.len(), 2);
        assert_eq!(left[0], find);
        assert_eq!(tree.shown(left[1]), Some(DrawerView::Files));
        assert_eq!(tree.focused(), Focus::Leaf(Leaf::Slot(left[1])));
    })
    .unwrap();
}

/// The only view of the last slot on the left, dropped on an edge of the
/// right side's slot: the left slot is kept, undrawn (§1), and the right
/// side shows the view.
#[gpui_kit::test]
fn the_last_view_of_a_side_dropped_on_the_other_side_keeps_its_slot_undrawn(
    cx: &mut TestAppContext,
) {
    let shell = open_shell(
        cx,
        1000.,
        &files_left_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let files = slot_of(&shell, DrawerView::Files, cx);
        let outline = slot_of(&shell, DrawerView::Outline, cx);
        assert!(drop_view(
            &shell,
            DrawerView::Files,
            DropTarget::Slot(outline, Zone::Edge(Dir::Down)),
            window,
            cx
        ));
        let tree = layout(&shell, cx);
        assert_eq!(slots_of(&shell, Side::Left, cx), [files], "kept");
        assert_eq!(tree.shown(files), None, "undrawn");
        assert!(tree.slot_views(files).is_empty());
        let right = slots_of(&shell, Side::Right, cx);
        assert_eq!(right.len(), 2);
        assert_eq!(tree.shown(right[1]), Some(DrawerView::Files));
        window.render_frame(cx);
        assert!(
            window.try_find("slot-files").is_some(),
            "drawn on the right"
        );
    })
    .unwrap();
}

/// A window-edge drop on the left, with no slot on the left at all, makes
/// one there holding the view.
#[gpui_kit::test]
fn window_edge_creates_a_left_slot_when_the_side_has_none(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &outline_right_only(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(slots_of(&shell, Side::Left, cx).is_empty());
        assert!(drop_view(
            &shell,
            DrawerView::Files,
            DropTarget::Window(Side::Left),
            window,
            cx
        ));
        let left = slots_of(&shell, Side::Left, cx);
        assert_eq!(left.len(), 1);
        let tree = layout(&shell, cx);
        assert_eq!(tree.shown(left[0]), Some(DrawerView::Files));
        assert_eq!(tree.focused(), Focus::Leaf(Leaf::Slot(left[0])));
        assert_eq!(
            slots_of(&shell, Side::Right, cx).len(),
            1,
            "right untouched"
        );
    })
    .unwrap();
}

// --- The zone layer (ADR-0054 §8) ---

const EDGES: [Dir; 4] = [Dir::Up, Dir::Down, Dir::Left, Dir::Right];

/// Whether the element `id` is drawn in a fresh frame.
fn drawn(shell: &Shell, id: impl Into<gpui_kit::ElementId>, cx: &mut TestAppContext) -> bool {
    let id = id.into();
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some_and(|e| e.visible())
    })
    .unwrap()
}

/// The point on FILES's header a press grabs (clear of the `⋯` button).
fn files_header(shell: &Shell, cx: &mut TestAppContext) -> Point<gpui_kit::Pixels> {
    point_in(shell, "slot-files", Some(point(px(20.), px(18.))), cx)
}

/// Start a drag at `from` and hold the pointer over the element `to`.
/// Returns where the pointer is; the button is still down.
fn drag_onto(
    shell: &Shell,
    from: Point<gpui_kit::Pixels>,
    to: impl Into<gpui_kit::ElementId>,
    cx: &mut TestAppContext,
) -> Point<gpui_kit::Pixels> {
    press_and_move(shell, from, 40., cx);
    assert!(cx.update(|cx| cx.has_active_drag()), "a drag is live");
    let target = point_in(shell, to, None, cx);
    move_held(shell, target, cx);
    target
}

/// Move the pointer to `to`, the button held.
fn move_held(shell: &Shell, to: Point<gpui_kit::Pixels>, cx: &mut TestAppContext) {
    let mut visual = VisualTestContext::from_window(shell.handle, cx);
    visual.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.update_window(shell.handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
}

fn press_key(shell: &Shell, key: &str, cx: &mut TestAppContext) {
    cx.update_window(shell.handle, |_, window, cx| window.press(key, cx))
        .unwrap();
    cx.run_until_parked();
}

/// Every slot with its views and the one it shows, and the zoom: the
/// arrangement a drop would change. Not the focus: the press that starts
/// a drag gives its slot the keyboard, as any press does.
type Arrangement = (
    Vec<(SlotId, Vec<DrawerView>, Option<DrawerView>)>,
    Option<Leaf>,
);

fn layout_now(shell: &Shell, cx: &mut TestAppContext) -> Arrangement {
    cx.read(|cx| {
        let tree = layout(shell, cx);
        let slots = tree
            .slots()
            .into_iter()
            .map(|s| (s, tree.slot_views(s), tree.shown(s)))
            .collect();
        (slots, tree.zoomed())
    })
}

/// The zones are drawn while a view is dragged and gone once it is
/// released: every other drawn slot's centre and edges, and the
/// window-edge strip of a side that can take the view.
#[gpui_kit::test]
fn zones_show_only_while_dragging(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let all = |cx: &mut TestAppContext| {
        let mut ids = vec![
            zone_id(DrawerView::Find, Zone::Centre),
            zone_id(DrawerView::Outline, Zone::Centre),
            window_strip_id(Side::Right),
        ];
        for dir in EDGES {
            ids.push(zone_id(DrawerView::Find, Zone::Edge(dir)));
            ids.push(zone_id(DrawerView::Outline, Zone::Edge(dir)));
        }
        ids.into_iter()
            .map(|id| (id.clone(), drawn(&shell, id, cx)))
            .collect::<Vec<_>>()
    };
    assert!(all(cx).iter().all(|(_, d)| !d), "no zone before a drag");
    let before = layout_now(&shell, cx);

    let from = files_header(&shell, cx);
    let at = press_and_move(&shell, from, 40., cx);
    for (id, d) in all(cx) {
        assert!(d, "{id} is drawn during the drag");
    }
    release(&shell, at, cx);
    assert!(all(cx).iter().all(|(_, d)| !d), "no zone after the release");
    assert_eq!(layout_now(&shell, cx), before, "released off a zone");
}

/// Releasing the pointer on an edge zone of another slot puts the view in
/// a new slot on that side of it; the slot it left closes, the keyboard
/// follows it.
#[gpui_kit::test]
fn dropping_on_a_slot_edge_places_the_view_there(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let (files, outline) = cx.read(|cx| {
        (
            slot_of(&shell, DrawerView::Files, cx),
            slot_of(&shell, DrawerView::Outline, cx),
        )
    });
    let from = files_header(&shell, cx);
    let at = drag_onto(
        &shell,
        from,
        zone_id(DrawerView::Outline, Zone::Edge(Dir::Down)),
        cx,
    );
    release(&shell, at, cx);
    assert!(!cx.update(|cx| cx.has_active_drag()));
    cx.read(|cx| {
        let tree = layout(&shell, cx);
        assert!(!tree.slots().contains(&files), "the vacated slot closed");
        let right = slots_of(&shell, Side::Right, cx);
        assert_eq!(right.len(), 2);
        assert_eq!(right[0], outline);
        assert_eq!(tree.shown(right[1]), Some(DrawerView::Files));
        assert_eq!(tree.focused(), Focus::Leaf(Leaf::Slot(right[1])));
    });
}

/// A zone where a drop would change nothing is not drawn, so it never
/// highlights and a release there does nothing: the centre of the view's
/// own slot, its edges, and the window edge whose first slot holds it.
#[gpui_kit::test]
fn a_disallowed_zone_is_not_drawn(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &files_over_find_hidden(),
        "",
        false,
        LayoutStore::Off,
    );
    let before = layout_now(&shell, cx);
    let from = files_header(&shell, cx);
    press_and_move(&shell, from, 40., cx);
    assert!(!drawn(&shell, zone_id(DrawerView::Files, Zone::Centre), cx));
    assert!(!drawn(&shell, window_strip_id(Side::Left), cx));
    for dir in EDGES {
        assert!(!drawn(
            &shell,
            zone_id(DrawerView::Files, Zone::Edge(dir)),
            cx
        ));
    }
    assert!(drawn(&shell, window_strip_id(Side::Right), cx));
    let centre = point_in(&shell, "slot-files", None, cx);
    move_held(&shell, centre, cx);
    release(&shell, centre, cx);
    assert_eq!(layout_now(&shell, cx), before);
}

/// Esc while dragging ends the drag: the zones go, and the release that
/// follows, over what was a zone, changes nothing.
#[gpui_kit::test]
fn escape_cancels_the_drag_and_changes_nothing(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let before = layout_now(&shell, cx);
    let zone = zone_id(DrawerView::Outline, Zone::Edge(Dir::Down));
    let from = files_header(&shell, cx);
    let at = drag_onto(&shell, from, zone.clone(), cx);
    press_key(&shell, "escape", cx);
    assert!(!cx.update(|cx| cx.has_active_drag()), "Esc ended the drag");
    assert!(!drawn(&shell, zone, cx), "the zones are gone");
    release(&shell, at, cx);
    assert_eq!(layout_now(&shell, cx), before);
}

/// The palette opening mid-drag (a modal) ends the drag: the zones go and
/// the release changes nothing.
#[gpui_kit::test]
fn opening_the_palette_mid_drag_cancels(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let before = layout_now(&shell, cx);
    let zone = zone_id(DrawerView::Outline, Zone::Edge(Dir::Down));
    let from = files_header(&shell, cx);
    let at = drag_onto(&shell, from, zone.clone(), cx);
    press_key(&shell, "ctrl-shift-p", cx);
    let workspace = shell.workspace.clone();
    let shown = cx
        .update_window(shell.handle, |_, window, cx| {
            window.render_frame(cx);
            workspace.update(cx, |w, cx| w.open_modal(window, cx))
        })
        .unwrap();
    assert_eq!(shown, Some(ModalKind::Palette), "the palette opened");
    assert!(!cx.update(|cx| cx.has_active_drag()), "the drag ended");
    assert!(!drawn(&shell, zone, cx), "the zones are gone");
    release(&shell, at, cx);
    assert_eq!(layout_now(&shell, cx), before);
}

/// The leader armed mid-drag (it takes the keys that follow) ends the
/// drag: the zones go and the release changes nothing.
#[gpui_kit::test]
fn arming_the_leader_mid_drag_cancels(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let before = layout_now(&shell, cx);
    let zone = zone_id(DrawerView::Outline, Zone::Edge(Dir::Down));
    let from = files_header(&shell, cx);
    let at = drag_onto(&shell, from, zone.clone(), cx);
    press_key(&shell, "ctrl-shift-b", cx);
    assert!(
        cx.read(|cx| shell.workspace.read(cx).leader.is_pending()),
        "the leader armed"
    );
    assert!(!cx.update(|cx| cx.has_active_drag()), "the drag ended");
    assert!(!drawn(&shell, zone, cx), "the zones are gone");
    release(&shell, at, cx);
    assert_eq!(layout_now(&shell, cx), before);
}

/// While zoomed only the zoomed slot is on screen: a drag shows no zone.
#[gpui_kit::test]
fn zones_do_not_show_while_zoomed(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &files_over_find_hidden(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        let files = slot_of(&shell, DrawerView::Files, cx);
        shell.workspace.update(cx, |w, cx| {
            w.focus_slot(files, window, cx);
            w.toggle_zoom(window, cx);
        });
        window.render_frame(cx);
    })
    .unwrap();
    assert!(layout_now(&shell, cx).1.is_some(), "zoomed");
    let before = layout_now(&shell, cx);
    let from = files_header(&shell, cx);
    let at = press_and_move(&shell, from, 40., cx);
    assert!(cx.update(|cx| cx.has_active_drag()), "a drag is live");
    for dir in EDGES {
        assert!(!drawn(
            &shell,
            zone_id(DrawerView::Files, Zone::Edge(dir)),
            cx
        ));
    }
    assert!(!drawn(&shell, window_strip_id(Side::Right), cx));
    release(&shell, at, cx);
    assert_eq!(layout_now(&shell, cx), before);
}

/// A divider's drag is not a view's: no zone, even right after a view's
/// drag ended.
#[gpui_kit::test]
fn a_divider_drag_shows_no_zones(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let from = files_header(&shell, cx);
    let at = press_and_move(&shell, from, 40., cx);
    release(&shell, at, cx);
    let divider = point_in(&shell, "divider-slot-0", None, cx);
    let at = press_and_move(&shell, divider, 40., cx);
    assert!(cx.update(|cx| cx.has_active_drag()), "the divider drags");
    assert!(!drawn(
        &shell,
        zone_id(DrawerView::Outline, Zone::Centre),
        cx
    ));
    assert!(!drawn(&shell, window_strip_id(Side::Right), cx));
    release(&shell, at, cx);
}

/// A rail cell's drag released back on the cell is no click: the view's
/// visibility is unchanged.
#[gpui_kit::test]
fn releasing_a_rail_drag_does_not_click_the_rail_cell(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let shown = |cx: &mut TestAppContext| {
        cx.read(|cx| shell.workspace.read(cx).is_shown(DrawerView::Files))
    };
    assert!(shown(cx));
    let before = layout_now(&shell, cx);
    let from = point_in(&shell, rail_cell_id(DrawerView::Files), None, cx);
    press_and_move(&shell, from, 40., cx);
    assert!(cx.update(|cx| cx.has_active_drag()), "a drag is live");
    move_held(&shell, from, cx);
    release(&shell, from, cx);
    assert!(shown(cx), "no click: FILES still shown");
    assert_eq!(layout_now(&shell, cx), before);
}

/// A header's drag released on that same header changes nothing: the
/// header is not a zone, even of a slot whose edges take the view.
#[gpui_kit::test]
fn a_header_drag_released_on_its_own_header_changes_nothing(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &files_over_find_hidden(),
        "",
        false,
        LayoutStore::Off,
    );
    let before = layout_now(&shell, cx);
    let from = files_header(&shell, cx);
    press_and_move(&shell, from, 40., cx);
    assert!(cx.update(|cx| cx.has_active_drag()), "a drag is live");
    move_held(&shell, from, cx);
    release(&shell, from, cx);
    assert_eq!(layout_now(&shell, cx), before);
}

fn shell_of(started: &Started) -> Shell {
    Shell {
        handle: started.handle,
        workspace: started.workspace.clone(),
    }
}

/// A dialog cancelled through the kit (a click on the quick note's
/// overlay, which no workspace code sees) leaves no
/// trace on a later drag: the zones are drawn again. The workspace's
/// remembered modal kind can outlive its dialog; only an open dialog
/// counts.
#[gpui_kit::test]
fn zones_show_after_a_cancelled_dialog(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = rt.block_on(test_vault(&[("a.md", "alpha")], &[]));
    let started = open_started(
        cx,
        vault_start(&v, FirstNote::Note(VaultPath::new("a.md"))),
        v.settings.clone(),
    );
    drive(&rt, cx, |cx| {
        started.text(cx) == "alpha" && !started.indexing(cx)
    });
    press_key(&shell_of(&started), "ctrl-shift-w", cx);
    assert_eq!(started.shown_modal(cx), Some(ModalKind::QuickNote));
    // A click on the overlay: the kit's own cancel, which no workspace
    // code sees.
    {
        let mut visual = VisualTestContext::from_window(started.handle, cx);
        visual.simulate_click(point(px(990.), px(400.)), Modifiers::default());
    }
    started.settle_dialog(cx);
    assert_eq!(started.shown_modal(cx), None, "the kit closed it");

    let shell = shell_of(&started);
    let header = files_header(&shell, cx);
    let at = press_and_move(&shell, header, 40., cx);
    assert!(cx.update(|cx| cx.has_active_drag()), "a drag is live");
    assert!(
        drawn(&shell, window_strip_id(Side::Right), cx),
        "the zones are drawn"
    );
    release(&shell, at, cx);
}

// ── Making room (a placement that makes a slot keeps it visible) ──────

/// The user's layout: FILES left, the editor, and one slot right holding
/// ASK, FIND and OUTLINE (OUTLINE shown), weighted `left : editor : right`.
fn files_editor_three_right(left: f64, editor: f64, right: f64) -> GuiSettings {
    gui(&format!(
        "[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
         {{ weight = {left}, views = [\"files\"], shown = \"files\" }},\n\
         {{ weight = {editor}, editor = true }},\n\
         {{ weight = {right}, views = [\"ask\", \"find\", \"outline\"], shown = \"outline\" }},\n]\n"
    ))
}

/// Drop FIND on FILES' Down edge, then ASK on FILES' Right edge (the
/// user's steps). Both drops are handled.
fn find_below_then_ask_right_of_files(
    shell: &Shell,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    window.render_frame(cx);
    let files = slot_of(shell, DrawerView::Files, cx);
    assert!(drop_view(
        shell,
        DrawerView::Find,
        DropTarget::Slot(files, Zone::Edge(Dir::Down)),
        window,
        cx
    ));
    window.render_frame(cx);
    assert!(drop_view(
        shell,
        DrawerView::Ask,
        DropTarget::Slot(files, Zone::Edge(Dir::Right)),
        window,
        cx
    ));
    window.render_frame(cx);
}

/// Every leaf of the layout is on screen: nothing collapsed, each view's
/// slot and the editor visible.
fn assert_all_visible(shell: &Shell, views: &[DrawerView], cx: &gpui_kit::App) {
    let w = shell.workspace.read(cx);
    assert!(w.collapsed.is_empty(), "collapsed: {:?}", w.collapsed);
    for view in views {
        let slot = w.layout.view_slot(view).expect("placed");
        assert!(w.leaf_visible(Leaf::Slot(slot)), "{view:?} is visible");
    }
    assert!(w.leaf_visible(Leaf::Editor));
}

/// The user's report: FIND below FILES, then ASK right of FILES. The left
/// column's 0.2 cannot hold FILES and ASK side by side, so the placement
/// makes room: at 1000 px and at 1400 px both new slots are visible, and
/// OUTLINE and the editor still are. The keyboard is on ASK; saved.
#[gpui_kit::test]
fn ask_dropped_right_of_files_is_visible(cx: &mut TestAppContext) {
    for width in [1000., 1400.] {
        let (_dir, path) = temp_config();
        let shell = open_shell(
            cx,
            width,
            &files_editor_three_right(0.2, 0.6, 0.2),
            "",
            false,
            LayoutStore::File(path.clone()),
        );
        cx.update_window(shell.handle, |_, window, cx| {
            find_below_then_ask_right_of_files(&shell, window, cx);
            assert_all_visible(
                &shell,
                &[
                    DrawerView::Files,
                    DrawerView::Find,
                    DrawerView::Ask,
                    DrawerView::Outline,
                ],
                cx,
            );
            assert!(
                window.try_find(slot_id(DrawerView::Ask)).is_some(),
                "{width}"
            );
            let ask = slot_of(&shell, DrawerView::Ask, cx);
            assert_eq!(layout(&shell, cx).focused(), Focus::Leaf(Leaf::Slot(ask)));
            assert_eq!(
                saved_placed(&path),
                [
                    vec![DrawerView::Files],
                    vec![DrawerView::Ask],
                    vec![DrawerView::Find],
                    vec![DrawerView::Outline],
                ],
                "{width}"
            );
        })
        .unwrap();
    }
}

/// At 700 px the left column cannot sit beside the editor with FILES and
/// ASK side by side at all: the drop changes nothing (the layout, the
/// keyboard, the saved layout) and says so.
#[gpui_kit::test]
fn a_placement_that_cannot_fit_changes_nothing_and_says_so(cx: &mut TestAppContext) {
    let (_dir, path) = temp_config();
    let shell = open_shell(
        cx,
        700.,
        &files_editor_three_right(0.2, 0.6, 0.2),
        "",
        false,
        LayoutStore::File(path.clone()),
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let files = slot_of(&shell, DrawerView::Files, cx);
        assert!(drop_view(
            &shell,
            DrawerView::Find,
            DropTarget::Slot(files, Zone::Edge(Dir::Down)),
            window,
            cx
        ));
        window.render_frame(cx);
        let before = layout(&shell, cx);
        let saved_before = saved_placed(&path);
        assert!(drop_view(
            &shell,
            DrawerView::Ask,
            DropTarget::Slot(files, Zone::Edge(Dir::Right)),
            window,
            cx
        ));
        window.render_frame(cx);
        assert_eq!(layout(&shell, cx), before, "nothing changed");
        assert_eq!(saved_placed(&path), saved_before, "nothing saved");
        assert_eq!(
            shell.workspace.read(cx).last_flash(),
            Some(("No room for Ask here", false))
        );
        assert_all_visible(
            &shell,
            &[DrawerView::Files, DrawerView::Find, DrawerView::Outline],
            cx,
        );
    })
    .unwrap();
}

/// The editor sits just above its minimum and the right slot has plenty:
/// the room comes from what each cell has above its minimum, so the
/// editor never goes under its minimum.
#[gpui_kit::test]
fn making_room_never_shrinks_the_editor_below_its_minimum(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &files_editor_three_right(0.2, 0.35, 0.45),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        find_below_then_ask_right_of_files(&shell, window, cx);
        assert_all_visible(
            &shell,
            &[
                DrawerView::Files,
                DrawerView::Find,
                DrawerView::Ask,
                DrawerView::Outline,
            ],
            cx,
        );
        let w = shell.workspace.read(cx);
        let group = Leaf::Editor;
        let fit = w.fit(window);
        let width = fit
            .rects
            .iter()
            .find(|(leaf, _)| *leaf == group)
            .map(|(_, rect)| rect.width())
            .expect("the editor has a rectangle");
        assert!(
            width >= f64::from(crate::shell_layout::EDITOR_MIN_REMS),
            "the editor is {width} rems wide"
        );
    })
    .unwrap();
}

/// FILES and TAGS side by side in the left cell (its own horizontal
/// split), weighted `left`, and the editor. ASK is placed nowhere.
fn files_beside_tags(left: f64) -> GuiSettings {
    gui(&format!(
        "[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
         {{ weight = {left}, split = \"horizontal\", children = [\n\
           {{ weight = 0.5, views = [\"files\"], shown = \"files\" }},\n\
           {{ weight = 0.5, views = [\"tags\"], shown = \"tags\" }},\n] }},\n\
         {{ weight = {editor}, editor = true }},\n]\n",
        editor = 1.0 - left
    ))
}

/// ASK dropped on FILES' Right edge joins the cell's split between FILES
/// and TAGS. The split then holds ASK but not TAGS, so TAGS (visible
/// before) collapses, not the new slot: room is made for TAGS too, and
/// FILES, ASK, TAGS and the editor are all visible.
#[gpui_kit::test]
fn placing_between_two_slots_of_a_column_makes_room_for_both(cx: &mut TestAppContext) {
    for (width, left) in [(1000., 0.5), (1400., 0.35)] {
        let shell = open_shell(
            cx,
            width,
            &files_beside_tags(left),
            "",
            false,
            LayoutStore::Off,
        );
        cx.update_window(shell.handle, |_, window, cx| {
            window.render_frame(cx);
            let files = slot_of(&shell, DrawerView::Files, cx);
            assert!(drop_view(
                &shell,
                DrawerView::Ask,
                DropTarget::Slot(files, Zone::Edge(Dir::Right)),
                window,
                cx
            ));
            window.render_frame(cx);
            assert_eq!(shell.workspace.read(cx).last_flash(), None, "{width}");
            assert_all_visible(
                &shell,
                &[DrawerView::Files, DrawerView::Ask, DrawerView::Tags],
                cx,
            );
        })
        .unwrap();
    }
}

/// A window-edge drop on a side with no slot makes a slot through the
/// same helper: at 600 px the new slot beside the editor would collapse
/// OUTLINE, so nothing changes and a flash says so.
#[gpui_kit::test]
fn a_window_edge_drop_that_cannot_fit_changes_nothing_and_says_so(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        600.,
        &gui("[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
              { weight = 0.8, editor = true },\n\
              { weight = 0.2, views = [\"outline\"], shown = \"outline\" },\n]\n"),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(slots_of(&shell, Side::Left, cx).is_empty());
        let before = layout(&shell, cx);
        assert!(drop_view(
            &shell,
            DrawerView::Find,
            DropTarget::Window(Side::Left),
            window,
            cx
        ));
        window.render_frame(cx);
        assert_eq!(layout(&shell, cx), before, "nothing changed");
        assert_eq!(
            shell.workspace.read(cx).last_flash(),
            Some(("No room for Find here", false))
        );
        assert_all_visible(&shell, &[DrawerView::Outline], cx);
    })
    .unwrap();
}

/// A view's drag released where no zone is drawn runs no drop; the next
/// frame still forgets it, so no stale drag outlives it.
#[gpui_kit::test]
fn a_drag_released_off_every_zone_is_forgotten_on_the_next_frame(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &files_over_find_hidden(),
        "",
        false,
        LayoutStore::Off,
    );
    let before = layout_now(&shell, cx);
    let from = files_header(&shell, cx);
    let at = press_and_move(&shell, from, 40., cx);
    assert!(
        shell.workspace.read_with(cx, |w, _| w.drag.is_some()),
        "the drag is recorded"
    );
    // Over the editor text: no zone there.
    let off = point(px(900.), px(500.));
    move_held(&shell, off, cx);
    release(&shell, off, cx);
    let _ = at;
    cx.update_window(shell.handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    assert!(
        shell.workspace.read_with(cx, |w, _| w.drag.is_none()),
        "the dead drag is dropped"
    );
    assert_eq!(layout_now(&shell, cx), before);
}

/// A rail drag on the centre of a slot replaces the view shown there: that
/// view is unplaced (back to the rail only), not kept hidden in the slot.
#[gpui_kit::test]
fn rail_drag_on_a_centre_unplaces_the_replaced_view(cx: &mut TestAppContext) {
    let shell = open_shell(cx, 1000., &files_alone(), "", false, LayoutStore::Off);
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let slot = slot_of(&shell, DrawerView::Files, cx);
        assert!(drop_view_from(
            &shell,
            DrawerView::Find,
            DragFrom::Rail,
            DropTarget::Slot(slot, Zone::Centre),
            window,
            cx
        ));
        let tree = layout(&shell, cx);
        assert_eq!(tree.shown(slot), Some(DrawerView::Find));
        assert_eq!(tree.slot_views(slot), [DrawerView::Find]);
        assert_eq!(tree.view_slot(&DrawerView::Files), None, "back to the rail");
        // Files, from the rail again, can split out like any other view.
        assert!(drop_view_from(
            &shell,
            DrawerView::Files,
            DragFrom::Rail,
            DropTarget::Slot(slot, Zone::Edge(Dir::Down)),
            window,
            cx
        ));
        let tree = layout(&shell, cx);
        assert_eq!(tree.shown(slot), Some(DrawerView::Find));
        assert!(tree.view_slot(&DrawerView::Files).is_some());
    })
    .unwrap();
}

/// A rail drag of a view hidden in another slot replaces too, and the slot
/// it left keeps what it still holds.
#[gpui_kit::test]
fn rail_drag_of_a_placed_view_replaces_and_leaves_its_slot(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let files = slot_of(&shell, DrawerView::Files, cx);
        assert!(drop_view_from(
            &shell,
            DrawerView::Outline,
            DragFrom::Rail,
            DropTarget::Slot(files, Zone::Centre),
            window,
            cx
        ));
        let tree = layout(&shell, cx);
        assert_eq!(tree.shown(files), Some(DrawerView::Outline));
        assert_eq!(tree.slot_views(files), [DrawerView::Outline]);
        assert_eq!(tree.view_slot(&DrawerView::Files), None);
    })
    .unwrap();
}

/// A swap made while a slot is zoomed (by the chooser or a chord; a drop
/// is refused then) keeps the zoom on the view, as when its slot closes.
#[gpui_kit::test]
fn a_swap_keeps_the_zoom_on_the_moved_view(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let files = slot_of(&shell, DrawerView::Files, cx);
        let find = slot_of(&shell, DrawerView::Find, cx);
        shell.workspace.update(cx, |ws, cx| {
            ws.layout.zoom(Some(Leaf::Slot(find)));
            assert!(ws.move_into(DrawerView::Find, files, window, cx));
        });
        let tree = layout(&shell, cx);
        assert_eq!(tree.shown(files), Some(DrawerView::Find));
        assert_eq!(tree.shown(find), Some(DrawerView::Files));
        assert_eq!(tree.zoomed(), Some(Leaf::Slot(files)));
    })
    .unwrap();
}

/// What a drop would do, worked out without doing it: a header drag
/// swaps with the view shown, a rail drag replaces it, an edge makes a
/// slot.
#[gpui_kit::test]
fn the_outcome_of_a_drop_is_worked_out_without_changing_anything(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let files = slot_of(&shell, DrawerView::Files, cx);
        let before = layout(&shell, cx);
        let centre = DropTarget::Slot(files, Zone::Centre);
        let edge = DropTarget::Slot(files, Zone::Edge(Dir::Right));
        let outcome =
            |from, view, target, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
                shell
                    .workspace
                    .update(cx, |ws, _| ws.drop_outcome(view, from, target, window))
            };
        assert_eq!(
            outcome(DragFrom::Header, DrawerView::Find, centre, window, cx),
            DropOutcome::Swap(DrawerView::Files)
        );
        assert_eq!(
            outcome(DragFrom::Rail, DrawerView::Find, centre, window, cx),
            DropOutcome::Replace(DrawerView::Files)
        );
        assert_eq!(
            outcome(DragFrom::Header, DrawerView::Find, edge, window, cx),
            DropOutcome::NewSlot(Dir::Right)
        );
        assert_eq!(layout(&shell, cx), before, "nothing changed");
    })
    .unwrap();
}

/// A drop that cannot fit says so before the release, and changes nothing.
#[gpui_kit::test]
fn the_outcome_says_when_there_is_no_room(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        600.,
        &gui("[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
              { weight = 0.8, editor = true },\n\
              { weight = 0.2, views = [\"outline\"], shown = \"outline\" },\n]\n"),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        let before = layout(&shell, cx);
        let outcome = shell.workspace.update(cx, |ws, _| {
            ws.drop_outcome(
                DrawerView::Find,
                DragFrom::Rail,
                DropTarget::Window(Side::Left),
                window,
            )
        });
        assert_eq!(outcome, DropOutcome::NoRoom(DrawerView::Find));
        assert_eq!(outcome.label(), "No room for Find here");
        assert_eq!(layout(&shell, cx), before, "nothing changed");
    })
    .unwrap();
}

/// While a view is dragged each drawn zone knows its outcome; they go with
/// the drag.
#[gpui_kit::test]
fn zones_know_their_outcome_while_a_drag_lives(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    assert!(
        shell
            .workspace
            .read_with(cx, |ws, _| ws.drop_outcomes.is_empty())
    );
    let from = files_header(&shell, cx);
    press_and_move(&shell, from, 40., cx);
    let files = cx
        .update_window(shell.handle, |_, _, cx| {
            slot_of(&shell, DrawerView::Files, cx)
        })
        .unwrap();
    let find = cx
        .update_window(shell.handle, |_, _, cx| {
            slot_of(&shell, DrawerView::Find, cx)
        })
        .unwrap();
    shell.workspace.read_with(cx, |ws, _| {
        assert_eq!(
            ws.drop_outcomes.get(&DropTarget::Slot(find, Zone::Centre)),
            Some(&DropOutcome::Swap(DrawerView::Find))
        );
        assert!(
            !ws.drop_outcomes
                .contains_key(&DropTarget::Slot(files, Zone::Centre)),
            "a zone that is not drawn has none"
        );
    });
}

/// The zone the drag is over is remembered for its label, and forgotten when
/// the pointer leaves it and when the drag ends.
#[gpui_kit::test]
fn the_zone_under_the_drag_is_remembered_for_its_label(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let find = cx
        .update_window(shell.handle, |_, _, cx| {
            slot_of(&shell, DrawerView::Find, cx)
        })
        .unwrap();
    let hovered = |cx: &mut TestAppContext| shell.workspace.read_with(cx, |ws, _| ws.hovered_zone);
    let from = files_header(&shell, cx);
    press_and_move(&shell, from, 40., cx);
    let centre = point_in(&shell, zone_id(DrawerView::Find, Zone::Centre), None, cx);
    move_held(&shell, centre, cx);
    assert_eq!(hovered(cx), Some(DropTarget::Slot(find, Zone::Centre)));
    let off = point_in(&shell, "slot-files", None, cx);
    move_held(&shell, off, cx);
    assert_eq!(hovered(cx), None, "left the zone");
    move_held(&shell, centre, cx);
    release(&shell, centre, cx);
    assert_eq!(hovered(cx), None, "the drag ended");
}

/// A strip whose side has a kept-empty slot fills it, so its outcome is
/// never "no room", however narrow the window.
#[gpui_kit::test]
fn the_outcome_of_filling_a_kept_empty_slot_needs_no_room(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        400.,
        &gui("[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
              { weight = 0.8, editor = true },\n\
              { weight = 0.2, views = [\"outline\"], shown = \"outline\" },\n]\n"),
        "",
        false,
        LayoutStore::Off,
    );
    cx.update_window(shell.handle, |_, window, cx| {
        window.render_frame(cx);
        shell.workspace.update(cx, |ws, _| {
            ws.layout.hide_view(&DrawerView::Outline);
        });
        let outcome = shell.workspace.update(cx, |ws, _| {
            ws.drop_outcome(
                DrawerView::Find,
                DragFrom::Header,
                DropTarget::Window(Side::Right),
                window,
            )
        });
        assert_eq!(outcome, DropOutcome::AtEdge(Side::Right));
    })
    .unwrap();
}

// --- Dragging an editor group by its header (ADR-0058) ---

mod group_drag {
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Bounds, Pixels, TestAppContext, point, px};
    use kimun_core::nfs::VaultPath;
    use kimun_notes::logic::editor_region::{EditorRegion, GroupShape, TabId};
    use kimun_notes::logic::layout::{Dir, Side};
    use kimun_notes::logic::layout_tree::{Axis, Focus, GroupId, Leaf};
    use kimun_notes::logic::nav::DrawerView;
    use tokio::runtime::Runtime;

    use super::super::drop_zones::{
        DropTarget, GROUP_DRAG_CHIP_ID, Zone, group_zone_id, window_strip_id, zone_id,
    };
    use super::super::group_header::{GROUP_HEADER_ID, GROUP_ID, group_element};
    use super::super::rail_cell_id;
    use super::super::start_tests::{Started, drive, open_started, runtime, vault_start};
    use super::super::tab_strip::{TAB_NEW_DROP_ID, TAB_STRIP_ID, tab_drop_id};
    use super::{
        EDGES, drag_onto, drawn, move_held, point_in, press_and_move, press_key, release, shell_of,
    };
    use crate::startup::FirstNote;
    use crate::test_vault::{TestVault, test_vault};

    const NOTES: &[(&str, &str)] = &[
        ("a.md", "alpha"),
        ("b.md", "beta"),
        ("c.md", "gamma"),
        ("d.md", "delta"),
    ];

    fn path(p: &str) -> VaultPath {
        VaultPath::new(p)
    }

    /// A vault holding [`NOTES`], started on `a.md` in the first group.
    fn started(cx: &mut TestAppContext, rt: &Runtime) -> (TestVault, Started) {
        let v = rt.block_on(test_vault(NOTES, &[]));
        let started = open_started(
            cx,
            vault_start(&v, FirstNote::Note(path("a.md"))),
            v.settings.clone(),
        );
        drive(rt, cx, |cx| {
            started.text(cx) == "alpha" && !started.indexing(cx)
        });
        (v, started)
    }

    fn region(s: &Started, cx: &TestAppContext) -> EditorRegion {
        cx.read(|cx| s.workspace.read(cx).layout.region().clone())
    }

    fn note_in(s: &Started, group: GroupId, cx: &TestAppContext) -> Option<VaultPath> {
        cx.read(|cx| {
            s.workspace
                .read(cx)
                .state(group)
                .and_then(|st| st.notes.as_ref())
                .and_then(|h| h.note.clone())
        })
    }

    fn text_in(s: &Started, group: GroupId, cx: &TestAppContext) -> String {
        cx.read(|cx| {
            let editor = s.workspace.read(cx).state(group).unwrap().editor.clone();
            editor.read(cx).editor.get_text()
        })
    }

    fn dirty_in(s: &Started, group: GroupId, cx: &TestAppContext) -> bool {
        cx.read(|cx| s.workspace.read(cx).editor_dirty_in(group, cx))
    }

    /// One state per group of the region, no more, no less.
    fn assert_in_step(s: &Started, cx: &TestAppContext) {
        cx.read(|cx| {
            let w = s.workspace.read(cx);
            let mut groups = w.layout.region().all_groups();
            groups.sort_by_key(|g| format!("{g:?}"));
            let mut states: Vec<GroupId> = w.groups.keys().copied().collect();
            states.sort_by_key(|g| format!("{g:?}"));
            assert_eq!(groups, states, "one state per group of the region");
        });
    }

    /// Open `note` in a split right of the active group; returns the new
    /// group, once its note shows.
    fn split_with(s: &Started, rt: &Runtime, note: &str, cx: &mut TestAppContext) -> GroupId {
        let p = path(note);
        cx.update(|cx| {
            s.workspace
                .update(cx, |w, cx| w.open_note_in_split(p, Axis::Horizontal, cx))
        });
        let want = path(note);
        drive(rt, cx, |cx| {
            let g = cx.read(|cx| s.workspace.read(cx).layout.active_group());
            note_in(s, g, cx).as_ref() == Some(&want)
        });
        cx.read(|cx| s.workspace.read(cx).layout.active_group())
    }

    /// Open `note` in a new tab; returns the tab and its group.
    fn new_tab_with(
        s: &Started,
        rt: &Runtime,
        note: &str,
        cx: &mut TestAppContext,
    ) -> (TabId, GroupId) {
        let p = path(note);
        cx.update(|cx| {
            s.workspace
                .update(cx, |w, cx| w.open_note_in_new_tab(p, cx))
        });
        let want = path(note);
        drive(rt, cx, |cx| {
            let g = cx.read(|cx| s.workspace.read(cx).layout.active_group());
            note_in(s, g, cx).as_ref() == Some(&want)
        });
        cx.read(|cx| {
            let r = s.workspace.read(cx).layout.region();
            (r.shown(), r.active_group())
        })
    }

    fn show_tab(s: &Started, tab: TabId, cx: &mut TestAppContext) {
        cx.update(|cx| s.workspace.update(cx, |w, cx| w.show_tab(tab, cx)));
        cx.run_until_parked();
    }

    /// Run the drop a release on `target` runs, with no pointer.
    fn drop_group(
        s: &Started,
        group: GroupId,
        target: DropTarget,
        cx: &mut TestAppContext,
    ) -> bool {
        let ws = s.workspace.clone();
        let done = cx
            .update_window(s.handle, |_, window, cx| {
                ws.update(cx, |w, cx| w.drop_group(group, target, window, cx))
            })
            .unwrap();
        cx.run_until_parked();
        done
    }

    /// Where a press grabs the header of the group at `at`.
    fn header(s: &Started, at: usize, cx: &mut TestAppContext) -> gpui_kit::Point<Pixels> {
        point_in(
            &shell_of(s),
            group_element(GROUP_HEADER_ID, at),
            Some(point(px(20.), px(8.))),
            cx,
        )
    }

    fn bounds(
        s: &Started,
        id: impl Into<gpui_kit::ElementId>,
        cx: &mut TestAppContext,
    ) -> Option<Bounds<Pixels>> {
        let id = id.into();
        cx.update_window(s.handle, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find(id)
                .filter(|e| e.visible())
                .map(|e| e.bounds())
        })
        .unwrap()
    }

    fn label(
        s: &Started,
        id: impl Into<gpui_kit::ElementId>,
        cx: &mut TestAppContext,
    ) -> Option<String> {
        let id = id.into();
        cx.update_window(s.handle, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find(id)
                .filter(|e| e.visible())
                .and_then(|e| e.label().map(str::to_string))
        })
        .unwrap()
    }

    fn all_zone_ids(groups: usize) -> Vec<gpui_kit::SharedString> {
        (0..groups)
            .flat_map(|at| Zone::ALL.map(|zone| group_zone_id(at, zone)))
            .collect()
    }

    /// A header drag does not open the strip while the region holds one
    /// tab: there is no other tab to aim at, and the plus button is not
    /// drawn. With two tabs the strip is there already (a plus drop test
    /// below).
    #[gpui_kit::test]
    fn dragging_a_header_does_not_open_the_strip_with_one_tab(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        split_with(&s, &rt, "b.md", cx);
        let shell = shell_of(&s);
        assert!(!drawn(&shell, TAB_STRIP_ID, cx), "one tab: no strip");
        let from = header(&s, 0, cx);
        let at = press_and_move(&shell, from, 40., cx);
        assert!(cx.update(|cx| cx.has_active_drag()), "a drag is live");
        assert!(drawn(&shell, GROUP_DRAG_CHIP_ID, cx), "the ghost follows");
        assert!(!drawn(&shell, TAB_STRIP_ID, cx), "the strip stays shut");
        assert!(!drawn(&shell, TAB_NEW_DROP_ID, cx), "no plus to aim at");
        release(&shell, at, cx);
        assert!(!cx.update(|cx| cx.has_active_drag()));
        assert!(!drawn(&shell, TAB_STRIP_ID, cx), "still no strip");
    }

    /// Released on an edge of another group, the dragged group goes on
    /// that side of it, keeping its id, its note and its state; it becomes
    /// the active group with the keyboard.
    #[gpui_kit::test]
    fn drop_on_a_group_edge_splits_it_with_the_dragged_note(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        let a = cx.read(|cx| s.workspace.read(cx).layout.active_group());
        let b = split_with(&s, &rt, "b.md", cx);
        let shell = shell_of(&s);
        let from = header(&s, 0, cx);
        let zone = group_zone_id(1, Zone::Edge(Dir::Down));
        let at = drag_onto(&shell, from, zone.clone(), cx);
        assert_eq!(label(&s, zone, cx).as_deref(), Some("Split below"));
        release(&shell, at, cx);
        assert!(!cx.update(|cx| cx.has_active_drag()));
        let r = region(&s, cx);
        assert_eq!(
            r.shape(),
            GroupShape::Split {
                axis: Axis::Vertical,
                children: vec![(0.5, GroupShape::Group(b)), (0.5, GroupShape::Group(a))],
            }
        );
        assert_eq!(r.tabs().len(), 1);
        assert_eq!(note_in(&s, a, cx), Some(path("a.md")));
        assert_eq!(note_in(&s, b, cx), Some(path("b.md")));
        assert_eq!(r.active_group(), a);
        assert_eq!(
            cx.read(|cx| s.workspace.read(cx).layout.focused()),
            Focus::Leaf(Leaf::Editor)
        );
        assert_in_step(&s, cx);
    }

    /// Released on the centre of another group, the two groups trade
    /// places (each keeps its note, its state and the other's size); the
    /// dragged one is active.
    #[gpui_kit::test]
    fn drop_on_a_group_centre_swaps_the_two_notes(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        let a = cx.read(|cx| s.workspace.read(cx).layout.active_group());
        let b = split_with(&s, &rt, "b.md", cx);
        cx.update(|cx| {
            s.workspace
                .update(cx, |w, _| w.layout.region_mut().resize_after(a, 0.3))
        });
        let shell = shell_of(&s);
        let from = header(&s, 0, cx);
        let zone = group_zone_id(1, Zone::Centre);
        let at = drag_onto(&shell, from, zone.clone(), cx);
        assert_eq!(label(&s, zone, cx).as_deref(), Some("Swap notes"));
        release(&shell, at, cx);
        let r = region(&s, cx);
        assert_eq!(r.groups(r.shown()), vec![b, a]);
        assert_eq!(
            r.shape(),
            GroupShape::Split {
                axis: Axis::Horizontal,
                children: vec![(0.3, GroupShape::Group(b)), (0.7, GroupShape::Group(a))],
            }
        );
        assert_eq!(note_in(&s, a, cx), Some(path("a.md")));
        assert_eq!(note_in(&s, b, cx), Some(path("b.md")));
        assert_eq!(r.active_group(), a);
        assert_in_step(&s, cx);
    }

    /// Released on the header of another group, the two groups trade
    /// places, as on its centre; the hover says so.
    #[gpui_kit::test]
    fn drop_on_a_group_header_swaps_the_two_notes(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        let a = cx.read(|cx| s.workspace.read(cx).layout.active_group());
        let b = split_with(&s, &rt, "b.md", cx);
        let shell = shell_of(&s);
        let from = header(&s, 0, cx);
        let zone = crate::workspace::drop_zones::group_header_zone_id(1);
        let at = drag_onto(&shell, from, zone.clone(), cx);
        assert_eq!(
            cx.read(|cx| s.workspace.read(cx).hovered_zone),
            Some(DropTarget::GroupHeader(b))
        );
        release(&shell, at, cx);
        let r = region(&s, cx);
        assert_eq!(r.groups(r.shown()), vec![b, a]);
        assert_eq!(note_in(&s, a, cx), Some(path("a.md")));
        assert_eq!(note_in(&s, b, cx), Some(path("b.md")));
        assert_eq!(r.active_group(), a);
        assert_in_step(&s, cx);
    }

    /// Released on another tab's label, the group moves into that tab as a
    /// split right of its active group, and becomes that tab's active
    /// group; the user stays on the tab the group left.
    #[gpui_kit::test]
    fn drop_on_a_tab_label_adds_a_split_right_of_that_tabs_active_group(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        let first = region(&s, cx).shown();
        let a = cx.read(|cx| s.workspace.read(cx).layout.active_group());
        let b = split_with(&s, &rt, "b.md", cx);
        let (second, c) = new_tab_with(&s, &rt, "c.md", cx);
        show_tab(&s, first, cx);
        let shell = shell_of(&s);
        let from = header(&s, 1, cx);
        let at = drag_onto(&shell, from, tab_drop_id(1), cx);
        assert_eq!(
            label(&s, tab_drop_id(1), cx).as_deref(),
            Some("Move to this tab")
        );
        release(&shell, at, cx);
        let r = region(&s, cx);
        assert_eq!(r.tabs(), vec![first, second]);
        assert_eq!(r.groups(first), vec![a]);
        assert_eq!(r.groups(second), vec![c, b]);
        assert_eq!(
            r.shape(),
            GroupShape::Group(a),
            "the user stays on the tab the group left"
        );
        assert_eq!(r.shown(), first);
        assert_eq!(r.active_group(), a);
        assert_eq!(r.active_group_of(second), Some(b));
        assert_eq!(note_in(&s, b, cx), Some(path("b.md")));
        assert_eq!(s.text(cx), "alpha", "the shown group's note");
        assert_in_step(&s, cx);
    }

    /// Released on the plus button, the group moves alone into a new tab
    /// after the last one; the user stays on the tab it left.
    #[gpui_kit::test]
    fn drop_on_plus_moves_the_note_into_a_new_tab(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        let first = region(&s, cx).shown();
        let a = cx.read(|cx| s.workspace.read(cx).layout.active_group());
        let b = split_with(&s, &rt, "b.md", cx);
        // A second tab, so the strip (and its plus) is there to aim at.
        new_tab_with(&s, &rt, "c.md", cx);
        show_tab(&s, first, cx);
        let shell = shell_of(&s);
        let from = header(&s, 1, cx);
        let at = drag_onto(&shell, from, TAB_NEW_DROP_ID, cx);
        release(&shell, at, cx);
        let r = region(&s, cx);
        assert_eq!(r.tabs().len(), 3);
        let new = r.tabs()[2];
        assert_eq!(r.groups(first), vec![a]);
        assert_eq!(r.groups(new), vec![b]);
        assert_eq!(r.shown(), first);
        assert_eq!(r.active_group(), a);
        assert_eq!(note_in(&s, b, cx), Some(path("b.md")));
        assert!(
            drawn(&shell, TAB_STRIP_ID, cx),
            "three tabs: the strip stays"
        );
        assert_in_step(&s, cx);
    }

    /// The only group of a tab moves away whole: its tab closes with it
    /// and no empty group is left anywhere. (A lone group draws no header,
    /// so this runs the drop a release runs.) The only group of the only
    /// tab has nowhere to go: the plus refuses it.
    #[gpui_kit::test]
    fn dropping_a_notes_only_group_leaves_no_empty_group_behind(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        let first = region(&s, cx).shown();
        let a = cx.read(|cx| s.workspace.read(cx).layout.active_group());
        // The only group of the only tab: nothing to do.
        let before = region(&s, cx);
        assert!(!drop_group(&s, a, DropTarget::NewTab, cx));
        assert_eq!(region(&s, cx), before);

        let (second, c) = new_tab_with(&s, &rt, "c.md", cx);
        let d = split_with(&s, &rt, "d.md", cx);
        show_tab(&s, first, cx);
        // Into another tab: the shown tab it left closes, that tab shows.
        assert!(drop_group(&s, a, DropTarget::Tab(second), cx));
        let r = region(&s, cx);
        assert_eq!(r.tabs(), vec![second]);
        assert_eq!(r.groups(second), vec![c, d, a], "right of d, active there");
        assert_eq!(r.shown(), second);
        assert_eq!(r.active_group(), a);
        assert_eq!(s.text(cx), "alpha");
        for g in r.all_groups() {
            assert!(note_in(&s, g, cx).is_some(), "{g:?} is not empty");
        }
        assert_in_step(&s, cx);

        // Onto the plus, alone in its tab with another tab beside it: its
        // tab closes, the new one holds it and shows.
        assert!(drop_group(&s, a, DropTarget::NewTab, cx));
        assert!(drop_group(
            &s,
            c,
            DropTarget::Tab(region(&s, cx).tabs()[1]),
            cx
        ));
        let r = region(&s, cx);
        assert_eq!(r.tabs().len(), 2);
        let lone = r.tabs()[0];
        assert_eq!(r.groups(lone), vec![d]);
        let only = r.tabs()[1];
        assert_eq!(r.groups(only), vec![a, c]);
        assert!(drop_group(&s, d, DropTarget::NewTab, cx));
        let r = region(&s, cx);
        assert_eq!(r.tabs().len(), 2);
        assert!(!r.tabs().contains(&lone), "the emptied tab closed");
        assert_eq!(r.groups(r.tabs()[1]), vec![d]);
        assert_eq!(r.all_groups().len(), 3, "no group was added");
        for g in r.all_groups() {
            assert!(note_in(&s, g, cx).is_some(), "{g:?} is not empty");
        }
        assert_in_step(&s, cx);
    }

    /// Esc during a group drag ends it: the zones and the strip go, and
    /// the release over what was a zone changes nothing. A release off
    /// every target (over a slot) changes nothing either.
    #[gpui_kit::test]
    fn a_drag_cancelled_changes_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        split_with(&s, &rt, "b.md", cx);
        let shell = shell_of(&s);
        let before = region(&s, cx);
        let zone = group_zone_id(1, Zone::Edge(Dir::Left));
        let from = header(&s, 0, cx);
        let at = drag_onto(&shell, from, zone.clone(), cx);
        press_key(&shell, "escape", cx);
        assert!(!cx.update(|cx| cx.has_active_drag()), "Esc ended the drag");
        assert!(!drawn(&shell, zone, cx), "the zones are gone");
        assert!(!drawn(&shell, TAB_STRIP_ID, cx), "the strip is gone");
        release(&shell, at, cx);
        assert_eq!(region(&s, cx), before);

        // Released on its own header: no target there.
        let from = header(&s, 0, cx);
        let at = press_and_move(&shell, from, 40., cx);
        release(&shell, at, cx);
        assert!(!cx.update(|cx| cx.has_active_drag()));
        assert_eq!(region(&s, cx), before);
        assert_in_step(&s, cx);
    }

    /// The two drop layers never share a pixel. A group drag draws only
    /// the inner layer (each group's centre and edges, which tile its body)
    /// and the strip's targets; a view drag only the outer one (the
    /// window-edge strips) and the slot zones. Within the group drag no two
    /// targets overlap.
    #[gpui_kit::test]
    fn zones_do_not_overlap_between_inner_and_outer_layers(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        split_with(&s, &rt, "b.md", cx);
        // A second tab, so the strip (and its plus) is drawn for the drag.
        let first = region(&s, cx).shown();
        new_tab_with(&s, &rt, "c.md", cx);
        show_tab(&s, first, cx);
        let shell = shell_of(&s);
        let strips = [Side::Left, Side::Right].map(window_strip_id);

        // A group drag: the inner layer and the strip's targets.
        let from = header(&s, 0, cx);
        let at = press_and_move(&shell, from, 40., cx);
        for strip in &strips {
            assert!(!drawn(&shell, strip.clone(), cx), "{strip}: no outer strip");
        }
        assert!(
            !drawn(&shell, zone_id(DrawerView::Files, Zone::Centre), cx),
            "no slot zone"
        );
        let mut targets: Vec<(String, Bounds<Pixels>)> = Vec::new();
        for id in all_zone_ids(2) {
            if let Some(b) = bounds(&s, id.clone(), cx) {
                targets.push((id.to_string(), b));
            }
        }
        // The other group's five zones; none of its own.
        assert_eq!(targets.len(), 5, "{targets:?}");
        assert!(
            targets
                .iter()
                .all(|(id, _)| id.starts_with("drop-group-1-"))
        );
        // They tile the other group's body.
        let area = |b: &Bounds<Pixels>| f32::from(b.size.width) * f32::from(b.size.height);
        let body: f32 = targets.iter().map(|(_, b)| area(b)).sum();
        let group = bounds(&s, group_element(GROUP_ID, 1), cx).unwrap();
        let header_h = bounds(&s, group_element(GROUP_HEADER_ID, 1), cx)
            .unwrap()
            .size
            .height;
        let expected = f32::from(group.size.width) * f32::from(group.size.height - header_h);
        assert!(
            (body - expected).abs() < expected * 0.01,
            "{body} vs {expected}"
        );
        targets.push((
            TAB_NEW_DROP_ID.into(),
            bounds(&s, TAB_NEW_DROP_ID, cx).unwrap(),
        ));
        // The other group's header zone lies over its header, clear of the
        // body's five.
        targets.push((
            "header".into(),
            bounds(
                &s,
                crate::workspace::drop_zones::group_header_zone_id(1),
                cx,
            )
            .unwrap(),
        ));
        for (i, (a, ba)) in targets.iter().enumerate() {
            for (b, bb) in &targets[i + 1..] {
                let w = (f32::from(ba.right().min(bb.right()))
                    - f32::from(ba.left().max(bb.left())))
                .max(0.);
                let h = (f32::from(ba.bottom().min(bb.bottom()))
                    - f32::from(ba.top().max(bb.top())))
                .max(0.);
                assert!(w * h < 0.5, "{a} and {b} overlap: {ba:?} {bb:?}");
            }
        }
        release(&shell, at, cx);

        // A view drag: the outer layer, never an inner zone.
        let from = point_in(&shell, rail_cell_id(DrawerView::Tags), None, cx);
        let at = press_and_move(&shell, from, 40., cx);
        assert!(
            strips.iter().any(|strip| drawn(&shell, strip.clone(), cx)),
            "an outer strip is drawn"
        );
        for id in all_zone_ids(2) {
            assert!(!drawn(&shell, id.clone(), cx), "{id}: no inner zone");
        }
        assert!(
            !drawn(&shell, TAB_NEW_DROP_ID, cx),
            "no strip target for a view"
        );
        release(&shell, at, cx);
    }

    /// A tab chord mid-drag changes the shown tab: the new tab's group
    /// gets its zones (the outcomes follow the shown tab, they are not
    /// kept from the drag's start), and a drop there moves the dragged
    /// group into that tab beside it.
    #[gpui_kit::test]
    fn a_new_tab_mid_drag_gives_its_group_zones(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        let first = region(&s, cx).shown();
        let a = cx.read(|cx| s.workspace.read(cx).layout.active_group());
        let b = split_with(&s, &rt, "b.md", cx);
        let shell = shell_of(&s);
        let from = header(&s, 0, cx);
        press_and_move(&shell, from, 40., cx);
        press_key(&shell, "ctrl-t", cx);
        assert!(cx.update(|cx| cx.has_active_drag()), "the drag lives on");
        let r = region(&s, cx);
        assert_eq!(r.tabs().len(), 2);
        let new_tab = r.shown();
        assert_ne!(new_tab, first);
        let [empty] = r.groups(new_tab)[..] else {
            panic!("one group in the new tab");
        };
        for zone in Zone::ALL {
            assert!(drawn(&shell, group_zone_id(0, zone), cx), "{zone:?}");
        }
        let target = point_in(&shell, group_zone_id(0, Zone::Edge(Dir::Right)), None, cx);
        move_held(&shell, target, cx);
        release(&shell, target, cx);
        let r = region(&s, cx);
        assert_eq!(r.groups(new_tab), vec![empty, a]);
        assert_eq!(r.groups(first), vec![b]);
        assert_eq!(r.active_group(), a);
        assert_eq!(note_in(&s, a, cx), Some(path("a.md")));
        assert_in_step(&s, cx);
    }

    /// The unsaved text of the dragged group moves with it: nothing is
    /// written, its editor keeps the edit and its unsaved mark.
    #[gpui_kit::test]
    fn unsaved_text_moves_with_the_dragged_group(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (v, s) = started(cx, &rt);
        let a = cx.read(|cx| s.workspace.read(cx).layout.active_group());
        split_with(&s, &rt, "b.md", cx);
        let first = region(&s, cx).shown();
        // A second tab, so the strip (and its plus) is there to aim at.
        new_tab_with(&s, &rt, "c.md", cx);
        show_tab(&s, first, cx);
        let editor = cx.read(|cx| s.workspace.read(cx).state(a).unwrap().editor.clone());
        cx.update(|cx| {
            editor.update(cx, |view, cx| {
                view.editor.set_text(String::new());
                view.editor.insert_at_cursor("alpha edited");
                cx.notify();
            })
        });
        assert!(dirty_in(&s, a, cx));
        let shell = shell_of(&s);
        let from = header(&s, 0, cx);
        let at = drag_onto(&shell, from, TAB_NEW_DROP_ID, cx);
        release(&shell, at, cx);
        let r = region(&s, cx);
        assert_eq!(r.groups(r.tabs()[2]), vec![a], "the group moved");
        assert_eq!(text_in(&s, a, cx), "alpha edited");
        assert!(dirty_in(&s, a, cx), "still unsaved");
        assert_eq!(
            rt.block_on(v.vault.get_note_text(&path("a.md"))).unwrap(),
            "alpha",
            "nothing was written"
        );
        assert_eq!(
            cx.read(|cx| s.workspace.read(cx).state(a).unwrap().editor.clone()),
            editor,
            "the same editor"
        );
    }

    /// A group dropped on itself changes nothing: its own zones and its own
    /// tab's label are not drawn and refuse the drop.
    #[gpui_kit::test]
    fn a_group_dropped_on_itself_changes_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        let a = cx.read(|cx| s.workspace.read(cx).layout.active_group());
        split_with(&s, &rt, "b.md", cx);
        let before = region(&s, cx);
        let shell = shell_of(&s);
        let from = header(&s, 0, cx);
        press_and_move(&shell, from, 40., cx);
        for zone in Zone::ALL {
            assert!(!drawn(&shell, group_zone_id(0, zone), cx), "{zone:?}");
        }
        let own = point_in(&shell, group_element(GROUP_ID, 0), None, cx);
        move_held(&shell, own, cx);
        release(&shell, own, cx);
        assert_eq!(region(&s, cx), before);
        for zone in Zone::ALL {
            assert!(!drop_group(&s, a, DropTarget::Group(a, zone), cx));
        }
        assert!(!drop_group(&s, a, DropTarget::Tab(before.shown()), cx));
        assert_eq!(region(&s, cx), before);
        assert_in_step(&s, cx);
    }

    /// `groups` holds one state per group of the region after every kind
    /// of drop: edge, centre, label, plus.
    #[gpui_kit::test]
    fn groups_stay_in_step_after_every_drop(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        let a = cx.read(|cx| s.workspace.read(cx).layout.active_group());
        let b = split_with(&s, &rt, "b.md", cx);
        let c = split_with(&s, &rt, "c.md", cx);
        let states = |cx: &TestAppContext| cx.read(|cx| s.workspace.read(cx).groups.len());
        for dir in EDGES {
            assert!(drop_group(&s, c, DropTarget::Group(a, Zone::Edge(dir)), cx));
            assert_in_step(&s, cx);
            assert_eq!(states(cx), 3);
        }
        assert!(drop_group(&s, a, DropTarget::Group(b, Zone::Centre), cx));
        assert_in_step(&s, cx);
        assert!(drop_group(&s, b, DropTarget::NewTab, cx));
        assert_in_step(&s, cx);
        let tabs = region(&s, cx).tabs();
        assert!(drop_group(&s, c, DropTarget::Tab(tabs[1]), cx));
        assert_in_step(&s, cx);
        assert_eq!(states(cx), 3);
        for (g, note) in [(a, "a.md"), (b, "b.md"), (c, "c.md")] {
            assert_eq!(note_in(&s, g, cx), Some(path(note)));
        }
    }

    /// A group drag held while the region is replaced (a restore, a
    /// workspace switch) ends: its group's id may name another group in
    /// the new region, so nothing may drop it there.
    #[gpui_kit::test]
    fn replacing_the_region_ends_a_group_drag(cx: &mut TestAppContext) {
        let rt = runtime();
        let _guard = rt.enter();
        let (_v, s) = started(cx, &rt);
        split_with(&s, &rt, "b.md", cx);
        let shell = shell_of(&s);
        let from = header(&s, 0, cx);
        press_and_move(&shell, from, 40., cx);
        assert!(
            cx.read(|cx| s.workspace.read(cx).dragged_group(cx))
                .is_some()
        );
        let replaced = region(&s, cx);
        cx.update(|cx| {
            s.workspace.update(cx, |w, cx| {
                assert!(w.replace_region(replaced, cx));
            })
        });
        cx.run_until_parked();
        assert!(!cx.update(|cx| cx.has_active_drag()), "the drag ended");
        assert_eq!(cx.read(|cx| s.workspace.read(cx).dragged_group(cx)), None);
        assert_in_step(&s, cx);
    }
}
