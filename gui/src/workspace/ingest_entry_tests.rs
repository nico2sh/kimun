//! UI integration tests for the Ingest chooser of the Ask view: a real
//! `Workspace` on a real temp vault, the server a stub, the chooser driven
//! through the window's keys. Nothing here talks to a network: an ingest of
//! a URL stops at its save card.
#![cfg(test)]

use gpui_kit::TestAppContext;
use kimun_notes::ask::actions::GroupState;
use kimun_notes::keys::leader::LeaderAction;
use kimun_notes::logic::files::FileListEntry;
use tokio::runtime::Runtime;

use super::ask_tests::{
    Stub, drawn, group_state, leader, pending, press, ready_with, shown, turn_ids, turns, type_in,
    view,
};
use super::modal::ModalKind;
use super::start_tests::{Started, drive, runtime};
use crate::test_vault::TestVault;

fn ready(
    cx: &mut TestAppContext,
    rt: &Runtime,
    stub: std::sync::Arc<Stub>,
) -> (TestVault, Started) {
    ready_with(cx, rt, stub, false)
}

/// The paths the chooser lists, once the rows of its query have landed.
pub(super) fn rows(s: &Started, rt: &Runtime, cx: &mut TestAppContext) -> Vec<String> {
    let picker = cx.read(|cx| {
        s.workspace
            .read(cx)
            .picker
            .as_ref()
            .and_then(|p| p.upgrade())
            .expect("the chooser is open")
    });
    drive(rt, cx, |cx| !cx.read(|cx| picker.read(cx).is_loading()));
    cx.read(|cx| {
        picker
            .read(cx)
            .rows()
            .iter()
            .map(|row| match row {
                FileListEntry::CreateNote { path, .. } => format!("Create: {path}"),
                other => other.path().to_string(),
            })
            .collect()
    })
}

#[gpui_kit::test]
fn the_ingest_leaf_opens_the_chooser(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = ready(cx, &rt, Stub::with(Vec::new()));
    leader(&s, LeaderAction::AskIngest, cx);
    assert_eq!(s.shown_modal(cx), Some(ModalKind::IngestSource));
}

#[gpui_kit::test]
fn typing_filters_the_note_list(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = ready(cx, &rt, Stub::with(Vec::new()));
    leader(&s, LeaderAction::AskIngest, cx);
    let all = rows(&s, &rt, cx);
    assert!(all.iter().any(|p| p.ends_with("a.md")) && all.iter().any(|p| p.ends_with("b.md")));
    type_in(&s, "b", cx);
    let filtered = rows(&s, &rt, cx);
    assert_eq!(filtered.len(), 1, "{filtered:?}");
    assert!(filtered[0].ends_with("b.md"));
}

#[gpui_kit::test]
fn an_empty_input_does_nothing_and_esc_closes(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, s) = ready(cx, &rt, stub.clone());
    leader(&s, LeaderAction::AskIngest, cx);
    rows(&s, &rt, cx);
    press(&s, "enter", cx);
    assert_eq!(s.shown_modal(cx), Some(ModalKind::IngestSource));
    assert!(turns(&s, cx).is_empty());
    press(&s, "escape", cx);
    assert_eq!(s.shown_modal(cx), None);
    assert!(turns(&s, cx).is_empty());
    assert!(stub.asked().is_empty());
}

#[gpui_kit::test]
fn a_url_in_the_chooser_starts_an_ingest_with_a_save_card(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, s) = ready(cx, &rt, stub.clone());
    leader(&s, LeaderAction::AskIngest, cx);
    type_in(&s, "https://example.com/page", cx);
    press(&s, "enter", cx);
    drive(&rt, cx, |cx| {
        !turn_ids(&s, cx).is_empty() && !pending(&s, cx)
    });
    assert_eq!(s.shown_modal(cx), None);
    assert!(shown(&s, cx), "the Ask view shows");
    assert_eq!(turns(&s, cx)[0].0, "Ingest https://example.com/page");
    let id = turn_ids(&s, cx)[0];
    assert_eq!(group_state(&s, id, cx), Some(GroupState::Open));
    assert!(stub.asked().is_empty());
    assert!(
        turns(&s, cx)[0].1.starts_with("Confirm the card"),
        "{:?}",
        turns(&s, cx)
    );
    assert!(drawn(&s, id, cx), "the card's text is drawn above it");
    // The start turn asked the vault, not the server: it cannot run again.
    let view = view(&s, cx);
    let actions = cx.read(|cx| view.read(cx).actions(cx));
    assert!(!actions.regenerate);
    assert_eq!(
        actions.regenerate_tip,
        Some(kimun_notes::ask::session::NO_REGENERATE_START)
    );
}

/// Typing `ingest <url>` in the question box does what the chooser does.
#[gpui_kit::test]
fn typing_ingest_with_a_url_starts_an_ingest_with_a_save_card(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, s) = ready_with(cx, &rt, stub.clone(), true);
    super::ask_tests::open_view(&s, &rt, cx);
    type_in(&s, "ingest https://example.com/page", cx);
    press(&s, "enter", cx);
    drive(&rt, cx, |cx| {
        !turn_ids(&s, cx).is_empty() && !pending(&s, cx)
    });
    assert_eq!(turns(&s, cx)[0].0, "Ingest https://example.com/page");
    let id = turn_ids(&s, cx)[0];
    assert_eq!(group_state(&s, id, cx), Some(GroupState::Open));
    assert!(stub.asked().is_empty());
}

#[gpui_kit::test]
fn a_picked_note_starts_an_ingest_of_that_note(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, s) = ready(cx, &rt, stub.clone());
    leader(&s, LeaderAction::AskIngest, cx);
    type_in(&s, "b", cx);
    rows(&s, &rt, cx);
    press(&s, "enter", cx);
    drive(&rt, cx, |cx| {
        !turn_ids(&s, cx).is_empty() && !pending(&s, cx)
    });
    assert_eq!(s.shown_modal(cx), None);
    assert!(shown(&s, cx));
    // A plain vault saves nothing first: the follow-up starts at once.
    assert_eq!(turns(&s, cx)[0].0, "Ingest b: summary note");
    assert_eq!(stub.asked().len(), 1);
}

/// While a turn waits for its answer the leaf (and the palette row, which
/// sends the same leaf) opens no chooser and says why, so nothing typed is
/// thrown away.
#[gpui_kit::test]
fn the_ingest_leaf_while_a_turn_runs_opens_no_chooser_and_says_why(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = ready(cx, &rt, Stub::with(Vec::new()));
    super::ask_tests::open_view(&s, &rt, cx);
    type_in(&s, "why?", cx);
    press(&s, "enter", cx);
    assert!(pending(&s, cx));
    leader(&s, LeaderAction::AskIngest, cx);
    assert_eq!(s.shown_modal(cx), None);
    assert_eq!(
        s.flash(cx).as_deref(),
        Some("Ask is busy. Try again when the answer is done.")
    );
    drive(&rt, cx, |cx| !pending(&s, cx));
}
