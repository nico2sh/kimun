//! Slot motion (ADR-0060, slice one): the per-slot store, then the layout
//! pass that draws it. A real `Workspace` in a headless window with motion
//! on (`open_animated`), time stepped by the executor clock.
#![cfg(test)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Context, IntoElement, Render, TestAppContext, Window,
    WindowOptions, div,
};
use kimun_notes::logic::layout::Side;
use kimun_notes::logic::layout_tree::{RailPosition, SlotId};

use super::LayoutStore;
use super::motion::{CellKey, Enter, FocusTarget, Motion, MotionKey, Siblings, Spec, ValueSpec};
use super::motion_test_support::slot_width;
use super::tests::{Shell, gui, open_animated, open_shell_motion};
use crate::motion::{SnapFacts, Speed};

fn left_slot(shell: &Shell, cx: &TestAppContext) -> SlotId {
    cx.read(|cx| shell.workspace.read(cx).side_slots(Side::Left)[0])
}

pub(super) fn wait(cx: &mut TestAppContext, millis: u64) {
    cx.executor().advance_clock(Duration::from_millis(millis));
}

/// A view that samples one slot's presence in its render, as the layout
/// pass does: the kit asks for the next frame only during a draw.
struct Probe {
    motion: Rc<RefCell<Motion>>,
    key: MotionKey,
    enter: Enter,
    speed: Speed,
    present: Rc<Cell<bool>>,
    out: Rc<Cell<f32>>,
}

impl Render for Probe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let value = self.motion.borrow_mut().sample(
            self.key,
            self.present.get(),
            self.speed,
            self.enter,
            window,
            cx,
        );
        self.out.set(value.frame);
        div()
    }
}

struct Rig {
    handle: AnyWindowHandle,
    motion: Rc<RefCell<Motion>>,
    present: Rc<Cell<bool>>,
    out: Rc<Cell<f32>>,
}

impl Rig {
    fn new(cx: &mut TestAppContext, present: bool) -> Rig {
        let shell = open_animated(cx);
        let slot = left_slot(&shell, cx);
        Rig::keyed(
            cx,
            MotionKey::Slot(slot),
            present,
            Enter::AtRest,
            Speed::Standard,
        )
    }

    /// A rig sampling `key`, in a window of its own.
    fn keyed(
        cx: &mut TestAppContext,
        key: MotionKey,
        present: bool,
        enter: Enter,
        speed: Speed,
    ) -> Rig {
        let motion = Rc::new(RefCell::new(Motion::default()));
        let present = Rc::new(Cell::new(present));
        let out = Rc::new(Cell::new(f32::NAN));
        let probe = Probe {
            motion: motion.clone(),
            key,
            enter,
            speed,
            present: present.clone(),
            out: out.clone(),
        };
        let (handle, _) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| probe))
            })
            .expect("open the probe window");
        Rig {
            handle,
            motion,
            present,
            out,
        }
    }

    /// Draw one frame toward `present`: the presence it sampled.
    fn frame(&self, cx: &mut TestAppContext, present: bool) -> f32 {
        self.present.set(present);
        cx.update_window(self.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        self.out.get()
    }
}

#[gpui_kit::test]
fn a_new_slot_adopts_its_target_on_the_first_sample(cx: &mut TestAppContext) {
    assert_eq!(Rig::new(cx, true).frame(cx, true), 1.0);
    assert_eq!(Rig::new(cx, false).frame(cx, false), 0.0);
}

#[gpui_kit::test]
fn presence_moves_over_the_standard_duration(cx: &mut TestAppContext) {
    let rig = Rig::new(cx, false);
    assert_eq!(rig.frame(cx, false), 0.0);
    rig.frame(cx, true);
    wait(cx, 100);
    let middle = rig.frame(cx, true);
    assert!(middle > 0.0 && middle < 1.0, "after 100 ms: {middle}");
    wait(cx, 300);
    assert_eq!(rig.frame(cx, true), 1.0);
}

#[gpui_kit::test]
fn reduced_motion_adopts_the_end_state_at_once(cx: &mut TestAppContext) {
    let rig = Rig::new(cx, false);
    assert_eq!(rig.frame(cx, false), 0.0);
    cx.update(|cx| cx.set_reduce_motion(true));
    assert_eq!(rig.frame(cx, true), 1.0);
}

#[gpui_kit::test]
fn a_snapping_frame_adopts_the_target_at_once(cx: &mut TestAppContext) {
    let rig = Rig::new(cx, false);
    assert_eq!(rig.frame(cx, false), 0.0);
    rig.motion.borrow_mut().begin_frame(SnapFacts {
        viewport_changed: true,
        ..SnapFacts::default()
    });
    assert_eq!(rig.frame(cx, true), 1.0);
}

// ---- The layout pass: a slot opens and closes over time.

use kimun_notes::logic::layout_tree::{Focus, Leaf};
use kimun_notes::logic::nav::DrawerView;

use super::tree_view::move_button_id;
use super::{slot_content_id, slot_id};

pub(super) fn toggle_left(cx: &mut TestAppContext, shell: &Shell) {
    cx.update_window(shell.handle, |_, window, cx| {
        shell
            .workspace
            .update(cx, |w, cx| w.toggle_side(Side::Left, window, cx))
    })
    .unwrap();
}

