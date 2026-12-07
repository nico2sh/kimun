//! UI integration tests for `Back to Ask` (ADR-0053, amendment of
//! 2026-12-06): an open in the editor that ends a zoom on ASK shows the
//! button in the footer, a click zooms ASK again, and the events that
//! change the arrangement remove it. A real `Workspace` on a real, indexed
//! temp vault, with ASK answered by the scripted model of `ask_tests`.
#![cfg(test)]

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, Window};
use kimun_core::nfs::VaultPath;
use kimun_notes::keys::leader::LeaderAction;
use kimun_notes::logic::layout::{Dir, Panel, Side};
use kimun_notes::logic::layout_tree::{Axis, Leaf, SlotId};
use kimun_notes::logic::message::AppMessage;
use kimun_notes::logic::nav::DrawerView;
use tokio::runtime::Runtime;

use super::Workspace;
use super::ask_tests::{
    Stub, ZOOM, ask, ask_slot, click, drawn_el, leader, open_note, press, ready, type_in, zoomed,
};
use super::start_tests::{Started, drive, runtime, send};
use crate::status_row::{BACK_TO_ASK_ID, ZOOM_RESTORE_ID};
use crate::test_vault::TestVault;

/// The `FocusEditor` chord with the default Linux/Windows keymap.
const FOCUS_EDITOR: &str = "alt-e";
/// The note finder's chord.
const FINDER: &str = "ctrl-o";

fn path(p: &str) -> VaultPath {
    VaultPath::new(p)
}

/// Whether the footer draws `Back to Ask` in a fresh frame.
fn back_shown(s: &Started, cx: &mut TestAppContext) -> bool {
    drawn_el(s, BACK_TO_ASK_ID, cx)
}

/// Run `f` on the workspace with its window.
fn with_ws(
    s: &Started,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut gpui_kit::Context<Workspace>),
) {
    cx.update_window(s.handle, |_, window, cx| {
        s.workspace.update(cx, |w, cx| f(w, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
}

/// The slot `view` is placed in.
fn slot_of(s: &Started, view: DrawerView, cx: &TestAppContext) -> SlotId {
    cx.read(|cx| {
        s.workspace
            .read(cx)
            .layout
            .view_slot(&view)
            .expect("placed")
    })
}

/// A vault ready for ASK with one answered question, ASK zoomed.
fn zoomed_ask(cx: &mut TestAppContext, rt: &Runtime) -> (TestVault, Started) {
    let (v, started) = ready(cx, rt, Stub::with(Vec::new()));
    ask(&started, rt, "why?", cx);
    press(&started, ZOOM, cx);
    assert_eq!(zoomed(&started, cx), Some(ask_slot(&started, cx)));
    (v, started)
}

/// Open `b.md` from the note finder.
fn finder_open_b(s: &Started, rt: &Runtime, cx: &mut TestAppContext) {
    press(s, FINDER, cx);
    type_in(s, "b", cx);
    drive(rt, cx, |cx| {
        cx.read(|cx| {
            s.workspace
                .read(cx)
                .picker
                .as_ref()
                .and_then(|p| p.upgrade())
                .is_some_and(|p| {
                    let p = p.read(cx);
                    !p.is_loading()
                        && p.selected()
                            .is_some_and(|r| r.path().is_like(&path("b.md")))
                })
        })
    });
    press(s, "enter", cx);
    drive(rt, cx, |cx| {
        open_note(s, cx).is_some_and(|n| n.is_like(&path("b.md")))
    });
}

/// From a zoomed ASK, open the selected source's note with `o`.
fn open_source(s: &Started, rt: &Runtime, cx: &mut TestAppContext) {
    leader(s, LeaderAction::AskSource, cx);
    press(s, "o", cx);
    drive(rt, cx, |cx| zoomed(s, cx).is_none());
}

/// A zoomed ASK, then a source open: the button shows.
fn opened_from_zoomed_ask(cx: &mut TestAppContext, rt: &Runtime) -> (TestVault, Started) {
    let (v, started) = zoomed_ask(cx, rt);
    open_source(&started, rt, cx);
    assert!(back_shown(&started, cx));
    (v, started)
}

// ── where it shows ───────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_source_open_from_zoomed_ask_shows_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = zoomed_ask(cx, &rt);
    open_source(&started, &rt, cx);
    assert_eq!(zoomed(&started, cx), None);
    assert!(back_shown(&started, cx));
    assert!(!drawn_el(&started, ZOOM_RESTORE_ID, cx));
}

#[gpui_kit::test]
fn save_as_note_with_open_shows_back_to_ask(cx: &mut TestAppContext) {
    use super::ask::footer_save_id;
    use super::ask_tests::last_turn;
    use super::modal::ModalKind;
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = zoomed_ask(cx, &rt);
    click(&started, footer_save_id(last_turn(&started, cx)), cx);
    drive(&rt, cx, |cx| {
        started.shown_modal(cx) == Some(ModalKind::CreateNote)
    });
    // Enter is `Save and open`.
    press(&started, "enter", cx);
    drive(&rt, cx, |cx| {
        open_note(&started, cx).is_some_and(|n| !n.is_like(&path("a.md")))
    });
    assert_eq!(zoomed(&started, cx), None);
    assert!(back_shown(&started, cx));
}

#[gpui_kit::test]
fn a_picker_open_from_zoomed_ask_shows_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = zoomed_ask(cx, &rt);
    finder_open_b(&started, &rt, cx);
    assert_eq!(zoomed(&started, cx), None);
    assert!(back_shown(&started, cx));
}

/// The open shows the tab that already holds the note: the button stays,
/// because the open itself made the switch.
#[gpui_kit::test]
fn an_open_of_a_note_in_a_hidden_tab_keeps_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    let first = cx.read(|cx| started.workspace.read(cx).layout.region().shown());
    started
        .workspace
        .update(cx, |w, cx| w.open_note_in_new_tab(path("b.md"), cx));
    drive(&rt, cx, |cx| {
        open_note(&started, cx).is_some_and(|n| n.is_like(&path("b.md")))
    });
    started.workspace.update(cx, |w, cx| w.show_tab(first, cx));
    cx.run_until_parked();
    ask(&started, &rt, "why?", cx);
    press(&started, ZOOM, cx);
    assert_eq!(zoomed(&started, cx), Some(ask_slot(&started, cx)));
    send(&started, AppMessage::open(path("b.md")), cx);
    drive(&rt, cx, |cx| {
        open_note(&started, cx).is_some_and(|n| n.is_like(&path("b.md")))
    });
    assert_ne!(
        cx.read(|cx| started.workspace.read(cx).layout.region().shown()),
        first,
        "the open showed the other tab"
    );
    assert_eq!(zoomed(&started, cx), None);
    assert!(back_shown(&started, cx));
}

/// Planner decision 2: the keyboard going to the editor counts, even
/// with no open.
#[gpui_kit::test]
fn focus_editor_from_zoomed_ask_shows_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = zoomed_ask(cx, &rt);
    press(&started, FOCUS_EDITOR, cx);
    assert!(back_shown(&started, cx));
    assert_eq!(zoomed(&started, cx), None);
}

