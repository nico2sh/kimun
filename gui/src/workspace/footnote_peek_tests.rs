//! UI integration tests for the **footnote peek** in an editor group
//! ([`super::footnote_peek`]): a real `Workspace` on a real temp vault,
//! driven through the window. What opens the peek, its size and place,
//! the keys it uses and the ones it hands on, its jumps, and what closes it.
#![cfg(test)]

use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, Entity, Focusable as _, InputEvent as _, Modifiers, MouseButton,
    Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, point, px,
};
use kimun_core::nfs::VaultPath;
use kimun_notes::logic::editor::footnote::{PEEK_MAX_COLS, PEEK_MAX_ROWS, PeekContent};
use kimun_notes::logic::layout_tree::{Axis, GroupId};
use tokio::runtime::Runtime;

use super::footnote_peek::{
    FOOTNOTE_PEEK_BODY_ID, FOOTNOTE_PEEK_HEADING_ID, FOOTNOTE_PEEK_ID, FOOTNOTE_PEEK_MISSING_ID,
    GO_TO_DEFINITION_ID,
};
use super::start_tests::{Started, drive, open_started_with, runtime, vault_start};
use crate::editor_view::{EditorView, PANE_PAD_Y_REMS};
use crate::startup::FirstNote;
use crate::test_vault::{TestVault, test_vault};

/// A note with one marker; its definition holds a link.
const A: &str = "see [^woz] and more\n\n[^woz]: Steve [[beta]] here\n";
const BETA: &str = "beta";

fn path(p: &str) -> VaultPath {
    VaultPath::new(p)
}

/// A vault holding `notes`, started on `first`, driven until the note shows
/// and the index is built.
fn start(
    cx: &mut TestAppContext,
    rt: &Runtime,
    notes: &[(&str, &str)],
    first: &str,
) -> (TestVault, Started) {
    let v = rt.block_on(test_vault(notes, &[]));
    let s = open_started_with(
        cx,
        vault_start(&v, FirstNote::Note(path(first))),
        v.settings.clone(),
        false,
    );
    let want = notes.iter().find(|(p, _)| *p == first).unwrap().1;
    drive(rt, cx, |cx| s.text(cx) == want && !s.indexing(cx));
    (v, s)
}

fn active(s: &Started, cx: &TestAppContext) -> GroupId {
    cx.read(|cx| s.workspace.read(cx).layout.active_group())
}

fn active_editor(s: &Started, cx: &TestAppContext) -> Entity<EditorView> {
    cx.read(|cx| s.workspace.read(cx).active_state().editor.clone())
}

/// The window position of the middle of the first cell of `needle` in
/// `editor`'s frame, after a fresh one.
fn cell_in(
    s: &Started,
    editor: &Entity<EditorView>,
    needle: &str,
    cx: &mut TestAppContext,
) -> Option<Point<Pixels>> {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        editor.read(cx).painted.as_ref()?.cell_of(needle)
    })
    .unwrap()
}

fn cell_of(s: &Started, needle: &str, cx: &mut TestAppContext) -> Point<Pixels> {
    let editor = active_editor(s, cx);
    cell_in(s, &editor, needle, cx).expect("painted")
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

fn click(s: &Started, at: Point<Pixels>, cx: &mut TestAppContext) {
    click_with(s, at, Modifiers::none(), cx);
}

/// A click with the primary modifier held: the mouse follow.
fn modifier_click(s: &Started, at: Point<Pixels>, cx: &mut TestAppContext) {
    click_with(s, at, super::start_tests::primary(), cx);
}

/// Primary-modifier click the first cell of `needle` in the active editor.
fn modifier_click_on(s: &Started, needle: &str, cx: &mut TestAppContext) {
    let at = cell_of(s, needle, cx);
    modifier_click(s, at, cx);
}

fn press(s: &Started, key: &str, cx: &mut TestAppContext) {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.press(key, cx)
    })
    .unwrap();
    cx.run_until_parked();
}

fn drawn(s: &Started, id: &'static str, cx: &mut TestAppContext) -> bool {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some_and(|e| e.visible())
    })
    .unwrap()
}

fn bounds_of(s: &Started, id: &'static str, cx: &mut TestAppContext) -> Bounds<Pixels> {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.find(id).bounds()
    })
    .unwrap()
}

/// Whether a peek is open: held by the workspace and drawn.
fn peek_open(s: &Started, cx: &mut TestAppContext) -> bool {
    drawn(s, FOOTNOTE_PEEK_ID, cx);
    let open = cx.read(|cx| s.workspace.read(cx).footnote_peek.is_some());
    assert_eq!(open, drawn(s, FOOTNOTE_PEEK_ID, cx), "drawn while open");
    open
}