pub(super) fn frame(cx: &mut TestAppContext, shell: &Shell) {
    cx.update_window(shell.handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
}

fn content_width(cx: &mut TestAppContext, shell: &Shell) -> Option<f32> {
    cx.update_window(shell.handle, |_, window, _| {
        window
            .try_find(slot_content_id(DrawerView::Files))
            .map(|content| f32::from(content.bounds().size.width))
    })
    .unwrap()
}

/// A shell whose left slot shows FILES at rest, and that width.
fn open_with_files(cx: &mut TestAppContext) -> (Shell, f32) {
    let shell = open_animated(cx);
    frame(cx, &shell);
    let full = slot_width(cx, &shell, DrawerView::Files).expect("the left slot shows FILES");
    (shell, full)
}

/// The left slot closed and finished closing.
fn close_left_and_rest(cx: &mut TestAppContext, shell: &Shell) {
    toggle_left(cx, shell);
    frame(cx, shell);
    wait(cx, 400);
    frame(cx, shell);
    assert_eq!(
        slot_width(cx, shell, DrawerView::Files),
        None,
        "the slot rests closed"
    );
}

#[gpui_kit::test]
fn a_slot_opens_over_time_and_the_editor_follows(cx: &mut TestAppContext) {
    let (shell, full) = open_with_files(cx);
    close_left_and_rest(cx, &shell);
    toggle_left(cx, &shell);
    frame(cx, &shell);
    let start = slot_width(cx, &shell, DrawerView::Files).expect("the opening slot is drawn");
    assert!(start < 1.0, "at 0 ms: {start}");
    // The frame moves in the first part of the motion and eases out: it is
    // well on its way, and not yet there, a little into it.
    wait(cx, 30);
    frame(cx, &shell);
    let middle = slot_width(cx, &shell, DrawerView::Files).unwrap();
    assert!(middle > 1.0 && middle < full - 1.0, "at 30 ms: {middle}");
    wait(cx, 400);
    frame(cx, &shell);
    let end = slot_width(cx, &shell, DrawerView::Files).unwrap();
    assert!((end - full).abs() < 0.5, "at rest: {end} against {full}");
}

#[gpui_kit::test]
fn a_slot_closing_is_drawn_until_its_motion_ends(cx: &mut TestAppContext) {
    let (shell, full) = open_with_files(cx);
    toggle_left(cx, &shell);
    frame(cx, &shell);
    wait(cx, 100);
    frame(cx, &shell);
    let middle =
        slot_width(cx, &shell, DrawerView::Files).expect("the leaving slot is still drawn");
    assert!(middle > 0.0 && middle < full, "at 100 ms: {middle}");
    wait(cx, 400);
    frame(cx, &shell);
    assert_eq!(slot_width(cx, &shell, DrawerView::Files), None);
}

#[gpui_kit::test]
fn the_model_changes_on_the_toggle_frame(cx: &mut TestAppContext) {
    let (shell, _) = open_with_files(cx);
    let slot = left_slot(&shell, cx);
    cx.update_window(shell.handle, |_, window, cx| {
        shell
            .workspace
            .update(cx, |w, cx| w.focus_slot(slot, window, cx))
    })
    .unwrap();
    assert!(cx.read(|cx| matches!(
        shell.workspace.read(cx).layout.focused(),
        Focus::Leaf(Leaf::Slot(_))
    )));
    toggle_left(cx, &shell);
    cx.read(|cx| {
        let w = shell.workspace.read(cx);
        assert_eq!(w.layout.shown(slot), None, "no view shown");
        assert!(matches!(w.layout.focused(), Focus::Leaf(Leaf::Editor)));
    });
    // Still drawn: the screen has not caught up, the model has.
    frame(cx, &shell);
    assert!(slot_width(cx, &shell, DrawerView::Files).is_some());
}

#[gpui_kit::test]
fn a_pinned_slot_keeps_its_content_width_while_it_opens(cx: &mut TestAppContext) {
    let (shell, full) = open_with_files(cx);
    close_left_and_rest(cx, &shell);
    toggle_left(cx, &shell);
    frame(cx, &shell);
    wait(cx, 30);
    frame(cx, &shell);
    let moving = content_width(cx, &shell).expect("the content is drawn");
    assert!(
        slot_width(cx, &shell, DrawerView::Files).unwrap() < full - 1.0,
        "still opening"
    );
    wait(cx, 400);
    frame(cx, &shell);
    let rest = content_width(cx, &shell).unwrap();
    assert!(moving > 1.0);
    assert!(
        (moving - rest).abs() < 0.5,
        "{moving} while opening, {rest} at rest"
    );
}

/// Click the `⋯` of the FILES slot and ask for its move chooser: whether
/// the chooser opened.
fn move_chooser_opens(cx: &mut TestAppContext, shell: &Shell) -> bool {
    cx.update_window(shell.handle, |_, window, cx| {
        window.click(move_button_id(DrawerView::Files), cx);
        window.render_frame(cx);
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.read(|cx| shell.workspace.read(cx).move_chooser_rows(cx).is_some())
}

/// FILES over FIND on the left, then the editor, with motion on: the move
/// chooser has a slot to move into.
fn open_stacked(cx: &mut TestAppContext) -> Shell {
    let layout = gui("[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
         { weight = 0.2, split = \"vertical\", children = [\n\
           { weight = 0.5, views = [\"files\"], shown = \"files\" },\n\
           { weight = 0.5, views = [\"find\"], shown = \"find\" },\n] },\n\
         { weight = 0.8, editor = true },\n]\n");
    let shell = open_shell_motion(cx, 1000., &layout, "", false, LayoutStore::Off, false);
    frame(cx, &shell);
    shell
}

#[gpui_kit::test]
fn a_resting_slot_opens_its_move_chooser(cx: &mut TestAppContext) {
    let shell = open_stacked(cx);
    assert!(move_chooser_opens(cx, &shell));
}

#[gpui_kit::test]
fn a_leaving_slot_takes_no_click(cx: &mut TestAppContext) {
    let shell = open_stacked(cx);
    toggle_left(cx, &shell);
    frame(cx, &shell);
    // The content is fading and the frame is still whole: the button is in
    // view, and the slot has already left the model.
    wait(cx, 40);
    frame(cx, &shell);
    assert!(
        slot_width(cx, &shell, DrawerView::Files).is_some(),
        "still leaving"
    );
    assert!(
        !move_chooser_opens(cx, &shell),
        "the leaving slot took a click"
    );
    cx.read(|cx| {
        let focus = shell.workspace.read(cx).layout.focused();
        assert!(matches!(focus, Focus::Leaf(Leaf::Editor)), "{focus:?}");
    });
}

// ---- The snap list.

use gpui_kit::{px, size};

use super::tests::HEIGHT;

pub(super) fn resize(cx: &mut TestAppContext, shell: &Shell, width: f32) {
    cx.simulate_window_resize(shell.handle, size(px(width), px(HEIGHT)));
}

fn files_over_find_height(cx: &mut TestAppContext, shell: &Shell, view: DrawerView) -> Option<f32> {
    cx.update_window(shell.handle, |_, window, _| {
        window
            .try_find(slot_id(view))
            .map(|slot| f32::from(slot.bounds().size.height))
    })
    .unwrap()
}

#[gpui_kit::test]
fn a_reversed_toggle_does_not_jump(cx: &mut TestAppContext) {
    let (shell, full) = open_with_files(cx);
    toggle_left(cx, &shell);
    frame(cx, &shell);
    // The content fades first, then the frame closes: well into the close.
    wait(cx, 150);
    frame(cx, &shell);
    let closing = slot_width(cx, &shell, DrawerView::Files).expect("still closing");
    assert!(closing < full - 1.0 && closing > 1.0, "{closing}");
    // Open it again on the very next frame: it grows from where it is.
    toggle_left(cx, &shell);
    frame(cx, &shell);
    let reversed = slot_width(cx, &shell, DrawerView::Files).unwrap();
    assert!(
        (reversed - closing).abs() < 1.0,
        "{reversed} after {closing}"
    );
    // And it keeps opening from there.
    wait(cx, 20);
    frame(cx, &shell);
    assert!(
        slot_width(cx, &shell, DrawerView::Files).unwrap() > reversed,
        "it grows"
    );
}

#[gpui_kit::test]
fn a_layout_is_drawn_in_place_on_the_first_frame(cx: &mut TestAppContext) {
    let (_shell, full) = open_with_files(cx);
    assert!(
        full > 1.0,
        "a shown slot is at full width on the first frame"
    );
    let hidden = gui("[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
         { weight = 0.2, views = [\"files\"] },\n\
         { weight = 0.8, editor = true },\n]\n");
    let shell = open_shell_motion(cx, 1000., &hidden, "", false, LayoutStore::Off, false);
    frame(cx, &shell);
    assert_eq!(
        slot_width(cx, &shell, DrawerView::Files),
        None,
        "a hidden slot is not drawn"
    );
}

#[gpui_kit::test]
fn a_window_resize_during_a_motion_ends_it(cx: &mut TestAppContext) {
    let (shell, full) = open_with_files(cx);
    close_left_and_rest(cx, &shell);
    toggle_left(cx, &shell);
    frame(cx, &shell);
    wait(cx, 30);
    frame(cx, &shell);
    assert!(
        slot_width(cx, &shell, DrawerView::Files).unwrap() < full - 1.0,
        "still opening"
    );
    resize(cx, &shell, 900.);
    frame(cx, &shell);
    let after = slot_width(cx, &shell, DrawerView::Files).unwrap();
    wait(cx, 400);
    frame(cx, &shell);
    let rest = slot_width(cx, &shell, DrawerView::Files).unwrap();
    assert!(
        (after - rest).abs() < 0.5,
        "{after} after the resize, {rest} at rest"
    );
}

#[gpui_kit::test]
fn leaving_zoom_draws_the_other_slots_in_place(cx: &mut TestAppContext) {
    let shell = open_stacked(cx);
    let find = files_over_find_height(cx, &shell, DrawerView::Find).expect("FIND is drawn");
    let files = left_slot(&shell, cx);
    cx.update_window(shell.handle, |_, window, cx| {
        shell.workspace.update(cx, |w, cx| {
            w.focus_slot(files, window, cx);
            w.toggle_zoom(window, cx);
        })
    })
    .unwrap();
    frame(cx, &shell);
    wait(cx, 170);
    frame(cx, &shell);
    cx.update_window(shell.handle, |_, window, cx| {
        shell.workspace.update(cx, |w, cx| w.leave_zoom(window, cx))
    })
    .unwrap();
    frame(cx, &shell);
    // The zoom moves out, and the other slots are in place once it ends.
    wait(cx, 400);
    frame(cx, &shell);
    let back = files_over_find_height(cx, &shell, DrawerView::Find).expect("FIND is drawn again");
    assert!(
        (back - find).abs() < 0.5,
        "{back} after zoom, {find} before"
    );
}

#[gpui_kit::test]
fn a_narrow_window_shows_no_motion_for_a_collapsed_slot(cx: &mut TestAppContext) {
    let (shell, _) = open_with_files(cx);
    close_left_and_rest(cx, &shell);
    resize(cx, &shell, 420.);
    frame(cx, &shell);
    toggle_left(cx, &shell);
    for millis in [0, 100, 400] {
        wait(cx, millis);
        frame(cx, &shell);
        assert_eq!(
            slot_width(cx, &shell, DrawerView::Files),
            None,
            "a collapsed slot at {millis} ms"
        );
    }
}

#[test]
fn the_frame_facts_name_what_changed() {
    use kimun_notes::logic::layout_tree::LayoutTree;
    use kimun_notes::logic::nav::DrawerView;
    let mut tree = LayoutTree::default_layout(DrawerView::Files);
    let one = tree.region().shown();
    let (two, _) = tree.region_mut().new_tab();
    let a = size(px(1000.), px(480.));
    let b = size(px(900.), px(480.));
    let left = RailPosition::Left;
    let mut motion = Motion::default();
    let first = motion.frame_facts(a, false, left, one);
    assert!(first.snap.first_frame && !first.snap.viewport_changed && !first.tab_changed);
    let rest = motion.frame_facts(a, false, left, one);
    assert_eq!(rest.snap, SnapFacts::default());
    assert!(!rest.tab_changed);
    assert!(
        motion
            .frame_facts(b, false, left, one)
            .snap
            .viewport_changed
    );
    assert!(motion.frame_facts(b, true, left, one).snap.divider_drag);
    assert!(
        motion.frame_facts(b, false, left, two).tab_changed,
        "another tab shows"
    );
    assert!(!motion.frame_facts(b, false, left, two).tab_changed);
    assert!(
        motion
            .frame_facts(b, false, RailPosition::Right, two)
            .snap
            .rail_moved,
        "a changed rail position is a fact"
    );
    assert!(
        !motion
            .frame_facts(b, false, RailPosition::Right, two)
            .snap
            .rail_moved
    );
}

#[gpui_kit::test]
fn a_closing_frame_eases_out_and_does_not_slam_shut(cx: &mut TestAppContext) {
    let (shell, full) = open_with_files(cx);
    toggle_left(cx, &shell);
    frame(cx, &shell);
    // The content fades for the first 80 ms and the frame stays whole.
    wait(cx, 40);
    frame(cx, &shell);
    assert!((slot_width(cx, &shell, DrawerView::Files).unwrap() - full).abs() < 0.5);
    // Then the frame closes: fast at first, soft at the end.
    wait(cx, 60);
    frame(cx, &shell);
    let at_100 = slot_width(cx, &shell, DrawerView::Files).unwrap();
    assert!(
        at_100 > 0.4 * full && at_100 < 0.8 * full,
        "{at_100} at 100 ms"
    );
    wait(cx, 40);
    frame(cx, &shell);
    let at_140 = slot_width(cx, &shell, DrawerView::Files).unwrap();
    assert!(at_140 < 0.3 * full, "{at_140} at 140 ms: nearly closed");
}

// ---- Whole-tree changes and moved views (review of slice one).

use super::palette::PaletteRun;
use super::presets::PresetCommand;

/// FILES left, the editor, OUTLINE right, both shown, with motion on.
pub(super) fn open_files_and_outline(cx: &mut TestAppContext) -> Shell {
    let layout = gui("[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
         { weight = 0.2, views = [\"files\"], shown = \"files\" },\n\
         { weight = 0.6, editor = true },\n\
         { weight = 0.2, views = [\"outline\"], shown = \"outline\" },\n]\n");
    let shell = open_shell_motion(cx, 1200., &layout, "", false, LayoutStore::Off, false);
    frame(cx, &shell);
    shell
}

fn is_drawn(cx: &mut TestAppContext, shell: &Shell, view: DrawerView) -> bool {
    cx.update_window(shell.handle, |_, window, _| {
        window.try_find(slot_id(view)).is_some()
    })
    .unwrap()
}

#[gpui_kit::test]
fn resetting_the_layout_leaves_no_ghost_of_the_old_one(cx: &mut TestAppContext) {
    let shell = open_files_and_outline(cx);
    assert!(is_drawn(cx, &shell, DrawerView::Outline));
    cx.update_window(shell.handle, |_, window, cx| {
        shell.workspace.update(cx, |w, cx| {
            w.run_palette_row(PaletteRun::Preset(PresetCommand::ResetDefault), window, cx)
        });
        window.render_frame(cx);
    })
    .unwrap();
    // The default layout has no OUTLINE. The new layout is drawn at once.
    assert!(
        !is_drawn(cx, &shell, DrawerView::Outline),
        "a ghost OUTLINE"
    );
    wait(cx, 50);
    frame(cx, &shell);
    assert!(
        !is_drawn(cx, &shell, DrawerView::Outline),
        "a ghost OUTLINE"
    );
}

#[gpui_kit::test]
fn a_moved_view_is_not_drawn_in_its_old_slot_too(cx: &mut TestAppContext) {
    // FILES shown left, OUTLINE placed right but hidden: the right slot
    // shows nothing, and the left one is the last on its side.
    let layout = gui("[gui.layout]\nsplit = \"horizontal\"\nchildren = [\n\
         { weight = 0.2, views = [\"files\"], shown = \"files\" },\n\
         { weight = 0.6, editor = true },\n\
         { weight = 0.2, views = [\"outline\"] },\n]\n");
    let shell = open_shell_motion(cx, 1200., &layout, "", false, LayoutStore::Off, false);
    frame(cx, &shell);
    let slots = cx.read(|cx| shell.workspace.read(cx).layout.slots());
    let (left, right) = (slots[0], slots[1]);
    cx.update_window(shell.handle, |_, window, cx| {
        shell.workspace.update(cx, |w, cx| {
            w.move_into(DrawerView::Files, right, window, cx)
        });
        window.render_frame(cx);
    })
    .unwrap();
    // The left slot stays (last on its side) and shows nothing. One view is
    // one element: the old slot does not draw FILES again as it leaves.
    cx.read(|cx| {
        let w = shell.workspace.read(cx);
        assert_eq!(w.layout.view_slot(&DrawerView::Files), Some(right));
        assert_eq!(w.layout.shown(right), Some(DrawerView::Files));
        // The old slot closes over time, as a blank frame (the view is
        // drawn once, in its new slot).
        assert!(w.leaf_present(Leaf::Slot(left)), "the old frame closes");
    });
    wait(cx, 400);
    frame(cx, &shell);
    cx.read(|cx| {
        let w = shell.workspace.read(cx);
        assert!(!w.leaf_present(Leaf::Slot(left)), "and is gone after");
    });
}

/// (cell width, content width) of `view`'s slot, `None` while not drawn.
fn widths(cx: &mut TestAppContext, shell: &Shell, view: DrawerView) -> Option<(f32, f32)> {
    cx.update_window(shell.handle, |_, window, _| {
        let cell = window.try_find(slot_id(view))?;
        let content = window.try_find(slot_content_id(view))?;
        Some((
            f32::from(cell.bounds().size.width),
            f32::from(content.bounds().size.width),
        ))
    })
    .unwrap()
}

fn toggle_right(cx: &mut TestAppContext, shell: &Shell) {
    cx.update_window(shell.handle, |_, window, cx| {
        shell
            .workspace
            .update(cx, |w, cx| w.toggle_side(Side::Right, window, cx))
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_slot_that_is_not_moving_is_never_wider_than_its_cell(cx: &mut TestAppContext) {
    // Weights are relative: when the right slot closes, FILES ends wider
    // than it is now. FILES is not moving itself, so its content follows
    // its cell and is never cut at the right border.
    let shell = open_files_and_outline(cx);
    toggle_right(cx, &shell);
    frame(cx, &shell);
    for millis in [20, 40, 40, 40, 60] {
        wait(cx, millis);
        frame(cx, &shell);
        let (cell, content) = widths(cx, &shell, DrawerView::Files).expect("FILES is drawn");
        assert!(
            content <= cell + 0.5,
            "FILES content {content} in a cell of {cell}"
        );
    }
    // And back: opening the right slot shrinks FILES, still never cut.
    toggle_right(cx, &shell);
    frame(cx, &shell);
    for millis in [20, 40, 40, 40, 60] {
        wait(cx, millis);
        frame(cx, &shell);
        let (cell, content) = widths(cx, &shell, DrawerView::Files).expect("FILES is drawn");
        assert!(
            content <= cell + 0.5,
            "FILES content {content} in a cell of {cell}"
        );
    }
}

#[gpui_kit::test]
fn a_resting_slot_fills_its_cell_exactly_at_any_scale(cx: &mut TestAppContext) {
    // At rest nothing is pinned: the content is the cell, to the pixel, so
    // the surface's right border is never cut off.
    for scale in [1.0_f32, 1.25, 1.5, 2.0] {
        for width in [1000.0_f32, 1001.0, 1157.0, 1333.0] {
            let shell = open_animated(cx);
            cx.simulate_window_scale_factor_change(shell.handle, scale);
            resize(cx, &shell, width);
            frame(cx, &shell);
            wait(cx, 400);
            frame(cx, &shell);
            cx.update_window(shell.handle, |_, window, _| {
                let cell = window.find(slot_id(DrawerView::Files)).bounds();
                let content = window.find(slot_content_id(DrawerView::Files)).bounds();
                let gap = f32::from(cell.right()) - f32::from(content.right());
                assert!(
                    gap.abs() < 0.01,
                    "scale {scale}, width {width}: the content ends {gap} px from the cell"
                );
            })
            .unwrap();
        }
    }
}

// ---- Keys beyond slots (slice two).

fn first_tab(shell: &Shell, cx: &TestAppContext) -> kimun_notes::logic::editor_region::TabId {
    cx.read(|cx| shell.workspace.read(cx).layout.region().tabs()[0])
}

#[gpui_kit::test]
fn a_new_key_can_start_from_zero(cx: &mut TestAppContext) {
    let shell = open_animated(cx);
    let tab = MotionKey::Tab(first_tab(&shell, cx));
    let rig = Rig::keyed(cx, tab, true, Enter::FromZero, Speed::Quick);
    assert_eq!(rig.frame(cx, true), 0.0, "a new key starts from 0");
    wait(cx, 60);
    let middle = rig.frame(cx, true);
    assert!(middle > 0.0 && middle < 1.0, "after 60 ms: {middle}");
    wait(cx, 200);
    assert_eq!(rig.frame(cx, true), 1.0);
    let rest = Rig::keyed(cx, tab, true, Enter::AtRest, Speed::Quick);
    assert_eq!(
        rest.frame(cx, true),
        1.0,
        "at rest a new key adopts its target"
    );
}

#[gpui_kit::test]
fn a_snapping_frame_ignores_from_zero(cx: &mut TestAppContext) {
    let shell = open_animated(cx);
    let tab = MotionKey::Tab(first_tab(&shell, cx));
    let rig = Rig::keyed(cx, tab, true, Enter::FromZero, Speed::Quick);
    rig.motion.borrow_mut().begin_frame(SnapFacts {
        viewport_changed: true,
        ..SnapFacts::default()
    });
    assert_eq!(rig.frame(cx, true), 1.0);
}

#[gpui_kit::test]
fn snap_next_frame_snaps_once(cx: &mut TestAppContext) {
    let rig = Rig::keyed(cx, MotionKey::Rail, false, Enter::AtRest, Speed::Standard);
    assert_eq!(rig.frame(cx, false), 0.0);
    rig.motion.borrow_mut().snap_next_frame();
    rig.motion.borrow_mut().begin_frame(SnapFacts::default());
    assert_eq!(rig.frame(cx, true), 1.0, "adopted at once");
    rig.motion.borrow_mut().begin_frame(SnapFacts::default());
    assert_eq!(rig.frame(cx, false), 1.0, "the next change moves again");
    wait(cx, 300);
    assert!(rig.frame(cx, false) < 1.0);
}

// ---- The generic store and one sampling call (consolidation).

/// A view that samples a list of specs in its render, with one call.
struct SpecProbe {
    motion: Rc<RefCell<Motion>>,
    specs: Rc<RefCell<Vec<Spec>>>,
}

impl Render for SpecProbe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.motion
            .borrow_mut()
            .sample_all(&self.specs.borrow(), window, cx);
        div()
    }
}

pub(super) struct SpecRig {
    handle: AnyWindowHandle,
    pub(super) motion: Rc<RefCell<Motion>>,
    specs: Rc<RefCell<Vec<Spec>>>,
}

impl SpecRig {
    pub(super) fn new(cx: &mut TestAppContext) -> SpecRig {
        let motion = Rc::new(RefCell::new(Motion::default()));
        let specs = Rc::new(RefCell::new(Vec::new()));
        let probe = SpecProbe {
            motion: motion.clone(),
            specs: specs.clone(),
        };
        let (handle, _) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| probe))
            })
            .expect("open the probe window");
        SpecRig {
            handle,
            motion,
            specs,
        }
    }

    /// Draw one frame sampling `specs`.
    pub(super) fn frame(&self, cx: &mut TestAppContext, specs: Vec<Spec>) {
        *self.specs.borrow_mut() = specs;
        cx.update_window(self.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
}

pub(super) fn spec(key: MotionKey, present: bool, speed: Speed, enter: Enter) -> Spec {
    Spec {
        key,
        present,
        speed,
        enter,
    }
}

#[test]
fn a_snapshot_round_trips_by_type() {
    let mut motion = Motion::default();
    motion.remember(MotionKey::Rail, 7_u32);
    assert_eq!(motion.recall::<u32>(MotionKey::Rail), Some(7));
    assert_eq!(
        motion.recall::<String>(MotionKey::Rail),
        None,
        "another type"
    );
    assert_eq!(
        motion.recall::<u32>(MotionKey::TabStrip),
        None,
        "another key"
    );
}

#[gpui_kit::test]
fn an_unspecified_lingering_key_leaves_and_is_dropped(cx: &mut TestAppContext) {
    let shell = open_animated(cx);
    let tab = MotionKey::Tab(first_tab(&shell, cx));
    let rig = SpecRig::new(cx);
    rig.frame(cx, vec![spec(tab, true, Speed::Quick, Enter::AtRest)]);
    assert_eq!(rig.motion.borrow().presence(tab).frame, 1.0);
    rig.frame(cx, vec![]);
    wait(cx, 60);
    rig.frame(cx, vec![]);
    let frame = rig.motion.borrow().presence(tab).frame;
    assert!(frame > 0.0 && frame < 1.0, "leaving: {frame}");
    assert!(rig.motion.borrow().keys().contains(&tab), "still held");
    wait(cx, 300);
    rig.frame(cx, vec![]);
    assert!(rig.motion.borrow().keys().is_empty(), "gone with its frame");
}

#[gpui_kit::test]
fn an_unspecified_slot_is_dropped_at_once(cx: &mut TestAppContext) {
    let shell = open_animated(cx);
    let slot = MotionKey::Slot(left_slot(&shell, cx));
    let rig = SpecRig::new(cx);
    rig.frame(cx, vec![spec(slot, true, Speed::Standard, Enter::AtRest)]);
    assert!(rig.motion.borrow().keys().contains(&slot));
    rig.frame(cx, vec![]);
    assert!(rig.motion.borrow().keys().is_empty());
}

#[gpui_kit::test]
fn after_parent_starts_from_zero_only_when_the_parent_rests(cx: &mut TestAppContext) {
    let shell = open_animated(cx);
    let tab = MotionKey::Tab(first_tab(&shell, cx));
    let label = spec(
        tab,
        true,
        Speed::Quick,
        Enter::AfterParent(MotionKey::TabStrip),
    );
    // The strip is at rest (shown) and the label is new: it starts from 0.
    let rig = SpecRig::new(cx);
    rig.frame(
        cx,
        vec![spec(
            MotionKey::TabStrip,
            true,
            Speed::Standard,
            Enter::AtRest,
        )],
    );
    rig.frame(
        cx,
        vec![
            spec(MotionKey::TabStrip, true, Speed::Standard, Enter::AtRest),
            label.clone(),
        ],
    );
    assert_eq!(rig.motion.borrow().presence(tab).frame, 0.0);
    // The strip is not at rest (hidden): the label adopts its target.
    let rig = SpecRig::new(cx);
    rig.frame(
        cx,
        vec![
            spec(MotionKey::TabStrip, false, Speed::Standard, Enter::AtRest),
            label,
        ],
    );
    assert_eq!(rig.motion.borrow().presence(tab).frame, 1.0);
}

#[gpui_kit::test]
fn forget_drops_what_the_predicate_names(cx: &mut TestAppContext) {
    let shell = open_animated(cx);
    let slot = MotionKey::Slot(left_slot(&shell, cx));
    let tab = MotionKey::Tab(first_tab(&shell, cx));
    let rig = SpecRig::new(cx);
    rig.frame(
        cx,
        vec![
            spec(slot, true, Speed::Standard, Enter::AtRest),
            spec(tab, true, Speed::Quick, Enter::AtRest),
        ],
    );
    rig.motion
        .borrow_mut()
        .forget(|key| matches!(key, MotionKey::Slot(_)));
    assert_eq!(rig.motion.borrow().keys(), vec![tab]);
}

// ---- Weights: a cell that changes size (slice three).

/// A view that samples a list of value specs in its render.
struct ValueProbe {
    motion: Rc<RefCell<Motion>>,
    values: Rc<RefCell<Vec<ValueSpec>>>,
}

impl Render for ValueProbe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.motion
            .borrow_mut()
            .sample_weights(&self.values.borrow(), window, cx);
        div()
    }
}

struct ValueRig {
    handle: AnyWindowHandle,
    motion: Rc<RefCell<Motion>>,
    values: Rc<RefCell<Vec<ValueSpec>>>,
}

impl ValueRig {
    fn new(cx: &mut TestAppContext) -> ValueRig {
        let motion = Rc::new(RefCell::new(Motion::default()));
        let values = Rc::new(RefCell::new(Vec::new()));
        let probe = ValueProbe {
            motion: motion.clone(),
            values: values.clone(),
        };
        let (handle, _) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| probe))
            })
            .expect("open the probe window");
        ValueRig {
            handle,
            motion,
            values,
        }
    }

    /// Draw one frame sampling `values`.
    fn frame(&self, cx: &mut TestAppContext, values: Vec<ValueSpec>) {
        *self.values.borrow_mut() = values;
        cx.update_window(self.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }

    fn value(&self, key: CellKey) -> Option<f32> {
        self.motion.borrow().value(key)
    }
}

fn weight(key: CellKey, target: f32) -> ValueSpec {
    ValueSpec {
        key,
        target,
        speed: Speed::Standard,
        seed_from: Vec::new(),
    }
}

#[gpui_kit::test]
fn a_weight_adopts_its_first_target(cx: &mut TestAppContext) {
    let key = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(key, 0.6)]);
    assert_eq!(rig.value(key), Some(0.6));
}