#[gpui_kit::test]
fn an_open_from_a_zoomed_editor_shows_no_button(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    press(&started, FOCUS_EDITOR, cx);
    press(&started, ZOOM, cx);
    assert_eq!(zoomed(&started, cx), Some(Leaf::Editor));
    finder_open_b(&started, &rt, cx);
    assert!(!back_shown(&started, cx));
}

#[gpui_kit::test]
fn an_open_from_another_zoomed_slot_shows_no_button(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    let files = slot_of(&started, DrawerView::Files, cx);
    with_ws(&started, cx, |w, window, cx| {
        w.focus_panel(Panel::Drawer(Side::Left), window, cx)
    });
    press(&started, ZOOM, cx);
    assert_eq!(zoomed(&started, cx), Some(Leaf::Slot(files)));
    finder_open_b(&started, &rt, cx);
    assert_eq!(zoomed(&started, cx), None);
    assert!(!back_shown(&started, cx));
}

// ── what keeps it ────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_focus_change_keeps_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = opened_from_zoomed_ask(cx, &rt);
    with_ws(&started, cx, |w, window, cx| {
        w.focus_panel(Panel::Drawer(Side::Left), window, cx)
    });
    assert!(back_shown(&started, cx));
    with_ws(&started, cx, |w, window, cx| {
        w.focus_panel(Panel::Drawer(Side::Right), window, cx)
    });
    assert!(back_shown(&started, cx));
}

#[gpui_kit::test]
fn a_new_thread_keeps_back_to_ask(cx: &mut TestAppContext) {
    use super::ask::NEW_ID;
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = opened_from_zoomed_ask(cx, &rt);
    click(&started, NEW_ID, cx);
    assert!(super::ask_tests::turn_ids(&started, cx).is_empty());
    assert!(back_shown(&started, cx));
}

