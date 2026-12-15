//! UI integration tests for the zoom motion (ADR-0060, amendment of
//! 2026-12-06): a zoom that starts or ends moves the zoomed leaf's
//! rectangle between its cell and the area beside the rail, over the
//! arrangement, which fades under it. A real `Workspace` in a headless
//! window with motion on, time stepped by the executor clock.
#![cfg(test)]

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Bounds, ElementId, Pixels, TestAppContext};
use kimun_notes::logic::layout::{Panel, Side};
use kimun_notes::logic::layout_tree::{Focus, Leaf};
use kimun_notes::logic::nav::DrawerView;

use super::motion::MotionKey;
use super::motion_tests::{frame, wait};
use super::slot_id;
use super::tests::{Shell, gui, open_animated, open_shell_layout, open_shell_motion};
use super::zoom_frame::ZoomDraw;
use super::zoom_motion::ZOOM_VIEW_ID;
use super::{LayoutStore, Workspace};
use crate::shell_tree;

/// FILES left, the editor, OUTLINE right, TAGS at the bottom.
const FOUR_SIDES: &str = "[gui.layout]\nsplit = \"vertical\"\nchildren = [\n\
    { weight = 0.7, split = \"horizontal\", children = [\n\
      { weight = 0.2, views = [\"files\"], shown = \"files\" },\n\
      { weight = 0.6, editor = true },\n\
      { weight = 0.2, views = [\"outline\"], shown = \"outline\" },\n] },\n\
    { weight = 0.3, views = [\"tags\"], shown = \"tags\" },\n]\n";

/// A shell with [`FOUR_SIDES`], motion on, 1200 by 800 px, at rest.
fn four_sides(cx: &mut TestAppContext) -> Shell {
    let shell = open_shell_motion(
        cx,
        1200.,
        &gui(FOUR_SIDES),
        "",
        false,
        LayoutStore::Off,
        false,
    );
    cx.simulate_window_resize(
        shell.handle,
        gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(800.)),
    );
    settle(cx, &shell);
    shell
}

/// Draw, let every motion end, and draw again.
fn settle(cx: &mut TestAppContext, shell: &Shell) {
    frame(cx, shell);
    wait(cx, 400);
    frame(cx, shell);
}

/// The bounds of the element `id` in the last frame, if drawn.
fn bounds(
    cx: &mut TestAppContext,
    shell: &Shell,
    id: impl Into<ElementId>,
) -> Option<Bounds<Pixels>> {
    let id = id.into();
    cx.update_window(shell.handle, |_, window, _| {
        window.try_find(id).map(|e| e.bounds())
    })
    .unwrap()
}

/// How many elements `id` the last frame drew.
fn count(cx: &mut TestAppContext, shell: &Shell, id: impl Into<ElementId>) -> usize {
    let id = id.into();
    cx.update_window(shell.handle, |_, window, _| window.find_all(id).len())
        .unwrap()
}

fn near(a: Pixels, b: Pixels) -> bool {
    (f32::from(a) - f32::from(b)).abs() <= 1.0
}

fn same(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    near(a.origin.x, b.origin.x)
        && near(a.origin.y, b.origin.y)
        && near(a.size.width, b.size.width)
        && near(a.size.height, b.size.height)
}

/// Whether `inner` lies strictly between `cell` and `area` in size: it
/// grew from the cell and is not yet the area.
fn between(inner: Bounds<Pixels>, cell: Bounds<Pixels>, area: Bounds<Pixels>) -> bool {
    let w = f32::from(inner.size.width);
    let h = f32::from(inner.size.height);
    let grew = w > f32::from(cell.size.width) + 1.0 || h > f32::from(cell.size.height) + 1.0;
    let short = w < f32::from(area.size.width) - 1.0 || h < f32::from(area.size.height) - 1.0;
    grew && short
}

fn ws_update(
    cx: &mut TestAppContext,
    shell: &Shell,
    f: impl FnOnce(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>),
) {
    cx.update_window(shell.handle, |_, window, cx| {
        shell.workspace.update(cx, |w, cx| f(w, window, cx))
    })
    .unwrap();
}