#[gpui_kit::test]
fn a_weight_moves_over_the_standard_duration(cx: &mut TestAppContext) {
    let key = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(key, 0.6)]);
    rig.frame(cx, vec![weight(key, 0.3)]);
    wait(cx, 100);
    rig.frame(cx, vec![weight(key, 0.3)]);
    let middle = rig.value(key).unwrap();
    assert!(middle > 0.3 && middle < 0.6, "after 100 ms: {middle}");
    wait(cx, 300);
    rig.frame(cx, vec![weight(key, 0.3)]);
    assert_eq!(rig.value(key), Some(0.3));
}

#[gpui_kit::test]
fn a_snapping_frame_adopts_every_weight(cx: &mut TestAppContext) {
    let key = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(key, 0.6)]);
    rig.motion.borrow_mut().begin_frame(SnapFacts {
        divider_drag: true,
        ..SnapFacts::default()
    });
    rig.frame(cx, vec![weight(key, 0.3)]);
    assert_eq!(rig.value(key), Some(0.3));
}

#[gpui_kit::test]
fn an_unspecified_weight_is_dropped(cx: &mut TestAppContext) {
    let key = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(key, 0.6)]);
    assert!(rig.motion.borrow().cell_keys().contains(&key));
    rig.frame(cx, vec![]);
    assert!(rig.motion.borrow().cell_keys().is_empty());
}