/// A rail click that shows another view in a slot that is already drawn
/// opens no slot (spec item 8).
#[gpui_kit::test]
fn a_rail_click_into_a_drawn_slot_keeps_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = opened_from_zoomed_ask(cx, &rt);
    let files = slot_of(&started, DrawerView::Files, cx);
    let view = cx.read(|cx| {
        let ws = started.workspace.read(cx);
        ws.rail_views()
            .iter()
            .copied()
            .find(|v| {
                *v != DrawerView::Files
                    && *v != DrawerView::Ask
                    && ws.layout.view_slot(v).is_none_or(|s| s == files)
            })
            .expect("a view for FILES' slot")
    });
    with_ws(&started, cx, |w, _, _| {
        w.layout.move_view(view, files);
        w.layout.hide_view(&view);
        w.layout.show_view(&DrawerView::Files, false);
    });
    let drawn = |cx: &mut TestAppContext| cx.read(|cx| started.workspace.read(cx).drawn_slots());
    let before = drawn(cx);
    with_ws(&started, cx, |w, window, cx| {
        w.activate_rail_view(view, window, cx)
    });
    assert_eq!(
        cx.read(|cx| started.workspace.read(cx).layout.shown(files)),
        Some(view)
    );
    assert_eq!(drawn(cx), before, "no slot opened");
    assert!(back_shown(&started, cx));
}

/// A divider drag and a window resize change sizes, not slots.
#[gpui_kit::test]
fn a_divider_drag_keeps_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = opened_from_zoomed_ask(cx, &rt);
    let ask = ask_slot(&started, cx);
    with_ws(&started, cx, |w, _, _| {
        let files = Leaf::Slot(w.layout.view_slot(&DrawerView::Files).unwrap());
        assert!(w.layout.resize_after(files, 0.05));
    });
    assert!(back_shown(&started, cx));
    // A small window collapses a slot: still no slot opened or closed.
    cx.simulate_window_resize(
        started.handle,
        gpui_kit::size(gpui_kit::px(700.), gpui_kit::px(800.)),
    );
    assert!(back_shown(&started, cx));
    assert!(
        cx.read(|cx| !started.workspace.read(cx).collapsed.is_empty()),
        "a slot collapsed in the small window"
    );
    cx.simulate_window_resize(
        started.handle,
        gpui_kit::size(gpui_kit::px(5000.), gpui_kit::px(1000.)),
    );
    assert!(back_shown(&started, cx));
    assert_eq!(ask_slot(&started, cx), ask);
}

/// A second open, with the button on: it stays and still zooms ASK.
#[gpui_kit::test]
fn a_second_open_keeps_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = opened_from_zoomed_ask(cx, &rt);
    finder_open_b(&started, &rt, cx);
    assert!(back_shown(&started, cx));
    click(&started, BACK_TO_ASK_ID, cx);
    assert_eq!(zoomed(&started, cx), Some(ask_slot(&started, cx)));
}

// ── what removes it ──────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_zoom_on_the_editor_removes_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = opened_from_zoomed_ask(cx, &rt);
    press(&started, FOCUS_EDITOR, cx);
    press(&started, ZOOM, cx);
    assert_eq!(zoomed(&started, cx), Some(Leaf::Editor));
    assert!(!back_shown(&started, cx));
    assert!(drawn_el(&started, ZOOM_RESTORE_ID, cx));
}

/// A zoom elsewhere ends the button for good: it does not come back when
/// that zoom ends.
#[gpui_kit::test]
fn a_zoom_elsewhere_removes_back_to_ask_for_good(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = opened_from_zoomed_ask(cx, &rt);
    press(&started, FOCUS_EDITOR, cx);
    press(&started, ZOOM, cx);
    assert!(!back_shown(&started, cx));
    press(&started, ZOOM, cx);
    assert_eq!(zoomed(&started, cx), None);
    assert!(!back_shown(&started, cx));
}

#[gpui_kit::test]
fn a_new_slot_removes_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = opened_from_zoomed_ask(cx, &rt);
    let files = slot_of(&started, DrawerView::Files, cx);
    with_ws(&started, cx, |w, _, _| {
        w.layout.split_slot(files, Axis::Vertical).unwrap();
    });
    assert!(!back_shown(&started, cx));
}