/// The zoom key's presence in the last frame.
fn zoom_presence(cx: &TestAppContext, shell: &Shell) -> (f32, f32) {
    cx.read(|cx| {
        let p = shell
            .workspace
            .read(cx)
            .motion
            .borrow()
            .presence(MotionKey::Zoom);
        (p.frame, p.content)
    })
}

/// Whether the zoom moves in this frame's stored draw.
fn zoom_moving(cx: &TestAppContext, shell: &Shell) -> bool {
    cx.read(|cx| {
        matches!(
            shell.workspace.read(cx).zoom_draw(),
            ZoomDraw::Moving { .. }
        )
    })
}

/// Give the first slot of `side` the keyboard and zoom it.
fn zoom_side(cx: &mut TestAppContext, shell: &Shell, side: Side) {
    cx.update_window(shell.handle, |_, window, cx| {
        shell.workspace.update(cx, |w, cx| {
            let slot = w.side_slots(side)[0];
            w.focus_slot(slot, window, cx);
            w.toggle_zoom(window, cx);
            assert_eq!(w.layout.zoomed(), Some(Leaf::Slot(slot)));
        })
    })
    .unwrap();
}

#[gpui_kit::test]
fn zoom_presence_moves_over_the_standard_speed(cx: &mut TestAppContext) {
    let shell = open_animated(cx);
    frame(cx, &shell);
    zoom_side(cx, &shell, Side::Left);
    frame(cx, &shell);
    let (frame0, _) = zoom_presence(cx, &shell);
    assert!(frame0 < 1.0, "the zoom moves in: {frame0}");
    wait(cx, 400);
    frame(cx, &shell);
    assert_eq!(zoom_presence(cx, &shell), (1.0, 1.0));
}

/// The element that draws `leaf` and the leaf's view.
fn view_id(leaf: Leaf, shell: &Shell, cx: &TestAppContext) -> ElementId {
    match leaf {
        Leaf::Editor => "editor-panel".into(),
        Leaf::Slot(slot) => {
            let view = cx.read(|cx| shell.workspace.read(cx).layout.shown(slot).unwrap());
            slot_id(view).into()
        }
    }
}

/// Zoom the leaf `focus` gives the keyboard to, from rest: the view grows
/// from its cell to the area, then shrinks back to its cell on exit. At
/// rest the zoom draws the leaf alone, with no motion.
fn enters_and_leaves(
    cx: &mut TestAppContext,
    focus: impl FnOnce(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>) -> Leaf,
) {
    let shell = four_sides(cx);
    let mut leaf = None;
    ws_update(cx, &shell, |w, window, cx| {
        leaf = Some(focus(w, window, cx))
    });
    let leaf = leaf.unwrap();
    settle(cx, &shell);
    let id = view_id(leaf, &shell, cx);
    let cell = bounds(cx, &shell, id.clone()).expect("the view is drawn");
    let area = bounds(cx, &shell, super::tree_view::TREE_AREA_ID).expect("the tree is drawn");
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    // At 0 ms, the view is at its cell.
    frame(cx, &shell);
    let at = bounds(cx, &shell, id.clone()).unwrap();
    assert!(same(at, cell), "enter, 0 ms: {at:?} at {cell:?}");
    assert!(zoom_moving(cx, &shell), "the zoom moves");
    // In the frame stage, the rectangle grows. The view keeps its cell
    // size inside it, clipped (a slot's frame fills it).
    wait(cx, 60);
    frame(cx, &shell);
    let at = bounds(cx, &shell, ZOOM_VIEW_ID).unwrap();
    assert!(between(at, cell, area), "enter, 60 ms: {at:?}");
    let view = bounds(cx, &shell, id.clone()).unwrap();
    assert!(
        near(view.size.width, cell.size.width) || same(view, at),
        "{view:?}"
    );
    // In the content stage, the frame fills the area.
    wait(cx, 90);
    frame(cx, &shell);
    let at = bounds(cx, &shell, id.clone()).unwrap();
    assert!(
        near(at.size.width, area.size.width),
        "enter, 150 ms: {at:?} in {area:?}"
    );
    // At rest: the leaf alone, no motion.
    wait(cx, 250);
    frame(cx, &shell);
    let rest = bounds(cx, &shell, id.clone()).unwrap();
    assert!(near(rest.size.width, area.size.width), "rest: {rest:?}");
    assert!(!zoom_moving(cx, &shell), "no motion at rest");
    assert_eq!(count(cx, &shell, id.clone()), 1);
    // Exit: the wide content fades with the frame whole, then it shrinks.
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    frame(cx, &shell);
    let at = bounds(cx, &shell, id.clone()).unwrap();
    assert!(near(at.size.width, area.size.width), "exit, 0 ms: {at:?}");
    wait(cx, 150);
    frame(cx, &shell);
    let at = bounds(cx, &shell, ZOOM_VIEW_ID).unwrap();
    assert!(between(at, cell, area), "exit, 150 ms: {at:?}");
    wait(cx, 400);
    frame(cx, &shell);
    let at = bounds(cx, &shell, id.clone()).unwrap();
    assert!(same(at, cell), "exit, rest: {at:?} at {cell:?}");
    assert!(!zoom_moving(cx, &shell));
}