#[gpui_kit::test]
fn a_subtree_and_its_last_leaf_have_separate_weights(cx: &mut TestAppContext) {
    let outer = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let inner = CellKey {
        leaf: Leaf::Editor,
        depth: 2,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(outer, 0.2), weight(inner, 0.7)]);
    assert_eq!(rig.value(outer), Some(0.2));
    assert_eq!(rig.value(inner), Some(0.7));
}

#[gpui_kit::test]
fn weights_survive_the_sampling_of_things_that_open_and_close(cx: &mut TestAppContext) {
    // `sample_all` prunes what it does not own; the weights are not its own.
    let key = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(key, 0.6)]);
    cx.update_window(rig.handle, |_, window, cx| {
        rig.motion.borrow_mut().sample_all(&[], window, cx)
    })
    .unwrap();
    assert!(rig.motion.borrow().cell_keys().contains(&key));
}

#[gpui_kit::test]
fn a_lingering_key_gets_its_leaving_order(cx: &mut TestAppContext) {
    use kimun_notes::logic::editor_region::EditorRegion;
    let mut region = EditorRegion::new();
    let a = MotionKey::Tab(region.tabs()[0]);
    let b = MotionKey::Tab(region.new_tab().0);
    let c = MotionKey::Tab(region.new_tab().0);
    let rig = SpecRig::new(cx);
    let present = |key| spec(key, true, Speed::Quick, Enter::AtRest);
    rig.frame(cx, vec![present(a), present(b), present(c)]);
    assert_eq!(rig.motion.borrow().left_order(a), None, "asked for");
    // A leaves, then B.
    rig.frame(cx, vec![present(b), present(c)]);
    rig.frame(cx, vec![present(c)]);
    let (left_a, left_b) = {
        let motion = rig.motion.borrow();
        (motion.left_order(a), motion.left_order(b))
    };
    assert!(left_a.is_some() && left_b.is_some());
    assert!(left_a < left_b, "A left before B: {left_a:?} {left_b:?}");
    // B is asked for again: it no longer leaves.
    rig.frame(cx, vec![present(b), present(c)]);
    assert_eq!(rig.motion.borrow().left_order(b), None);
}