#[gpui_kit::test]
fn a_hidden_slot_drawn_removes_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    with_ws(&started, cx, |w, window, cx| {
        w.toggle_side(Side::Left, window, cx)
    });
    ask(&started, &rt, "why?", cx);
    press(&started, ZOOM, cx);
    open_source(&started, &rt, cx);
    assert!(back_shown(&started, cx));
    with_ws(&started, cx, |w, window, cx| {
        w.toggle_side(Side::Left, window, cx)
    });
    assert!(!back_shown(&started, cx));
}

#[gpui_kit::test]
fn a_slot_close_removes_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    // A second, empty slot under FILES, made before the zoom.
    let files = slot_of(&started, DrawerView::Files, cx);
    let mut extra = None;
    with_ws(&started, cx, |w, _, _| {
        extra = Some(w.layout.split_slot(files, Axis::Vertical).unwrap());
    });
    ask(&started, &rt, "why?", cx);
    press(&started, ZOOM, cx);
    open_source(&started, &rt, cx);
    assert!(back_shown(&started, cx));
    with_ws(&started, cx, |w, window, cx| {
        w.close_slot(extra.unwrap(), window, cx)
    });
    assert!(!back_shown(&started, cx));
}

#[gpui_kit::test]
fn a_slot_move_removes_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = opened_from_zoomed_ask(cx, &rt);
    with_ws(&started, cx, |w, _, _| {
        w.layout.place_beside_editor(DrawerView::Files, Dir::Down);
    });
    assert!(!back_shown(&started, cx));
}

#[gpui_kit::test]
fn ask_hidden_from_the_rail_removes_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = opened_from_zoomed_ask(cx, &rt);
    with_ws(&started, cx, |w, window, cx| {
        w.activate_rail_view(DrawerView::Ask, window, cx)
    });
    assert!(!cx.read(|cx| started.workspace.read(cx).ask_shown()));
    assert!(!back_shown(&started, cx));
}

#[gpui_kit::test]
fn ask_moved_to_another_slot_removes_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = opened_from_zoomed_ask(cx, &rt);
    let before = ask_slot(&started, cx);
    with_ws(&started, cx, |w, _, _| {
        w.move_to_side(DrawerView::Ask, Side::Left)
    });
    assert_ne!(ask_slot(&started, cx), before);
    assert!(!back_shown(&started, cx));
}

/// Another tab, shown after the open, removes the button.
#[gpui_kit::test]
fn another_tab_after_the_open_removes_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    let first = cx.read(|cx| started.workspace.read(cx).layout.region().shown());
    started
        .workspace
        .update(cx, |w, cx| w.open_note_in_new_tab(path("b.md"), cx));
    drive(&rt, cx, |cx| {
        open_note(&started, cx).is_some_and(|n| n.is_like(&path("b.md")))
    });
    let second = cx.read(|cx| started.workspace.read(cx).layout.region().shown());
    started.workspace.update(cx, |w, cx| w.show_tab(first, cx));
    cx.run_until_parked();
    ask(&started, &rt, "why?", cx);
    press(&started, ZOOM, cx);
    press(&started, FOCUS_EDITOR, cx);
    assert!(back_shown(&started, cx));
    started.workspace.update(cx, |w, cx| w.show_tab(second, cx));
    cx.run_until_parked();
    assert!(!back_shown(&started, cx));
}

#[gpui_kit::test]
fn leave_vault_removes_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = opened_from_zoomed_ask(cx, &rt);
    with_ws(&started, cx, |w, window, cx| w.leave_vault(window, cx));
    assert!(cx.read(|cx| started.workspace.read(cx).zoom_return.is_none()));
    assert!(!back_shown(&started, cx));
}

// ── the click ────────────────────────────────────────────────────────────

/// The sources list's focus target (`DrawerList`'s rows element).
const LIST_ROWS_ID: &str = "ask-sources-list-rows";

/// A model whose answers each cite `a.md` and `b.md`: two source rows.
fn two_sources() -> std::sync::Arc<Stub> {
    use super::ask_tests::read;
    Stub::scripted(
        Vec::new(),
        (
            "see [1] and [2]".to_string(),
            vec![read("a.md"), read("b.md")],
        ),
    )
}

fn selected_question(s: &Started, cx: &TestAppContext) -> Option<String> {
    let view = super::ask_tests::view(s, cx);
    cx.read(|cx| {
        view.read(cx)
            .thread()
            .selected()
            .map(|t| t.question.clone())
    })
}

fn scroll_y(s: &Started, cx: &TestAppContext) -> f32 {
    let view = super::ask_tests::view(s, cx);
    cx.read(|cx| view.read(cx).scroll_y())
}