fn focus_side(
    side: Side,
) -> impl FnOnce(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>) -> Leaf {
    move |w, window, cx| {
        let slot = w.side_slots(side)[0];
        w.focus_slot(slot, window, cx);
        Leaf::Slot(slot)
    }
}

#[gpui_kit::test]
fn zoom_enters_and_leaves_from_a_left_slot(cx: &mut TestAppContext) {
    enters_and_leaves(cx, focus_side(Side::Left));
}

#[gpui_kit::test]
fn zoom_enters_and_leaves_from_a_right_slot(cx: &mut TestAppContext) {
    enters_and_leaves(cx, focus_side(Side::Right));
}

#[gpui_kit::test]
fn zoom_enters_and_leaves_from_a_bottom_slot(cx: &mut TestAppContext) {
    enters_and_leaves(cx, |w, window, cx| {
        let slot = w.layout.view_slot(&DrawerView::Tags).unwrap();
        w.focus_slot(slot, window, cx);
        Leaf::Slot(slot)
    });
}

#[gpui_kit::test]
fn zoom_enters_and_leaves_for_the_editor(cx: &mut TestAppContext) {
    enters_and_leaves(cx, |w, window, cx| {
        w.focus_panel(Panel::Editor, window, cx);
        Leaf::Editor
    });
}

/// During the motion the arrangement is drawn at its true sizes under the
/// zoomed view, and the zoomed leaf's cell is a blank frame: the view is
/// drawn once, in the zoomed view's wrapper.
#[gpui_kit::test]
fn the_arrangement_fades_under_the_zoomed_view(cx: &mut TestAppContext) {
    let shell = four_sides(cx);
    let mut leaf = None;
    ws_update(cx, &shell, |w, window, cx| {
        leaf = Some(focus_side(Side::Left)(w, window, cx))
    });
    settle(cx, &shell);
    let editor = bounds(cx, &shell, "editor-panel").unwrap();
    let outline = bounds(cx, &shell, slot_id(DrawerView::Outline)).unwrap();
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    frame(cx, &shell);
    wait(cx, 60);
    frame(cx, &shell);
    let now = bounds(cx, &shell, "editor-panel").expect("the editor under the zoomed view");
    assert!(same(now, editor), "{now:?} at {editor:?}");
    let now =
        bounds(cx, &shell, slot_id(DrawerView::Outline)).expect("OUTLINE under the zoomed view");
    assert!(same(now, outline), "{now:?} at {outline:?}");
    assert!(zoom_moving(cx, &shell));
}

#[gpui_kit::test]
fn the_view_is_drawn_once_per_frame(cx: &mut TestAppContext) {
    let shell = four_sides(cx);
    let mut leaf = None;
    ws_update(cx, &shell, |w, window, cx| {
        leaf = Some(focus_side(Side::Left)(w, window, cx))
    });
    let leaf = leaf.unwrap();
    settle(cx, &shell);
    let cell = bounds(cx, &shell, slot_id(DrawerView::Files)).unwrap();
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    frame(cx, &shell);
    for millis in [0, 60, 90, 300] {
        wait(cx, millis);
        frame(cx, &shell);
        assert!(
            count(cx, &shell, slot_id(DrawerView::Files)) <= 1,
            "{millis} ms"
        );
    }
    // Back to the frame stage of an exit.
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    frame(cx, &shell);
    wait(cx, 150);
    frame(cx, &shell);
    let blank = bounds(cx, &shell, Workspace::zoom_blank_id(leaf)).expect("the blank cell");
    assert!(same(blank, cell), "{blank:?} at {cell:?}");
    assert_eq!(count(cx, &shell, slot_id(DrawerView::Files)), 1);
    let wrapper = bounds(cx, &shell, ZOOM_VIEW_ID).unwrap();
    let view = bounds(cx, &shell, slot_id(DrawerView::Files)).unwrap();
    assert!(
        same(view, wrapper),
        "the view fills its wrapper: {view:?} in {wrapper:?}"
    );
}

