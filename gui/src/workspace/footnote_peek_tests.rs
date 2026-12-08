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

/// A vault holding `notes`, started on `first`, the double-click clock
/// frozen, driven until the note shows and the index is built.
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
    freeze(&s, cx);
    (v, s)
}

/// Two simulated presses are a double-click by the clock between them.
fn freeze(s: &Started, cx: &mut TestAppContext) {
    cx.update(|cx| {
        let editor = s.workspace.read(cx).active_state().editor.clone();
        editor.update(cx, |view, _| {
            view.set_clock(crate::editor_view::frozen_clock)
        });
    });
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
        let painted = editor.read(cx).painted.clone()?;
        let (row, col) = painted
            .row_paint
            .iter()
            .enumerate()
            .find_map(|(row, paint)| {
                let text = paint.text();
                text.find(needle)
                    .map(|at| (row, text[..at].chars().count() as u16))
            })?;
        let c = painted.cells;
        Some(point(
            painted.origin.x + px(c.x_of(col) + c.width() / 2.0),
            painted.origin.y + px(c.y_of(row as u16) + c.height() / 2.0),
        ))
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

fn double_click(s: &Started, at: Point<Pixels>, cx: &mut TestAppContext) {
    click(s, at, cx);
    click(s, at, cx);
}

/// Double-click the first cell of `needle` in the active editor.
fn double_click_on(s: &Started, needle: &str, cx: &mut TestAppContext) {
    let at = cell_of(s, needle, cx);
    double_click(s, at, cx);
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
fn a_double_click_on_a_marker_opens_the_peek_with_the_definition(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    let marker = cell_of(&s, "¹", cx);
    double_click(&s, marker, cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    press(&s, "right", cx);
    assert!(!peek_open(&s, cx), "a key closes it");
    // The double-click left the caret on the `[`, at the marker start.
    assert_eq!(caret(&s, cx), (0, 5), "and acts in the editor");
    // Off the marker, so it draws its number again.
    press(&s, "home", cx);
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    let outside = cell_of(&s, "more", cx);
    click(&s, outside, cx);
    assert!(!peek_open(&s, cx), "a press outside closes it");
    // A wheel step in the editor; one in the peek keeps it open.
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
    assert_eq!(peek_group(&s, cx), Some(first));
    cx.update(|cx| {
        s.workspace.update(cx, |w, cx| {
            w.open_note_in_split(path("b.md"), Axis::Horizontal, cx)
        })
    });
    drive(&rt, cx, |cx| s.text(cx) == b);
    freeze(&s, cx);
    let second = active(&s, cx);
    assert_ne!(first, second);
    // The marker shows as its label while the caret is off its row.
    double_click_on(&s, "¹ too", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
        window.dispatch_event(
            gpui_kit::MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers,
                click_count: count,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_modal_opening_closes_the_peek(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start(cx, &rt, &[("a.md", A), ("beta.md", BETA)], "a.md");
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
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
    double_click_on(&s, "¹", cx);
    assert!(peek_open(&s, cx));
    cx.simulate_window_resize(s.handle, gpui_kit::size(px(500.), px(400.)));
    cx.run_until_parked();
    assert!(!peek_open(&s, cx));
}