fn sources_row(s: &Started, cx: &TestAppContext) -> Option<usize> {
    cx.read(|cx| {
        let sources = s.workspace.read(cx).ask_sources.clone()?;
        sources.read(cx).list.read(cx).selected()
    })
}

/// Whether the element `id` has the keyboard in a fresh frame.
fn has_keyboard(s: &Started, id: &'static str, cx: &mut TestAppContext) -> bool {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        super::ask_tests::find_el(window, id)
            .and_then(|e| e.focused())
            .unwrap_or(false)
    })
    .unwrap()
}

#[gpui_kit::test]
fn back_to_ask_zooms_ask_and_keeps_turn_scroll_and_reader(cx: &mut TestAppContext) {
    use super::ask_sources::READER_ID;
    let rt = runtime();
    let _guard = rt.enter();
    let long = (1..=80)
        .map(|i| format!("Line {i} of a long answer [1]."))
        .collect::<Vec<_>>()
        .join("\n\n");
    let (_v, started) = ready(cx, &rt, Stub::with(vec![Ok(&long), Ok(&long)]));
    ask(&started, &rt, "first?", cx);
    ask(&started, &rt, "second?", cx);
    press(&started, ZOOM, cx);
    // Select the first turn and scroll.
    let first = super::ask_tests::turn_ids(&started, cx)[0];
    let view = super::ask_tests::view(&started, cx);
    view.update(cx, |v, cx| v.select_turn(first, cx));
    view.update(cx, |v, _| v.set_scroll_y(200.));
    // A frame lays the scroll out.
    assert!(drawn_el(&started, super::ask::TURNS_ID, cx));
    leader(&started, LeaderAction::AskSource, cx);
    assert!(drawn_el(&started, READER_ID, cx));
    let turn = selected_question(&started, cx);
    let scroll = scroll_y(&started, cx);
    assert_eq!(turn.as_deref(), Some("first?"));
    assert!(scroll != 0., "the turn list is scrolled");
    press(&started, "o", cx);
    drive(&rt, cx, |cx| zoomed(&started, cx).is_none());
    click(&started, BACK_TO_ASK_ID, cx);
    assert_eq!(zoomed(&started, cx), Some(ask_slot(&started, cx)));
    assert_eq!(selected_question(&started, cx), turn);
    assert_eq!(scroll_y(&started, cx), scroll);
    assert!(drawn_el(&started, READER_ID, cx));
    assert!(!back_shown(&started, cx));
}

#[gpui_kit::test]
fn back_to_ask_returns_to_the_sources_list_on_the_same_row(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, two_sources());
    ask(&started, &rt, "why?", cx);
    press(&started, ZOOM, cx);
    leader(&started, LeaderAction::AskSource, cx);
    assert!(has_keyboard(&started, LIST_ROWS_ID, cx));
    press(&started, "down", cx);
    assert_eq!(sources_row(&started, cx), Some(1));
    press(&started, "o", cx);
    drive(&rt, cx, |cx| {
        open_note(&started, cx).is_some_and(|n| n.is_like(&path("b.md")))
    });
    assert!(back_shown(&started, cx));
    click(&started, BACK_TO_ASK_ID, cx);
    assert!(has_keyboard(&started, LIST_ROWS_ID, cx));
    assert_eq!(sources_row(&started, cx), Some(1));
}

#[gpui_kit::test]
fn back_to_ask_returns_to_the_composer(cx: &mut TestAppContext) {
    use super::ask::COMPOSER_ID;
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = zoomed_ask(cx, &rt);
    assert!(has_keyboard(&started, COMPOSER_ID, cx));
    finder_open_b(&started, &rt, cx);
    click(&started, BACK_TO_ASK_ID, cx);
    assert!(has_keyboard(&started, COMPOSER_ID, cx));
}

#[gpui_kit::test]
fn back_to_ask_returns_to_the_turn_list(cx: &mut TestAppContext) {
    use super::ask::TURNS_ID;
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = zoomed_ask(cx, &rt);
    // Escape on the composer goes up to the turn list.
    press(&started, "escape", cx);
    assert!(has_keyboard(&started, TURNS_ID, cx));
    finder_open_b(&started, &rt, cx);
    click(&started, BACK_TO_ASK_ID, cx);
    assert!(has_keyboard(&started, TURNS_ID, cx));
}