/// The footer a zoomed slot draws under it belongs to the content stage:
/// not drawn in the frame stage of an enter, drawn with the hint at rest.
#[gpui_kit::test]
fn a_zoomed_slot_footer_fades_with_the_content(cx: &mut TestAppContext) {
    use crate::status_row::ZOOM_ID;
    let shell = four_sides(cx);
    ws_update(cx, &shell, |w, window, cx| {
        focus_side(Side::Left)(w, window, cx);
    });
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    frame(cx, &shell);
    wait(cx, 60);
    frame(cx, &shell);
    assert!(
        bounds(cx, &shell, ZOOM_ID).is_none(),
        "no zoom hint in the frame stage"
    );
    wait(cx, 400);
    frame(cx, &shell);
    assert!(bounds(cx, &shell, ZOOM_ID).is_some(), "the hint at rest");
}

/// ASK in a narrow slot drills into its sources. It keeps that layout in
/// the frame stage of the zoom, and has the wide one at rest: the sources
/// are then a pane at the view's right.
#[gpui_kit::test]
fn ask_keeps_the_narrow_layout_in_the_frame_stage(cx: &mut TestAppContext) {
    use super::ask::{ASK_ID, SOURCES_PART_ID, sources_toggle_id, turn_element_id};
    use super::ask_tests::{Stub, ZOOM, ask, click, last_turn, press, ready, turn_ids};
    use super::start_tests::runtime;
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    cx.simulate_window_resize(
        started.handle,
        gpui_kit::size(gpui_kit::px(900.), gpui_kit::px(1000.)),
    );
    ask(&started, &rt, "why?", cx);
    let id = turn_ids(&started, cx)[0];
    click(&started, sources_toggle_id(last_turn(&started, cx)), cx);
    let shell = Shell {
        handle: started.handle,
        workspace: started.workspace.clone(),
    };
    frame(cx, &shell);
    assert!(bounds(cx, &shell, SOURCES_PART_ID).is_some());
    assert!(
        bounds(cx, &shell, turn_element_id(id)).is_none(),
        "drilled in"
    );
    cx.update(|cx| cx.set_reduce_motion(false));
    settle(cx, &shell);
    press(&started, ZOOM, cx);
    frame(cx, &shell);
    wait(cx, 60);
    frame(cx, &shell);
    assert!(bounds(cx, &shell, SOURCES_PART_ID).is_some());
    assert!(
        bounds(cx, &shell, turn_element_id(id)).is_none(),
        "still drilled in during the frame stage"
    );
    wait(cx, 400);
    frame(cx, &shell);
    let part = bounds(cx, &shell, SOURCES_PART_ID).unwrap();
    let view = bounds(cx, &shell, ASK_ID).unwrap();
    assert!(
        bounds(cx, &shell, turn_element_id(id)).is_some(),
        "the Thread beside"
    );
    assert!(
        near(part.right(), view.right()),
        "{part:?} at the right of {view:?}"
    );
}

// ── reverse and snaps ────────────────────────────────────────────────────

/// A second toggle in the frame stage reverses from the rectangle on
/// screen, and the view is still drawn once.
#[gpui_kit::test]
fn a_reverse_mid_motion_starts_from_the_rectangle_on_screen(cx: &mut TestAppContext) {
    let shell = four_sides(cx);
    ws_update(cx, &shell, |w, window, cx| {
        focus_side(Side::Left)(w, window, cx);
    });
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    frame(cx, &shell);
    wait(cx, 60);
    frame(cx, &shell);
    let before = bounds(cx, &shell, ZOOM_VIEW_ID).expect("the zoomed view");
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    frame(cx, &shell);
    let after = bounds(cx, &shell, ZOOM_VIEW_ID).expect("the zoomed view after the reverse");
    assert!(same(after, before), "{after:?} after {before:?}");
    assert_eq!(count(cx, &shell, slot_id(DrawerView::Files)), 1);
    settle(cx, &shell);
    assert!(!zoom_moving(cx, &shell));
    assert_eq!(cx.read(|cx| shell.workspace.read(cx).layout.zoomed()), None);
}

