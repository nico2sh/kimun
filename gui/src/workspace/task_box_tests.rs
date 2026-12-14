//! UI integration tests for the task box in an editor that edits (ADR 0087):
//! a real `Workspace` on a real temp vault, driven through the window. A
//! plain click places the caret, and a primary click flips the box as an
//! edit that one undo reverts.
#![cfg(test)]

use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, Modifiers, MouseButton, Pixels, Point, TestAppContext};
use kimun_core::nfs::VaultPath;

use super::start_tests::{Started, drive, open_started_with, primary, runtime, vault_start};
use crate::startup::FirstNote;
use crate::test_vault::test_vault;

const TASK: &str = "- [ ] task\n";

/// The window position of the middle of the first cell of `needle`, after a
/// fresh frame.
fn cell_of(s: &Started, needle: &str, cx: &mut TestAppContext) -> Point<Pixels> {
    let editor = cx.read(|cx| s.workspace.read(cx).active_state().editor.clone());
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        editor.read(cx).painted.as_ref()?.cell_of(needle)
    })
    .unwrap()
    .expect("painted")
}

/// A press and release at `at`, with `mods` held.
fn click_with(s: &Started, at: Point<Pixels>, mods: Modifiers, cx: &mut TestAppContext) {
    cx.update_window(s.handle, |_, window, cx| {
        window.change_modifiers(mods, cx);
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
        window.change_modifiers(Modifiers::none(), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn is_dirty(s: &Started, cx: &TestAppContext) -> bool {
    cx.read(|cx| {
        s.workspace
            .read(cx)
            .active_state()
            .editor
            .read(cx)
            .editor
            .is_dirty()
    })
}

#[gpui_kit::test]
fn a_primary_click_flips_the_box_and_a_plain_click_places_the_caret(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = rt.block_on(test_vault(&[("task.md", TASK)], &[]));
    let s = open_started_with(
        cx,
        vault_start(&v, FirstNote::Note(VaultPath::new("task.md"))),
        v.settings.clone(),
        false,
    );
    drive(&rt, cx, |cx| s.text(cx) == TASK && !s.indexing(cx));

    let mark = cell_of(&s, "[ ]", cx);
    click_with(&s, mark, Modifiers::none(), cx);
    assert_eq!(s.text(cx), TASK, "a plain click edits nothing");
    assert!(!is_dirty(&s, cx));

    click_with(&s, mark, primary(), cx);
    assert_eq!(s.text(cx), "- [x] task\n", "a primary click flips the box");
    assert!(is_dirty(&s, cx), "the flip is an edit the save sees");

    cx.update_window(s.handle, |_, window, cx| window.press("ctrl-z", cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(s.text(cx), TASK, "one undo reverts the flip");
}