fn peek_content(s: &Started, cx: &TestAppContext) -> Option<PeekContent> {
    cx.read(|cx| {
        s.workspace
            .read(cx)
            .footnote_peek
            .as_ref()
            .map(|open| open.view.read(cx).content().clone())
    })
}

fn peek_group(s: &Started, cx: &TestAppContext) -> Option<GroupId> {
    cx.read(|cx| s.workspace.read(cx).footnote_peek.as_ref().map(|o| o.group))
}

fn caret(s: &Started, cx: &TestAppContext) -> (usize, usize) {
    let editor = active_editor(s, cx);
    cx.read(|cx| editor.read(cx).editor.buffer().cursor())
}

fn editor_focused(s: &Started, cx: &mut TestAppContext) -> bool {
    let editor = active_editor(s, cx);
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        editor.read(cx).focus_handle(cx).is_focused(window)
    })
    .unwrap()
}

fn woz() -> PeekContent {
    PeekContent::Definition {
        label: "woz".into(),
        number: Some(1),
        text: "Steve [[beta]] here".into(),
        line: 2,
        col: 8,
    }
}

/// A note whose definition is `lines` lines long.
fn long_note(lines: usize) -> String {
    let mut text = String::from("see [^long] here\n\n[^long]: first\n");
    for n in 0..lines {
        text.push_str(&format!("    line {n}\n"));
    }
    text
}

/// The editor cell size of the active editor's last frame.
fn cells(s: &Started, cx: &mut TestAppContext) -> crate::grid::CellMetrics {
    let editor = active_editor(s, cx);
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        editor.read(cx).painted.clone().expect("a frame").cells
    })
    .unwrap()
}