/// Whether the first frame shows the zoom's end state: no motion, and the
/// zoom key at its target.
fn snapped(cx: &mut TestAppContext, shell: &Shell, zoomed: bool) {
    frame(cx, shell);
    assert!(!zoom_moving(cx, shell), "no motion");
    let want = if zoomed { 1.0 } else { 0.0 };
    assert_eq!(zoom_presence(cx, shell), (want, want));
}

#[gpui_kit::test]
fn a_zoom_snaps_when_the_window_size_changes(cx: &mut TestAppContext) {
    let shell = four_sides(cx);
    ws_update(cx, &shell, |w, window, cx| {
        focus_side(Side::Left)(w, window, cx);
    });
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    cx.simulate_window_resize(
        shell.handle,
        gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(800.)),
    );
    snapped(cx, &shell, true);
}

#[gpui_kit::test]
fn a_zoom_snaps_under_reduced_motion(cx: &mut TestAppContext) {
    let shell = four_sides(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    ws_update(cx, &shell, |w, window, cx| {
        focus_side(Side::Left)(w, window, cx);
    });
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    snapped(cx, &shell, true);
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    snapped(cx, &shell, false);
}

#[gpui_kit::test]
fn a_zoom_snaps_when_the_zoomed_slot_closes(cx: &mut TestAppContext) {
    use kimun_notes::logic::layout_tree::Axis;
    let shell = four_sides(cx);
    // A second slot on the left, so FILES' slot is not the last there.
    ws_update(cx, &shell, |w, _, _| {
        let files = w.side_slots(Side::Left)[0];
        w.layout.split_slot(files, Axis::Vertical).unwrap();
    });
    let mut slot = None;
    ws_update(cx, &shell, |w, window, cx| {
        slot = Some(w.layout.view_slot(&DrawerView::Files).unwrap());
        w.focus_slot(slot.unwrap(), window, cx);
    });
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| {
        w.close_slot(slot.unwrap(), window, cx)
    });
    assert_eq!(cx.read(|cx| shell.workspace.read(cx).layout.zoomed()), None);
    snapped(cx, &shell, false);
}

#[gpui_kit::test]
fn a_zoom_snaps_when_the_zoomed_view_is_hidden_through_the_rail(cx: &mut TestAppContext) {
    let shell = four_sides(cx);
    ws_update(cx, &shell, |w, window, cx| {
        focus_side(Side::Left)(w, window, cx);
    });
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| {
        w.activate_rail_view(DrawerView::Files, window, cx)
    });
    snapped(cx, &shell, false);
    assert_eq!(cx.read(|cx| shell.workspace.read(cx).layout.zoomed()), None);
}

/// A zoomed cell that collapsed in a small window has no cell to shrink
/// into: the exit snaps. The last child of a split collapses first: the
/// right slot.
#[gpui_kit::test]
fn a_zoom_snaps_when_its_cell_collapsed_before_the_exit(cx: &mut TestAppContext) {
    let shell = four_sides(cx);
    ws_update(cx, &shell, |w, window, cx| {
        focus_side(Side::Right)(w, window, cx);
    });
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    settle(cx, &shell);
    cx.simulate_window_resize(
        shell.handle,
        gpui_kit::size(gpui_kit::px(560.), gpui_kit::px(800.)),
    );
    settle(cx, &shell);
    let outline = Leaf::Slot(cx.read(|cx| shell.workspace.read(cx).side_slots(Side::Right)[0]));
    assert!(
        cx.read(|cx| shell.workspace.read(cx).collapsed.contains(&outline)),
        "OUTLINE collapsed in the arrangement"
    );
    ws_update(cx, &shell, |w, window, cx| w.leave_zoom(window, cx));
    snapped(cx, &shell, false);
}