#[gpui_kit::test]
fn a_new_weight_key_starts_from_its_seed(cx: &mut TestAppContext) {
    let old = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let new = CellKey {
        leaf: Leaf::Editor,
        depth: 2,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(old, 0.2)]);
    // The cell is wrapped: its new key starts where the old one was.
    rig.frame(
        cx,
        vec![ValueSpec {
            seed_from: vec![old],
            ..weight(new, 0.3)
        }],
    );
    assert_eq!(rig.value(new), Some(0.2), "starts from the seed");
    wait(cx, 300);
    rig.frame(cx, vec![weight(new, 0.3)]);
    assert_eq!(rig.value(new), Some(0.3), "and moves to its target");
}

#[gpui_kit::test]
fn a_pending_snap_is_consumed_by_a_frame_that_snaps_anyway(cx: &mut TestAppContext) {
    let rig = Rig::keyed(cx, MotionKey::Rail, false, Enter::AtRest, Speed::Standard);
    assert_eq!(rig.frame(cx, false), 0.0);
    // The frame snaps on its facts and a snap is also pending: one frame
    // uses both up.
    rig.motion.borrow_mut().snap_next_frame();
    rig.motion.borrow_mut().begin_frame(SnapFacts {
        viewport_changed: true,
        ..SnapFacts::default()
    });
    assert_eq!(rig.frame(cx, true), 1.0, "adopted at once");
    // The next frame is an ordinary one: a change moves.
    rig.motion.borrow_mut().begin_frame(SnapFacts::default());
    assert_eq!(rig.frame(cx, false), 1.0, "starts a move, not a snap");
}

