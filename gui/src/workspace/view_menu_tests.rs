//! The slot menu's rows: a view's own items, then Zoom, "Move view…" and
//! "Close slot". A real `Workspace` in a headless window.

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext};
use kimun_notes::logic::layout_tree::Leaf;
use kimun_notes::logic::nav::DrawerView;

use super::LayoutStore;
use super::drop_tests::{slot_of, stacked_left_and_outline_right};
use super::tests::open_shell;
use super::tree_view::move_button_id;
use super::view_menu::SlotMenuEntry;

fn labels(entries: &[SlotMenuEntry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| match entry {
            SlotMenuEntry::Item(item) => item.label.to_string(),
            SlotMenuEntry::Separator => "—".to_string(),
        })
        .collect()
}

#[gpui_kit::test]
fn files_slot_menu_is_zoom_move_close(cx: &mut TestAppContext) {
    let shell = open_shell(
        cx,
        1000.,
        &stacked_left_and_outline_right(),
        "",
        false,
        LayoutStore::Off,
    );
    let entries = cx
        .update_window(shell.handle, |_, window, cx| {
            window.render_frame(cx);
            let slot = slot_of(&shell, DrawerView::Files, cx);
            let ws = shell.workspace.read(cx);
            labels(&ws.slot_menu_entries(slot, DrawerView::Files, cx))
        })
        .unwrap();
    assert_eq!(entries, ["Zoom", "Move view…", "Close slot"]);
}

#[gpui_kit::test]
fn the_zoom_item_zooms_its_slot_and_then_reads_leave_zoom(cx: &mut TestAppContext) {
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
    let pick_first = |cx: &mut TestAppContext| {
        cx.update_window(shell.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(move_button_id(DrawerView::Find), cx);
            window.render_frame(cx);
            window.press("down", cx);
            window.press("enter", cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let first_label = |cx: &mut TestAppContext| {
        cx.update_window(shell.handle, |_, _, cx| {
            let ws = shell.workspace.read(cx);
            labels(&ws.slot_menu_entries(find, DrawerView::Find, cx))[0].clone()
        })
        .unwrap()
    };
    let zoomed =
        |cx: &mut TestAppContext| shell.workspace.read_with(cx, |ws, _| ws.layout.zoomed());

    assert_eq!(first_label(cx), "Zoom");
    pick_first(cx);
    assert_eq!(zoomed(cx), Some(Leaf::Slot(find)));
    assert_eq!(first_label(cx), "Leave zoom");
    pick_first(cx);
    assert_eq!(zoomed(cx), None);
}

#[gpui_kit::test]
fn ask_slot_menu_adds_its_items_above_the_shared_ones(cx: &mut TestAppContext) {
    let rt = super::start_tests::runtime();
    let _guard = rt.enter();
    for (wiki, expected) in [
        (
            false,
            vec![
                "New conversation",
                "Ingest…",
                "—",
                "Zoom",
                "Move view…",
                "Close slot",
            ],
        ),
        (
            true,
            vec![
                "New conversation",
                "Ingest…",
                "Lint wiki",
                "—",
                "Zoom",
                "Move view…",
                "Close slot",
            ],
        ),
    ] {
        let (_v, started) =
            super::ask_tests::ready_with(cx, &rt, super::ask_tests::Stub::with(Vec::new()), wiki);
        super::ask_tests::open_view(&started, &rt, cx);
        let got = cx
            .update_window(started.handle, |_, window, cx| {
                window.render_frame(cx);
                let ws = started.workspace.read(cx);
                let slot = ws.layout.view_slot(&DrawerView::Ask).unwrap();
                labels(&ws.slot_menu_entries(slot, DrawerView::Ask, cx))
            })
            .unwrap();
        assert_eq!(got, expected, "wiki: {wiki}");
    }
}