/// Another tab ends a zoom on the editor: it snaps.
#[gpui_kit::test]
fn a_zoom_snaps_when_another_tab_shows(cx: &mut TestAppContext) {
    use super::start_tests::{drive, open_started_motion, runtime, vault_start};
    use crate::startup::FirstNote;
    use crate::test_vault::test_vault;
    use kimun_core::nfs::VaultPath;
    let rt = runtime();
    let _guard = rt.enter();
    let v = rt.block_on(test_vault(&[("a.md", "alpha"), ("b.md", "beta")], &[]));
    let started = open_started_motion(
        cx,
        vault_start(&v, FirstNote::Note(VaultPath::new("a.md"))),
        v.settings.clone(),
        false,
        false,
    );
    drive(&rt, cx, |cx| started.text(cx) == "alpha");
    let shell = Shell {
        handle: started.handle,
        workspace: started.workspace.clone(),
    };
    ws_update(cx, &shell, |w, window, cx| {
        w.focus_panel(Panel::Editor, window, cx);
    });
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    settle(cx, &shell);
    assert_eq!(zoom_presence(cx, &shell), (1.0, 1.0));
    started.workspace.update(cx, |w, cx| {
        w.open_note_in_new_tab(VaultPath::new("b.md"), cx)
    });
    assert_eq!(cx.read(|cx| shell.workspace.read(cx).layout.zoomed()), None);
    snapped(cx, &shell, false);
    // Let the open finish while the runtime is entered.
    drive(&rt, cx, |cx| started.text(cx) == "beta");
}

/// A rail click that draws a hidden slot ends the zoom: the slot opens
/// under the zoomed view while it shrinks to its cell, as that cell
/// is drawn on each frame.
#[gpui_kit::test]
fn an_exit_runs_with_a_slot_that_opens(cx: &mut TestAppContext) {
    let shell = four_sides(cx);
    // OUTLINE's side hidden, FILES zoomed.
    ws_update(cx, &shell, |w, window, cx| {
        w.toggle_side(Side::Right, window, cx);
        focus_side(Side::Left)(w, window, cx);
    });
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| {
        w.activate_rail_view(DrawerView::Outline, window, cx)
    });
    frame(cx, &shell);
    assert_eq!(cx.read(|cx| shell.workspace.read(cx).layout.zoomed()), None);
    assert!(zoom_moving(cx, &shell), "the exit moves");
    // In the slot's frame stage (the first 120 ms).
    wait(cx, 60);
    frame(cx, &shell);
    let outline = bounds(cx, &shell, slot_id(DrawerView::Outline)).expect("OUTLINE opens");
    settle(cx, &shell);
    let full = bounds(cx, &shell, slot_id(DrawerView::Outline)).unwrap();
    assert!(
        f32::from(outline.size.width) < f32::from(full.size.width) - 1.0,
        "OUTLINE grows: {outline:?} then {full:?}"
    );
    assert!(!zoom_moving(cx, &shell));
    // The view ends on its cell as drawn now.
    let files = bounds(cx, &shell, slot_id(DrawerView::Files)).unwrap();
    let editor = bounds(cx, &shell, "editor-panel").unwrap();
    assert!(
        near(files.right() + gpui_kit::px(1.), editor.left()) || files.right() <= editor.left()
    );
}

/// A zoom on another leaf in the middle of an exit starts from the
/// rectangle on screen, not from the new leaf's cell. The view in it
/// changes at once, and it is drawn once (ADR-0060, amendment item 4).
#[gpui_kit::test]
fn a_leaf_change_mid_exit_starts_from_the_rectangle_on_screen(cx: &mut TestAppContext) {
    let shell = four_sides(cx);
    ws_update(cx, &shell, |w, window, cx| {
        focus_side(Side::Left)(w, window, cx);
    });
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    settle(cx, &shell);
    ws_update(cx, &shell, |w, window, cx| w.leave_zoom(window, cx));
    frame(cx, &shell);
    // An exit fades the content first: at 150 ms the rectangle shrinks.
    wait(cx, 150);
    frame(cx, &shell);
    let before = bounds(cx, &shell, ZOOM_VIEW_ID).expect("the exit moves");
    let (frame_value, _) = zoom_presence(cx, &shell);
    assert!(
        frame_value > 0.0 && frame_value < 1.0,
        "in the frame stage: {frame_value}"
    );
    ws_update(cx, &shell, |w, window, cx| {
        w.focus_panel(Panel::Editor, window, cx);
        w.toggle_zoom(window, cx);
    });
    frame(cx, &shell);
    assert_eq!(
        cx.read(|cx| shell.workspace.read(cx).layout.zoomed()),
        Some(Leaf::Editor)
    );
    let after = bounds(cx, &shell, ZOOM_VIEW_ID).expect("the enter moves");
    assert!(same(after, before), "{after:?} after {before:?}");
    assert_eq!(count(cx, &shell, "editor-panel"), 1, "the editor once");
    settle(cx, &shell);
    assert!(!zoom_moving(cx, &shell));
    assert_eq!(zoom_presence(cx, &shell), (1.0, 1.0));
    assert_eq!(
        cx.read(|cx| shell.workspace.read(cx).layout.zoomed()),
        Some(Leaf::Editor)
    );
}