#[gpui_kit::test]
fn a_weight_and_a_presence_live_in_two_stores(cx: &mut TestAppContext) {
    let shell = open_animated(cx);
    let slot = MotionKey::Slot(left_slot(&shell, cx));
    let cell = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(cell, 0.6)]);
    cx.update_window(rig.handle, |_, window, cx| {
        rig.motion.borrow_mut().sample_all(
            &[spec(slot, true, Speed::Standard, Enter::AtRest)],
            window,
            cx,
        )
    })
    .unwrap();
    assert_eq!(rig.motion.borrow().keys(), vec![slot], "presence only");
    assert_eq!(rig.motion.borrow().cell_keys(), vec![cell], "weights only");
}

#[gpui_kit::test]
fn forget_weights_drops_every_weight_and_no_presence(cx: &mut TestAppContext) {
    let shell = open_animated(cx);
    let slot = MotionKey::Slot(left_slot(&shell, cx));
    let cell = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(cell, 0.6)]);
    cx.update_window(rig.handle, |_, window, cx| {
        rig.motion.borrow_mut().sample_all(
            &[spec(slot, true, Speed::Standard, Enter::AtRest)],
            window,
            cx,
        )
    })
    .unwrap();
    rig.motion.borrow_mut().forget_weights();
    assert!(rig.motion.borrow().cell_keys().is_empty());
    assert_eq!(rig.motion.borrow().keys(), vec![slot]);
}