#[gpui_kit::test]
fn back_to_ask_returns_to_a_clicked_turn_list(cx: &mut TestAppContext) {
    use super::ask::{TURNS_ID, turn_element_id};
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = zoomed_ask(cx, &rt);
    let id = super::ask_tests::turn_ids(&started, cx)[0];
    click(&started, turn_element_id(id), cx);
    assert!(has_keyboard(&started, TURNS_ID, cx));
    finder_open_b(&started, &rt, cx);
    click(&started, BACK_TO_ASK_ID, cx);
    assert!(has_keyboard(&started, TURNS_ID, cx));
}

/// A click on the turn list's empty area, below the last turn, also makes
/// the turn list the part to return to.
#[gpui_kit::test]
fn back_to_ask_returns_to_a_turn_list_clicked_below_the_turns(cx: &mut TestAppContext) {
    use super::ask::{COMPOSER_ID, TURNS_ID, turn_element_id};
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = zoomed_ask(cx, &rt);
    assert!(has_keyboard(&started, COMPOSER_ID, cx));
    let id = super::ask_tests::turn_ids(&started, cx)[0];
    cx.update_window(started.handle, |_, window, cx| {
        window.render_frame(cx);
        let list = window.find(TURNS_ID).bounds();
        let turn = window.find(turn_element_id(id)).bounds();
        let offset = gpui_kit::point(gpui_kit::px(10.), list.size.height - gpui_kit::px(5.));
        assert!(
            !turn.contains(&(list.origin + offset)),
            "the click misses the turn: {turn:?} in {list:?}"
        );
        window.click_at(TURNS_ID, offset, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(has_keyboard(&started, TURNS_ID, cx));
    finder_open_b(&started, &rt, cx);
    click(&started, BACK_TO_ASK_ID, cx);
    assert!(has_keyboard(&started, TURNS_ID, cx));
}

/// The sources part closed after the open: the turn list takes the
/// keyboard.
#[gpui_kit::test]
fn back_to_ask_falls_back_to_the_turn_list(cx: &mut TestAppContext) {
    use super::ask::{TURNS_ID, sources_toggle_id};
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = zoomed_ask(cx, &rt);
    open_source(&started, &rt, cx);
    let view = super::ask_tests::view(&started, cx);
    assert!(cx.read(|cx| view.read(cx).sources_open()));
    let id = super::ask_tests::last_turn(&started, cx);
    // The sources part closes, while ASK is drawn in its slot.
    click(&started, sources_toggle_id(id), cx);
    assert!(!cx.read(|cx| view.read(cx).sources_open()));
    // The click above gave ASK the keyboard: give it back to the editor.
    press(&started, FOCUS_EDITOR, cx);
    assert!(back_shown(&started, cx));
    click(&started, BACK_TO_ASK_ID, cx);
    assert!(has_keyboard(&started, TURNS_ID, cx));
}

// ── opens in a new tab ───────────────────────────────────────────────────

/// An open that makes a new tab ends the zoom on ASK: the button shows,
/// and the new tab does not remove it.
#[gpui_kit::test]
fn a_new_tab_open_from_zoomed_ask_shows_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = zoomed_ask(cx, &rt);
    let before = cx.read(|cx| started.workspace.read(cx).layout.region().shown());
    started
        .workspace
        .update(cx, |w, cx| w.open_note_in_new_tab(path("b.md"), cx));
    drive(&rt, cx, |cx| {
        open_note(&started, cx).is_some_and(|n| n.is_like(&path("b.md")))
    });
    assert_ne!(
        cx.read(|cx| started.workspace.read(cx).layout.region().shown()),
        before,
        "a new tab shows"
    );
    assert_eq!(zoomed(&started, cx), None);
    assert!(back_shown(&started, cx));
}

/// A facet view's follow to an attachment opens it in a new tab: the same
/// rule as for a note.
#[gpui_kit::test]
fn an_attachment_open_in_a_new_tab_from_zoomed_ask_shows_back_to_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, started) = zoomed_ask(cx, &rt);
    let file = path("pic.png");
    rt.block_on(v.vault.save_attachment(&file, b"not really a png"))
        .expect("the attachment is saved");
    let before = cx.read(|cx| started.workspace.read(cx).layout.region().shown());
    started
        .workspace
        .update(cx, |w, cx| w.open_attachment_in_new_tab(&file, cx));
    cx.run_until_parked();
    assert_ne!(
        cx.read(|cx| started.workspace.read(cx).layout.region().shown()),
        before,
        "a new tab shows"
    );
    assert_eq!(zoomed(&started, cx), None);
    assert!(back_shown(&started, cx));
}