// ── one builder for the zoomed view ──────────────────────────────────────

/// Whether `inner` lies inside `outer`, within 1 px.
fn inside(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    let px = |p: Pixels| f32::from(p);
    px(inner.left()) >= px(outer.left()) - 1.0
        && px(inner.top()) >= px(outer.top()) - 1.0
        && px(inner.right()) <= px(outer.right()) + 1.0
        && px(inner.bottom()) <= px(outer.bottom()) + 1.0
}

/// A slot zoom draws one zoom button on every frame of its motion: only
/// the zoomed view's footer carries it, not the arrangement's.
#[gpui_kit::test]
fn a_moving_slot_zoom_draws_one_zoom_button(cx: &mut TestAppContext) {
    use crate::status_row::{ZOOM_ID, ZOOM_RESTORE_ID};
    let shell = four_sides(cx);
    zoom_side(cx, &shell, Side::Left);
    frame(cx, &shell);
    let mut last = 0;
    for millis in [60, 120, 160] {
        wait(cx, millis - last);
        last = millis;
        frame(cx, &shell);
        let zoom = count(cx, &shell, ZOOM_ID);
        let restore = count(cx, &shell, ZOOM_RESTORE_ID);
        assert!(zoom <= 1 && restore <= 1, "{millis} ms: {zoom}, {restore}");
        if millis == 160 {
            assert_eq!((zoom, restore), (1, 1), "the content stage");
        }
    }
    settle(cx, &shell);
    assert_eq!(count(cx, &shell, ZOOM_ID), 1);
    assert_eq!(count(cx, &shell, ZOOM_RESTORE_ID), 1);
}

/// A workspace that is zoomed before its first frame draws the zoom at
/// rest at once, with no motion (spec item 8, the first frame). Two rules
/// give this: the first frame snaps every key, and the zoom key enters at
/// rest (`Enter::AtRest`). Each one alone keeps the zoom at rest.
#[gpui_kit::test]
fn a_zoom_on_the_first_frame_is_at_rest(cx: &mut TestAppContext) {
    let mut layout = shell_tree::restore(&gui(FOUR_SIDES), shell_tree::RESTORE_CAPS);
    let slot = Leaf::Slot(layout.slots()[0]);
    layout.focus(Focus::Leaf(slot));
    layout.zoom(Some(slot));
    let shell = open_shell_layout(cx, 1200., layout, "", false, LayoutStore::Off, false);
    frame(cx, &shell);
    assert_eq!(
        cx.read(|cx| shell.workspace.read(cx).zoom_draw()),
        ZoomDraw::Rest(slot)
    );
    assert_eq!(zoom_presence(cx, &shell), (1.0, 1.0));
    let id = view_id(slot, &shell, cx);
    let at = bounds(cx, &shell, id).expect("the zoomed view is drawn");
    let area = bounds(cx, &shell, super::tree_view::TREE_AREA_ID).expect("the tree is drawn");
    assert!(near(at.size.width, area.size.width), "{at:?} in {area:?}");
}