#[gpui_kit::test]
fn the_cell_of_a_marker_after_wide_characters_counts_cells(cx: &mut TestAppContext) {
    // Each of the six wide characters takes two cells: a column counted in
    // characters would land on the text, not on the marker.
    let rt = runtime();
    let _guard = rt.enter();
    let note = "漢字漢字漢字 [^w] x\n\n[^w]: Woz\n";
    let (_v, s) = start(cx, &rt, &[("a.md", note)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
}

#[gpui_kit::test]
fn a_modifier_click_on_a_marker_opens_the_peek_with_the_definition(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    let marker = cell_of(&s, "¹", cx);
    modifier_click(&s, marker, cx);
    assert!(peek_open(&s, cx));
    assert_eq!(peek_content(&s, cx), Some(woz()));
    assert!(drawn(&s, FOOTNOTE_PEEK_BODY_ID, cx));
    assert!(drawn(&s, GO_TO_DEFINITION_ID, cx));
    assert!(!drawn(&s, FOOTNOTE_PEEK_MISSING_ID, cx));
    // Below the marker, and the keyboard stays in the editor.
    let peek = bounds_of(&s, FOOTNOTE_PEEK_ID, cx);
    assert!(peek.top() > marker.y, "below the marker: {peek:?}");
    assert!(editor_focused(&s, cx));
    assert_eq!(s.text(cx), A, "nothing typed or changed");
}

#[gpui_kit::test]
fn a_ctrl_click_and_the_follow_chord_open_the_peek(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    let marker = cell_of(&s, "¹", cx);
    click_with(&s, marker, Modifiers::control(), cx);
    assert!(peek_open(&s, cx), "a ctrl-click opens it");
    assert_eq!(peek_content(&s, cx), Some(woz()));
    press(&s, "escape", cx);
    assert!(!peek_open(&s, cx));
    // The caret is still on the marker: the chord opens it there.
    press(&s, "ctrl-enter", cx);
    assert!(peek_open(&s, cx), "the chord opens it");
    assert_eq!(peek_content(&s, cx), Some(woz()));
}

#[gpui_kit::test]
fn a_single_click_on_a_marker_only_moves_the_caret(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    let marker = cell_of(&s, "¹", cx);
    click(&s, marker, cx);
    assert!(!peek_open(&s, cx));
    // The number draws on the `[`, so the caret lands at the marker start.
    assert_eq!(caret(&s, cx), (0, 4));
}

#[gpui_kit::test]
fn the_desktop_peek_shows_the_heading(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let heading = cx.read(|cx| {
        s.workspace
            .read(cx)
            .footnote_peek
            .as_ref()
            .map(|open| open.view.read(cx).content().heading())
    });
    assert_eq!(heading.as_deref(), Some("¹ woz"));
    let top = bounds_of(&s, FOOTNOTE_PEEK_HEADING_ID, cx);
    let body = bounds_of(&s, FOOTNOTE_PEEK_BODY_ID, cx);
    assert!(
        top.bottom() <= body.top() + px(0.5),
        "{top:?} above {body:?}"
    );
}

#[gpui_kit::test]
fn a_broken_marker_peek_shows_the_heading_above_the_message(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", "see [^nope] here")], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let top = bounds_of(&s, FOOTNOTE_PEEK_HEADING_ID, cx);
    let message = bounds_of(&s, FOOTNOTE_PEEK_MISSING_ID, cx);
    assert!(
        top.bottom() <= message.top() + px(0.5),
        "{top:?} above {message:?}"
    );
}

#[gpui_kit::test]
fn the_peek_is_sixty_cells_wide_at_most_and_ten_lines_high_at_most(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    // A first line wider than 60 cells: the peek fits its content (D3),
    // so only a wide definition reaches the most.
    let wide = format!("[^long]: first {}", "wide ".repeat(20));
    let note = long_note(40).replace("[^long]: first", &wide);
    let (_v, s) = start(cx, &rt, &[("a.md", &note)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let c = cells(&s, cx);
    let peek = bounds_of(&s, FOOTNOTE_PEEK_ID, cx);
    let width = c.width() * f32::from(PEEK_MAX_COLS);
    assert!(
        (f32::from(peek.size.width) - width).abs() < 1.0,
        "{peek:?} against {width}"
    );
    // The definition takes the lines the heading and the "Go to
    // definition" row leave.
    let pad = cx
        .update_window(s.handle, |_, window, _| {
            f32::from(gpui_kit::rems(PANE_PAD_Y_REMS * 2.).to_pixels(window.rem_size()))
        })
        .unwrap();
    let body = bounds_of(&s, FOOTNOTE_PEEK_BODY_ID, cx);
    let most = c.height() * f32::from(PEEK_MAX_ROWS - 2) + pad;
    assert!(
        f32::from(body.size.height) <= most + 0.5,
        "{body:?} against {most}"
    );
    assert!(
        f32::from(body.size.height) > most - c.height(),
        "a long definition fills the peek: {body:?}"
    );
    let row = bounds_of(&s, GO_TO_DEFINITION_ID, cx);
    let heading = bounds_of(&s, FOOTNOTE_PEEK_HEADING_ID, cx);
    assert!(peek.size.height <= heading.size.height + body.size.height + row.size.height + px(4.));
}

#[gpui_kit::test]
fn a_short_definition_gets_a_narrow_peek(cx: &mut TestAppContext) {
    // D3: the peek fits its content. "Go to definition" is the widest text
    // here, so it sets the width, and its row stays on one line.
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", "see [^w] here\n\n[^w]: Woz\n")], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let c = cells(&s, cx);
    let peek = bounds_of(&s, FOOTNOTE_PEEK_ID, cx);
    let widest = c.width() * f32::from(PEEK_MAX_COLS);
    let floor = c.width() * ("Go to definition".chars().count() + 2) as f32;
    assert!(
        f32::from(peek.size.width) < widest - 1.0,
        "{peek:?} narrower than {widest}"
    );
    assert!(
        f32::from(peek.size.width) >= floor - 1.0,
        "{peek:?} at least {floor}"
    );
    let row = bounds_of(&s, GO_TO_DEFINITION_ID, cx);
    let heading = bounds_of(&s, FOOTNOTE_PEEK_HEADING_ID, cx);
    assert!(
        row.size.height < heading.size.height + px(2.),
        "the action row is one line: {row:?} against {heading:?}"
    );
}

#[gpui_kit::test]
fn the_peek_opens_above_the_marker_near_the_bottom_edge(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let mut note = String::from("[^woz]: Wozniak\n\n");
    for n in 0..200 {
        note.push_str(&format!("filler {n}\n"));
    }
    // The marker is one row above the last line: the box does not fit
    // below it, and a box that only shifted up to stay in the window
    // would cover it (D4).
    note.push_str("see [^woz]\nz");
    let (_v, s) = start(cx, &rt, &[("a.md", &note)], "a.md");
    press(&s, "ctrl-end", cx);
    press(&s, "up", cx);
    press(&s, "end", cx);
    press(&s, "left", cx);
    assert_eq!(
        caret(&s, cx),
        (202, 9),
        "on the marker, one row above the last line"
    );
    press(&s, "ctrl-enter", cx);
    assert!(peek_open(&s, cx));
    let anchor = cx.read(|cx| s.workspace.read(cx).footnote_peek.as_ref().unwrap().anchor);
    let peek = bounds_of(&s, FOOTNOTE_PEEK_ID, cx);
    assert!(
        peek.bottom() <= anchor.top() + px(0.5),
        "{peek:?} above {anchor:?}"
    );
}

#[gpui_kit::test]
fn esc_closes_the_peek_and_page_down_scrolls_it(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let note = long_note(40);
    let (_v, s) = start(cx, &rt, &[("a.md", &note)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let at = caret(&s, cx);
    let scrolled = |s: &Started, cx: &TestAppContext| {
        cx.read(|cx| {
            s.workspace
                .read(cx)
                .footnote_peek
                .as_ref()
                .map(|o| f32::from(o.view.read(cx).scrolled()))
        })
    };
    assert_eq!(scrolled(&s, cx), Some(0.0));
    press(&s, "pagedown", cx);
    assert!(peek_open(&s, cx), "Page Down keeps it open");
    assert!(scrolled(&s, cx).unwrap() > 0.0, "and scrolls it");
    assert_eq!(caret(&s, cx), at, "the editor did not page");
    press(&s, "pageup", cx);
    assert_eq!(scrolled(&s, cx), Some(0.0));
    press(&s, "escape", cx);
    assert!(!peek_open(&s, cx));
    assert_eq!(caret(&s, cx), at);
    assert_eq!(s.text(cx), note, "nothing typed or changed");
}

#[gpui_kit::test]
fn a_typed_key_closes_the_peek_and_reaches_the_editor(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    press(&s, "right", cx);
    assert!(!peek_open(&s, cx), "a key closes it");
    // The double-click left the caret on the `[`, at the marker start.
    assert_eq!(caret(&s, cx), (0, 5), "and acts in the editor");
    // Off the marker, so it draws its number again.
    press(&s, "home", cx);
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    cx.update_window(s.handle, |_, window, cx| window.press("x", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(!peek_open(&s, cx));
    assert!(s.text(cx).starts_with("see x[^woz]"), "{}", s.text(cx));
}

#[gpui_kit::test]
fn the_follow_chord_in_the_peek_jumps_to_the_definition(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    press(&s, "ctrl-enter", cx);
    assert!(!peek_open(&s, cx));
    assert_eq!(caret(&s, cx), (2, 8), "on the definition text");
    assert!(editor_focused(&s, cx));
}

#[gpui_kit::test]
fn a_click_on_go_to_definition_jumps_and_a_follow_on_the_label_jumps_back(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    cx.update_window(s.handle, |_, window, cx| {
        window.click(GO_TO_DEFINITION_ID, cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!peek_open(&s, cx));
    assert_eq!(caret(&s, cx), (2, 8));
    assert!(editor_focused(&s, cx), "the editor kept the keyboard");
    // On the definition's label, the follow goes back to the marker.
    press(&s, "home", cx);
    press(&s, "ctrl-enter", cx);
    assert!(!peek_open(&s, cx));
    assert_eq!(caret(&s, cx), (0, 4), "back on the marker");
}

#[gpui_kit::test]
fn a_click_on_a_link_in_the_peek_follows_it(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let body = cx.read(|cx| {
        s.workspace
            .read(cx)
            .footnote_peek
            .as_ref()
            .unwrap()
            .view
            .read(cx)
            .body()
            .cloned()
    });
    let body = body.expect("a definition body");
    let link = cell_in(&s, &body, "beta", cx).expect("the link is painted in the peek");
    click(&s, link, cx);
    drive(&rt, cx, |cx| s.text(cx) == BETA);
    assert!(!peek_open(&s, cx));
}

#[gpui_kit::test]
fn a_press_outside_a_wheel_scroll_and_a_group_close_close_the_peek(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    // A press outside.
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let outside = cell_of(&s, "more", cx);
    click(&s, outside, cx);
    assert!(!peek_open(&s, cx), "a press outside closes it");
    // A wheel step in the editor; one in the peek keeps it open.
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let wheel = |at: Point<Pixels>, cx: &mut TestAppContext| {
        cx.update_window(s.handle, |_, window, cx| {
            window.render_frame(cx);
            window.dispatch_event(
                ScrollEvent {
                    position: at,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-20.))),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        })
        .unwrap();
        cx.run_until_parked();
    };
    let inside = bounds_of(&s, FOOTNOTE_PEEK_BODY_ID, cx).center();
    wheel(inside, cx);
    assert!(peek_open(&s, cx), "a wheel step in the peek keeps it");
    wheel(outside, cx);
    assert!(!peek_open(&s, cx), "a wheel step in the editor closes it");
    // The group closing. The caret leaves the marker first, so the marker
    // draws its number again.
    click(&s, outside, cx);
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let group = active(&s, cx);
    cx.update(|cx| {
        s.workspace
            .update(cx, |w, cx| w.close_editor_group(group, cx))
    });
    drive(&rt, cx, |cx| {
        cx.read(|cx| s.workspace.read(cx).footnote_peek.is_none())
    });
    assert!(!peek_open(&s, cx), "its group closing closes it");
}

#[gpui_kit::test]
fn only_one_peek_is_open_in_the_window(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let b = "and [^b] too\n\n[^b]: bee\n";
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("b.md", b)], "a.md");
    let first = active(&s, cx);
    modifier_click_on(&s, "¹", cx);
    assert_eq!(peek_group(&s, cx), Some(first));
    cx.update(|cx| {
        s.workspace.update(cx, |w, cx| {
            w.open_note_in_split(path("b.md"), Axis::Horizontal, cx)
        })
    });
    drive(&rt, cx, |cx| s.text(cx) == b);
    let second = active(&s, cx);
    assert_ne!(first, second);
    // The marker shows as its label while the caret is off its row.
    modifier_click_on(&s, "¹ too", cx);
    assert_eq!(peek_group(&s, cx), Some(second));
    let drawn = cx
        .update_window(s.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find_all(FOOTNOTE_PEEK_ID).len()
        })
        .unwrap();
    assert_eq!(drawn, 1, "one peek in the window");
}

#[gpui_kit::test]
fn a_broken_marker_peek_says_no_definition(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let note = "see [^nope] here";
    let (_v, s) = start(cx, &rt, &[("a.md", note)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    assert_eq!(
        peek_content(&s, cx),
        Some(PeekContent::Missing {
            label: "nope".into(),
            number: Some(1),
        })
    );
    assert!(drawn(&s, FOOTNOTE_PEEK_MISSING_ID, cx));
    assert!(!drawn(&s, GO_TO_DEFINITION_ID, cx), "nothing to go to");
    let at = caret(&s, cx);
    press(&s, "ctrl-enter", cx);
    assert!(!peek_open(&s, cx), "the chord only closes it");
    assert_eq!(caret(&s, cx), at);
}

// ── review follow-ups: the press after a jump, and what else closes it ──

#[gpui_kit::test]
fn a_double_click_on_go_to_definition_lands_on_the_definition_start(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let note = "see [^woz] and more\nline two is here and long enough\nline three\n\n[^woz]: [[beta]] Steve here\n";
    let (_v, s) = start(cx, &rt, &[("a.md", note), ("beta.md", BETA)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let row = bounds_of(&s, GO_TO_DEFINITION_ID, cx).center();
    click(&s, row, cx);
    // The platform counts the second press of a double-click as 2.
    press_counted(&s, row, 2, cx);
    assert!(!peek_open(&s, cx));
    assert_eq!(caret(&s, cx), (4, 8), "the second press did not move it");
    assert_eq!(s.text(cx), note);
    // Only that one press is swallowed: the next one places the caret.
    let more = cell_of(&s, "more", cx);
    click(&s, more, cx);
    assert_eq!(caret(&s, cx), (0, 15));
    // A later single click on the spot of the row is a plain press.
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let row = bounds_of(&s, GO_TO_DEFINITION_ID, cx).center();
    click(&s, row, cx);
    assert_eq!(caret(&s, cx), (4, 8));
    press_counted(&s, row, 1, cx);
    assert_ne!(caret(&s, cx), (4, 8), "a single click is not swallowed");
}

/// A left press and release at `at` that the platform counts as press
/// number `count` of a run.
fn press_counted(s: &Started, at: Point<Pixels>, count: usize, cx: &mut TestAppContext) {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        let modifiers = window.modifiers();
        crate::editor_view::press::press_counted(window, at, count, modifiers, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_modal_opening_closes_the_peek(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let workspace = s.workspace.clone();
    cx.update_window(s.handle, |_, window, cx| {
        workspace.update(cx, |w, cx| w.open_palette(window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    assert!(s.shown_modal(cx).is_some());
    assert!(!peek_open(&s, cx));
}

#[gpui_kit::test]
fn the_peek_closes_when_its_group_shows_another_note_or_another_tab_shows(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    cx.update(|cx| {
        s.workspace
            .update(cx, |w, cx| w.open_note(path("beta.md"), cx))
    });
    drive(&rt, cx, |cx| s.text(cx) == BETA);
    assert!(!peek_open(&s, cx), "another note in its group");
    cx.update(|cx| {
        s.workspace
            .update(cx, |w, cx| w.open_note(path("a.md"), cx))
    });
    drive(&rt, cx, |cx| s.text(cx) == A);
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    cx.update(|cx| {
        s.workspace
            .update(cx, |w, cx| w.open_note_in_new_tab(path("beta.md"), cx))
    });
    drive(&rt, cx, |cx| s.text(cx) == BETA);
    assert!(!peek_open(&s, cx), "another tab");
}

#[gpui_kit::test]
fn a_rename_or_move_of_its_note_closes_the_peek(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    cx.update(|cx| {
        s.workspace.update(cx, |w, cx| {
            w.note_moved(&path("beta.md"), &path("b2.md"), cx)
        })
    });
    assert!(peek_open(&s, cx), "another note moved");
    cx.update(|cx| {
        s.workspace
            .update(cx, |w, cx| w.note_moved(&path("a.md"), &path("a2.md"), cx))
    });
    assert!(!peek_open(&s, cx), "its note moved");
}

#[gpui_kit::test]
fn a_delete_of_its_note_closes_the_peek(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    cx.update(|cx| {
        s.workspace
            .update(cx, |w, cx| w.note_deleted(&path("beta.md"), cx))
    });
    assert!(peek_open(&s, cx), "another note deleted");
    cx.update(|cx| {
        s.workspace
            .update(cx, |w, cx| w.note_deleted(&path("a.md"), cx))
    });
    assert!(!peek_open(&s, cx), "its note deleted");
}

#[gpui_kit::test]
fn a_window_resize_closes_the_peek(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    cx.simulate_window_resize(s.handle, gpui_kit::size(px(500.), px(400.)));
    cx.run_until_parked();
    assert!(!peek_open(&s, cx));
}

// ── selection in the peek (spec decisions 34 to 40) ──

/// The open peek's body, the definition's read-only editor.
fn peek_body(s: &Started, cx: &TestAppContext) -> Entity<EditorView> {
    cx.read(|cx| {
        let open = s.workspace.read(cx).footnote_peek.as_ref().expect("open");
        open.view.read(cx).body().expect("a definition").clone()
    })
}

/// The selected text of the open peek's body.
fn peek_selection(s: &Started, cx: &TestAppContext) -> Option<String> {
    let body = peek_body(s, cx);
    cx.read(|cx| body.read(cx).editor.buffer().selection_text())
}

/// The first cell of `needle` in the open peek's body.
fn peek_cell(s: &Started, needle: &str, cx: &mut TestAppContext) -> Point<Pixels> {
    let body = peek_body(s, cx);
    cell_in(s, &body, needle, cx).expect("painted in the peek")
}

/// A left drag from `from` to `to`, released at `to`.
fn drag(s: &Started, from: Point<Pixels>, to: Point<Pixels>, cx: &mut TestAppContext) {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.pointer_down(from, MouseButton::Left, cx);
        window.pointer_move(to, Some(MouseButton::Left), cx);
        window.pointer_up(to, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// A peek open on `A`'s marker, the definition "Steve [[beta]] here".
fn open_woz_peek(cx: &mut TestAppContext) -> (Runtime, TestVault, Started) {
    let rt = runtime();
    let (v, s) = {
        let _guard = rt.enter();
        start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md")
    };
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    (rt, v, s)
}

#[gpui_kit::test]
fn a_drag_in_the_peek_keeps_its_selection(cx: &mut TestAppContext) {
    let (rt, _v, s) = open_woz_peek(cx);
    let _guard = rt.enter();
    let from = peek_cell(&s, "Steve", cx);
    let to = peek_cell(&s, "here", cx);
    drag(&s, from, to, cx);
    assert!(peek_open(&s, cx));
    assert_eq!(peek_selection(&s, cx).as_deref(), Some("Steve [[beta]] "));
}

#[gpui_kit::test]
fn a_drag_that_ends_outside_the_peek_keeps_its_selection(cx: &mut TestAppContext) {
    let (rt, _v, s) = open_woz_peek(cx);
    let _guard = rt.enter();
    let from = peek_cell(&s, "Steve", cx);
    // Below the peek, in the column of "here": below the last row, the drag
    // takes that column of the last row.
    let here = peek_cell(&s, "here", cx);
    let peek = bounds_of(&s, FOOTNOTE_PEEK_ID, cx);
    let below = point(here.x, peek.origin.y + peek.size.height + px(20.));
    drag(&s, from, below, cx);
    assert!(peek_open(&s, cx));
    assert_eq!(peek_selection(&s, cx).as_deref(), Some("Steve [[beta]] "));
}

#[gpui_kit::test]
fn a_double_click_in_the_peek_selects_a_word_and_keeps_it_open(cx: &mut TestAppContext) {
    let (rt, _v, s) = open_woz_peek(cx);
    let _guard = rt.enter();
    let at = caret(&s, cx);
    let word = peek_cell(&s, "Steve", cx);
    press_counted(&s, word, 1, cx);
    press_counted(&s, word, 2, cx);
    assert!(peek_open(&s, cx));
    assert_eq!(peek_selection(&s, cx).as_deref(), Some("Steve"));
    assert_eq!(caret(&s, cx), at, "the editor below did not move");
}

#[gpui_kit::test]
fn a_triple_click_in_the_peek_selects_the_line(cx: &mut TestAppContext) {
    let (rt, _v, s) = open_woz_peek(cx);
    let _guard = rt.enter();
    let word = peek_cell(&s, "Steve", cx);
    for count in 1..=3 {
        press_counted(&s, word, count, cx);
    }
    assert!(peek_open(&s, cx));
    assert_eq!(
        peek_selection(&s, cx).as_deref(),
        Some("Steve [[beta]] here")
    );
}

/// [`start`] with a vim editor.
fn start_vim(cx: &mut TestAppContext, rt: &Runtime, note: &str) -> (TestVault, Started) {
    let notes = [("a.md", note), ("beta.md", BETA)];
    let v = rt.block_on(test_vault(&notes, &[]));
    let s = open_started_with(
        cx,
        vault_start(&v, FirstNote::Note(path("a.md"))),
        v.settings.clone(),
        true,
    );
    drive(rt, cx, |cx| s.text(cx) == note && !s.indexing(cx));
    (v, s)
}

/// The active editor's selection.
fn editor_selection(s: &Started, cx: &TestAppContext) -> Option<((usize, usize), (usize, usize))> {
    let editor = active_editor(s, cx);
    cx.read(|cx| editor.read(cx).editor.selection())
}

fn mode_label(s: &Started, cx: &TestAppContext) -> Option<String> {
    let editor = active_editor(s, cx);
    cx.read(|cx| editor.read(cx).editor.mode_label())
}

/// With the caret on the marker, the follow chord opens the peek and keeps
/// the editor's selection (a click would drop it).
fn open_peek_by_key(s: &Started, cx: &mut TestAppContext) {
    press(s, "ctrl-enter", cx);
    assert!(peek_open(s, cx), "the follow chord opens the peek");
}

/// A double-click on "Steve" in the peek body.
fn double_click_in_peek(s: &Started, cx: &mut TestAppContext) {
    let word = peek_cell(s, "Steve", cx);
    press_counted(s, word, 1, cx);
    press_counted(s, word, 2, cx);
}

#[gpui_kit::test]
fn a_selection_in_the_peek_clears_the_editor_selection(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    let marker = cell_of(&s, "¹", cx);
    click(&s, marker, cx);
    press(&s, "shift-right", cx);
    open_peek_by_key(&s, cx);
    assert!(editor_selection(&s, cx).is_some(), "selected below");
    let from = peek_cell(&s, "Steve", cx);
    let to = peek_cell(&s, "here", cx);
    drag(&s, from, to, cx);
    assert_eq!(editor_selection(&s, cx), None);
    assert_eq!(peek_selection(&s, cx).as_deref(), Some("Steve [[beta]] "));
    assert!(peek_open(&s, cx));
}

#[gpui_kit::test]
fn a_selection_in_the_peek_ends_vim_visual(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start_vim(cx, &rt, A);
    let marker = cell_of(&s, "¹", cx);
    click(&s, marker, cx);
    press(&s, "v", cx);
    press(&s, "l", cx);
    assert_eq!(mode_label(&s, cx).as_deref(), Some("VISUAL"));
    open_peek_by_key(&s, cx);
    double_click_in_peek(&s, cx);
    assert_eq!(peek_selection(&s, cx).as_deref(), Some("Steve"));
    assert_eq!(mode_label(&s, cx).as_deref(), Some("NORMAL"));
    assert_eq!(editor_selection(&s, cx), None);
}

#[gpui_kit::test]
fn a_selection_in_the_peek_keeps_vim_insert(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start_vim(cx, &rt, A);
    let marker = cell_of(&s, "¹", cx);
    click(&s, marker, cx);
    press(&s, "i", cx);
    press(&s, "shift-right", cx);
    assert_eq!(mode_label(&s, cx).as_deref(), Some("INSERT"));
    open_peek_by_key(&s, cx);
    assert!(editor_selection(&s, cx).is_some(), "selected below");
    let from = peek_cell(&s, "Steve", cx);
    let to = peek_cell(&s, "here", cx);
    drag(&s, from, to, cx);
    assert_eq!(editor_selection(&s, cx), None);
    assert_eq!(mode_label(&s, cx).as_deref(), Some("INSERT"));
}

#[gpui_kit::test]
fn a_selection_in_the_peek_does_not_swallow_the_next_press(cx: &mut TestAppContext) {
    let (rt, _v, s) = open_woz_peek(cx);
    let _guard = rt.enter();
    double_click_in_peek(&s, cx);
    assert!(peek_open(&s, cx));
    let more = cell_of(&s, "more", cx);
    click(&s, more, cx);
    assert!(!peek_open(&s, cx));
    assert_eq!(caret(&s, cx), (0, 15), "the press placed the caret");
}

#[gpui_kit::test]
fn the_copy_chord_copies_the_peek_selection_and_keeps_it_open(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let writes = kimun_notes::logic::clipboard::capture_clipboard_writes();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    // A selection in the editor before the peek opens.
    let marker = cell_of(&s, "¹", cx);
    click(&s, marker, cx);
    press(&s, "shift-right", cx);
    open_peek_by_key(&s, cx);
    double_click_in_peek(&s, cx);
    press(&s, "ctrl-c", cx);
    assert_eq!(writes.texts(), vec!["Steve".to_string()]);
    assert_eq!(s.flash(cx).as_deref(), Some("copied"), "the copy says so");
    assert!(peek_open(&s, cx), "the copy keeps the peek");
    assert_eq!(peek_selection(&s, cx).as_deref(), Some("Steve"));
    assert_eq!(s.text(cx), A, "the editor text is unchanged");
}

#[gpui_kit::test]
fn the_copy_chord_with_no_peek_selection_closes_the_peek(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    // A selection in the editor below: the first char of the marker.
    let marker = cell_of(&s, "¹", cx);
    click(&s, marker, cx);
    press(&s, "shift-right", cx);
    open_peek_by_key(&s, cx);
    assert_eq!(peek_selection(&s, cx), None);
    press(&s, "ctrl-c", cx);
    assert!(!peek_open(&s, cx));
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("["), "the editor copied");
}

#[gpui_kit::test]
fn cut_and_select_all_close_the_peek_with_a_selection(cx: &mut TestAppContext) {
    let (rt, _v, s) = open_woz_peek(cx);
    let _guard = rt.enter();
    double_click_in_peek(&s, cx);
    press(&s, "ctrl-x", cx);
    assert!(!peek_open(&s, cx), "cut closes it");
    assert_eq!(s.text(cx), A, "nothing was cut below");
    // A press on another cell ends the click run of the first follow.
    let more = cell_of(&s, "more", cx);
    click(&s, more, cx);
    modifier_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    double_click_in_peek(&s, cx);
    press(&s, "ctrl-a", cx);
    assert!(!peek_open(&s, cx), "select all closes it");
}

#[gpui_kit::test]
fn typing_with_a_peek_selection_closes_it_and_types_below(cx: &mut TestAppContext) {
    let (rt, _v, s) = open_woz_peek(cx);
    let _guard = rt.enter();
    double_click_in_peek(&s, cx);
    let (row, col) = caret(&s, cx);
    assert_eq!(row, 0);
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("x", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!peek_open(&s, cx));
    let mut want: Vec<char> = A.chars().collect();
    want.insert(col, 'x');
    assert_eq!(s.text(cx), want.into_iter().collect::<String>());
}

/// The paste chord in the editor (Cmd-V on macOS, Ctrl-V elsewhere).
const PASTE: &str = if cfg!(target_os = "macos") {
    "cmd-v"
} else {
    "ctrl-v"
};

/// ADR 0080: the editor pastes through GPUI, the stack every GUI copy
/// writes to, so a paste after a GPUI write takes that text. On Wayland
/// the old arboard read waited forever on the window's own copy.
#[gpui_kit::test]
fn a_paste_after_a_gpui_write_pastes_that_text(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    assert!(!s.text(cx).contains("PASTED"));
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("PASTED".into()));
    press(&s, PASTE, cx);
    assert!(s.text(cx).contains("PASTED"), "{}", s.text(cx));
    assert_eq!(s.flash(cx).as_deref(), Some("pasted"));
}