// ---- Ghosts: the weight a removed cell leaves behind (slot removal).

fn leaf_siblings() -> Siblings {
    Siblings {
        prev: None,
        next: None,
        leaf: true,
        px: 100.0,
        axis: kimun_notes::logic::layout_tree::Axis::Horizontal,
    }
}

#[gpui_kit::test]
fn a_ghost_keeps_the_siblings_that_were_remembered(cx: &mut TestAppContext) {
    let key = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(key, 0.3)]);
    rig.motion
        .borrow_mut()
        .remember_siblings(key, leaf_siblings());
    rig.frame(cx, vec![]);
    let ghosts = rig.motion.borrow().ghosts(1);
    assert_eq!(ghosts.len(), 1);
    assert_eq!(ghosts[0].siblings, leaf_siblings());
}

#[gpui_kit::test]
fn a_removed_leaf_weight_becomes_a_ghost_that_decays(cx: &mut TestAppContext) {
    let key = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(key, 0.3)]);
    rig.motion
        .borrow_mut()
        .remember_siblings(key, leaf_siblings());
    // The cell is removed from the tree: its weight is no longer asked for.
    rig.frame(cx, vec![]);
    assert_eq!(rig.value(key), Some(0.3), "the ghost starts where it was");
    assert_eq!(rig.motion.borrow().ghosts(1).len(), 1);
    wait(cx, 40);
    rig.frame(cx, vec![]);
    let middle = rig.value(key).unwrap();
    assert!(middle > 0.0 && middle < 0.3, "it decays: {middle}");
    wait(cx, 300);
    rig.frame(cx, vec![]);
    assert!(
        rig.motion.borrow().cell_keys().is_empty(),
        "and is gone at 0"
    );
}

#[gpui_kit::test]
fn a_removed_subtree_cell_is_not_a_ghost(cx: &mut TestAppContext) {
    // A cell that collapsed into another has no parent split to be drawn in.
    let key = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(key, 0.3)]);
    rig.motion.borrow_mut().remember_siblings(
        key,
        Siblings {
            leaf: false,
            ..leaf_siblings()
        },
    );
    rig.frame(cx, vec![]);
    assert!(rig.motion.borrow().cell_keys().is_empty());
}

#[gpui_kit::test]
fn a_weight_used_as_a_seed_is_not_a_ghost(cx: &mut TestAppContext) {
    // A wrapped cell takes its old weight over: counting it twice would jump.
    let old = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let new = CellKey {
        leaf: Leaf::Editor,
        depth: 2,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(old, 0.2)]);
    rig.motion
        .borrow_mut()
        .remember_siblings(old, leaf_siblings());
    rig.frame(
        cx,
        vec![ValueSpec {
            seed_from: vec![old],
            ..weight(new, 0.3)
        }],
    );
    assert_eq!(rig.value(new), Some(0.2), "the new key took the seed");
    assert!(rig.motion.borrow().ghosts(1).is_empty(), "the old key left");
}

#[gpui_kit::test]
fn a_snapping_frame_drops_ghosts_at_once(cx: &mut TestAppContext) {
    let key = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(key, 0.3)]);
    rig.motion
        .borrow_mut()
        .remember_siblings(key, leaf_siblings());
    rig.motion.borrow_mut().begin_frame(SnapFacts {
        viewport_changed: true,
        ..SnapFacts::default()
    });
    rig.frame(cx, vec![]);
    assert!(rig.motion.borrow().cell_keys().is_empty());
}

#[gpui_kit::test]
fn ghosts_are_listed_by_depth(cx: &mut TestAppContext) {
    let top = CellKey {
        leaf: Leaf::Editor,
        depth: 1,
        is_leaf: true,
    };
    let nested = CellKey {
        leaf: Leaf::Editor,
        depth: 2,
        is_leaf: true,
    };
    let rig = ValueRig::new(cx);
    rig.frame(cx, vec![weight(top, 0.3), weight(nested, 0.6)]);
    rig.motion
        .borrow_mut()
        .remember_siblings(top, leaf_siblings());
    rig.motion
        .borrow_mut()
        .remember_siblings(nested, leaf_siblings());
    rig.frame(cx, vec![]);
    let at_one = rig.motion.borrow().ghosts(1);
    let at_two = rig.motion.borrow().ghosts(2);
    assert_eq!(at_one.len(), 1);
    assert_eq!(at_one[0].key, top);
    assert!((at_one[0].weight - 0.3).abs() < 1e-6);
    assert!(
        (at_one[0].from - 0.3).abs() < 1e-6,
        "it began at its weight"
    );
    assert_eq!(at_two.len(), 1);
    assert_eq!(at_two[0].key, nested);
}

#[gpui_kit::test]
fn a_cell_the_store_holds_builds_no_seed_list(cx: &mut TestAppContext) {
    // FILES over FIND beside the editor: the stack is a subtree cell, which
    // can start from the weights of the leaves inside it. Once the store
    // holds a cell, nothing can start from anything, so no list is built.
    let shell = open_stacked(cx);
    let (cold, held) = cx.read(|cx| {
        let w = shell.workspace.read(cx);
        (w.weight_specs(|_| false), w.weight_specs(|_| true))
    });
    assert!(
        cold.iter().any(|spec| !spec.seed_from.is_empty()),
        "a new subtree cell lists the keys it can start from"
    );
    assert!(
        held.iter().all(|spec| spec.seed_from.is_empty()),
        "a held cell lists none"
    );
}