/// A zoomed slot's footer and its view's layout read one rule. In every
/// frame of an enter and an exit, the zoom segment shows exactly when the
/// draw plan gives the slot its wide layout (`SlotContext.zoomed`).
#[gpui_kit::test]
fn a_zoomed_slot_footer_and_layout_agree(cx: &mut TestAppContext) {
    use crate::status_row::ZOOM_ID;
    let shell = four_sides(cx);
    zoom_side(cx, &shell, Side::Left);
    let slot = cx.read(|cx| shell.workspace.read(cx).layout.zoomed().unwrap());
    let mut seen = (false, false);
    let mut check = |cx: &mut TestAppContext, step: &str| {
        frame(cx, &shell);
        let wide =
            cx.read(|cx| shell.workspace.read(cx).draw_plan.borrow().zoomed_view() == Some(slot));
        let footer = count(cx, &shell, ZOOM_ID) == 1;
        assert_eq!(footer, wide, "{step}: footer {footer}, wide layout {wide}");
        if wide { seen.1 = true } else { seen.0 = true }
    };
    for step in 0..12 {
        check(cx, &format!("enter, step {step}"));
        wait(cx, 20);
    }
    ws_update(cx, &shell, |w, window, cx| w.toggle_zoom(window, cx));
    for step in 0..12 {
        check(cx, &format!("exit, step {step}"));
        wait(cx, 20);
    }
    assert_eq!(seen, (true, true), "both layouts were drawn");
}

/// The zoomed editor keeps its groups at cell size in the frame stage,
/// with no zoom segment. From the content stage on it shows its group
/// alone, with the zoom segment.
#[gpui_kit::test]
fn the_editor_shows_its_groups_until_the_content_stage(cx: &mut TestAppContext) {
    use super::start_tests::{drive, open_started_motion, runtime, vault_start};
    use crate::startup::FirstNote;
    use crate::status_row::ZOOM_ID;
    use crate::test_vault::test_vault;
    use kimun_core::nfs::VaultPath;
    use kimun_notes::logic::layout_tree::Axis;
    let rt = runtime();
    let _guard = rt.enter();
    let v = rt.block_on(test_vault(&[("a.md", "alpha"), ("b.md", "beta")], &[]));
    let started = open_started_motion(
        cx,
        vault_start(&v, FirstNote::Note(VaultPath::new("a.md"))),
        v.settings.clone(),
        false,
        false,
    );
    drive(&rt, cx, |cx| started.text(cx) == "alpha");
    started.workspace.update(cx, |w, cx| {
        w.open_note_in_split(VaultPath::new("b.md"), Axis::Horizontal, cx)
    });
    drive(&rt, cx, |cx| started.text(cx) == "beta");
    let shell = Shell {
        handle: started.handle,
        workspace: started.workspace.clone(),
    };
    settle(cx, &shell);
    assert_eq!(count(cx, &shell, "editor"), 2, "two groups");
    ws_update(cx, &shell, |w, window, cx| {
        w.focus_panel(Panel::Editor, window, cx);
        w.toggle_zoom(window, cx);
    });
    frame(cx, &shell);
    wait(cx, 60);
    frame(cx, &shell);
    assert!(zoom_presence(cx, &shell).1 == 0.0, "the frame stage");
    assert_eq!(count(cx, &shell, "editor"), 2, "the groups stay");
    assert_eq!(count(cx, &shell, ZOOM_ID), 0, "no zoom segment yet");
    settle(cx, &shell);
    assert_eq!(count(cx, &shell, "editor"), 1, "the group alone");
    assert_eq!(count(cx, &shell, ZOOM_ID), 1);
}

/// The zoomed view sits under one wrapper at rest and in motion, so its
/// element path does not change at the end of the motion.
#[gpui_kit::test]
fn the_zoomed_view_has_one_wrapper_at_rest_and_in_motion(cx: &mut TestAppContext) {
    let shell = four_sides(cx);
    zoom_side(cx, &shell, Side::Left);
    frame(cx, &shell);
    wait(cx, 60);
    frame(cx, &shell);
    let files = slot_id(DrawerView::Files);
    let wrapper = bounds(cx, &shell, ZOOM_VIEW_ID).expect("the wrapper in motion");
    let view = bounds(cx, &shell, files.clone()).expect("the view in motion");
    assert!(inside(view, wrapper), "{view:?} in {wrapper:?}");
    settle(cx, &shell);
    let wrapper = bounds(cx, &shell, ZOOM_VIEW_ID).expect("the wrapper at rest");
    let view = bounds(cx, &shell, files).expect("the view at rest");
    assert!(inside(view, wrapper), "{view:?} in {wrapper:?}");
}