#[gpui_kit::test]
fn an_unstaged_key_moves_with_no_delay_in_both_directions(cx: &mut TestAppContext) {
    let shell = open_animated(cx);
    let focus = MotionKey::Focus(FocusTarget::Surface(Focus::Rail));
    let slot = MotionKey::Slot(left_slot(&shell, cx));
    let rig = SpecRig::new(cx);
    let both = |present| {
        vec![
            spec(focus, present, Speed::Quick, Enter::AtRest),
            spec(slot, present, Speed::Quick, Enter::AtRest),
        ]
    };
    rig.frame(cx, both(true));
    rig.frame(cx, both(false));
    wait(cx, 30);
    rig.frame(cx, both(false));
    let going = rig.motion.borrow().presence(focus).frame;
    assert!(
        going > 0.0 && going < 1.0,
        "an unstaged key leaves at once: {going}"
    );
    assert_eq!(
        rig.motion.borrow().presence(slot).frame,
        1.0,
        "a staged slot waits for its content to fade first"
    );
    // And back: it comes in at once too.
    rig.frame(cx, both(true));
    wait(cx, 30);
    rig.frame(cx, both(true));
    let coming = rig.motion.borrow().presence(focus).frame;
    assert!(coming > going, "coming back: {going} to {coming}");
}

#[gpui_kit::test]
fn try_presence_is_none_for_a_key_never_sampled(cx: &mut TestAppContext) {
    let key = MotionKey::Focus(FocusTarget::Surface(Focus::Rail));
    let rig = SpecRig::new(cx);
    assert_eq!(rig.motion.borrow().try_presence(key), None);
    rig.frame(cx, vec![spec(key, true, Speed::Quick, Enter::AtRest)]);
    assert!(rig.motion.borrow().try_presence(key).is_some());
}

// ---- The height a widget follows: one measured value, at Quick speed.

use super::motion::HeightFollow;

/// A view that samples one height in its render, toward the target the test
/// sets.
struct FollowProbe {
    follow: Rc<RefCell<HeightFollow>>,
    target: Rc<Cell<f32>>,
    out: Rc<Cell<f32>>,
}

impl Render for FollowProbe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let value = self
            .follow
            .borrow_mut()
            .sample(self.target.get(), window, cx);
        self.out.set(value);
        div()
    }
}

struct FollowRig {
    handle: AnyWindowHandle,
    follow: Rc<RefCell<HeightFollow>>,
    target: Rc<Cell<f32>>,
    out: Rc<Cell<f32>>,
}

impl FollowRig {
    /// A rig whose window draws its first frame toward `first`.
    fn new(cx: &mut TestAppContext, first: f32) -> FollowRig {
        let follow = Rc::new(RefCell::new(HeightFollow::new()));
        let target = Rc::new(Cell::new(first));
        let out = Rc::new(Cell::new(f32::NAN));
        let probe = FollowProbe {
            follow: follow.clone(),
            target: target.clone(),
            out: out.clone(),
        };
        let (handle, _) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| probe))
            })
            .expect("open the probe window");
        FollowRig {
            handle,
            follow,
            target,
            out,
        }
    }

    /// Draw one frame toward `target`: the height it sampled.
    fn frame(&self, cx: &mut TestAppContext, target: f32) -> f32 {
        self.target.set(target);
        cx.update_window(self.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        self.out.get()
    }

    fn moving(&self) -> bool {
        self.follow.borrow().moving()
    }
}

#[gpui_kit::test]
fn follow_adopts_the_first_target(cx: &mut TestAppContext) {
    let rig = FollowRig::new(cx, 80.0);
    assert_eq!(rig.out.get(), 80.0, "the first frame draws the target");
    assert_eq!(rig.frame(cx, 80.0), 80.0);
    assert!(!rig.moving(), "the first target is adopted with no motion");
}

#[gpui_kit::test]
fn follow_eases_to_a_new_target_over_the_quick_duration(cx: &mut TestAppContext) {
    let rig = FollowRig::new(cx, 100.0);
    rig.frame(cx, 100.0);
    assert_eq!(rig.frame(cx, 200.0), 100.0, "a new target starts from here");
    assert!(rig.moving());
    wait(cx, 60);
    let middle = rig.frame(cx, 200.0);
    // Ease-out: past the straight line at half the time.
    assert!(middle > 150.0 && middle < 200.0, "after 60 ms: {middle}");
    assert!(rig.moving());
    wait(cx, 60);
    assert_eq!(rig.frame(cx, 200.0), 200.0, "done after 120 ms");
    assert!(!rig.moving());
}

#[gpui_kit::test]
fn follow_retargets_from_the_sampled_value(cx: &mut TestAppContext) {
    let rig = FollowRig::new(cx, 0.0);
    rig.frame(cx, 0.0);
    rig.frame(cx, 100.0);
    wait(cx, 60);
    let reached = rig.frame(cx, 100.0);
    assert!(reached > 0.0 && reached < 100.0, "after 60 ms: {reached}");
    // A new target goes on from the value on screen: no jump, no queue.
    let turned = rig.frame(cx, 300.0);
    assert!(
        (turned - reached).abs() < 1e-3,
        "retarget from {reached}: {turned}"
    );
    wait(cx, 60);
    let on = rig.frame(cx, 300.0);
    assert!(on > reached && on < 300.0, "on its way to 300: {on}");
    wait(cx, 60);
    assert_eq!(
        rig.frame(cx, 300.0),
        300.0,
        "one motion after the last target"
    );
    assert!(!rig.moving());
}

#[gpui_kit::test]
fn follow_snaps_under_reduced_motion(cx: &mut TestAppContext) {
    let rig = FollowRig::new(cx, 100.0);
    rig.frame(cx, 100.0);
    cx.update(|cx| cx.set_reduce_motion(true));
    assert_eq!(rig.frame(cx, 200.0), 200.0);
    assert!(!rig.moving());
}

#[gpui_kit::test]
fn snap_ends_a_motion_at_once(cx: &mut TestAppContext) {
    let rig = FollowRig::new(cx, 100.0);
    rig.frame(cx, 100.0);
    rig.frame(cx, 200.0);
    wait(cx, 30);
    rig.frame(cx, 200.0);
    assert!(rig.moving());
    rig.follow.borrow_mut().snap(50.0);
    assert!(!rig.moving(), "a snap ends the motion");
    assert_eq!(rig.frame(cx, 50.0), 50.0, "it rests where it snapped");
    assert!(!rig.moving());
    // A later target moves from the snapped height.
    assert_eq!(rig.frame(cx, 150.0), 50.0);
    assert!(rig.moving());
}
