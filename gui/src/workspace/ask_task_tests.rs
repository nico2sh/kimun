//! UI integration tests for Task mode (CONTEXT.md: **Task mode**): a typed
//! `task:` shows an estimate card and waits; nothing goes to the model
//! before Approve. Cancel leaves one line. The leader's "start a task"
//! fills the composer. The Thread asks the scripted model of
//! [`super::ask_tests`].
#![cfg(test)]

use std::sync::Arc;

use gpui_kit::TestAppContext;
use kimun_notes::agent::run::Limits;
use kimun_notes::ask::task::{TASK_CANCELLED, estimate_lines};
use kimun_notes::keys::leader::LeaderAction;
use tokio::runtime::Runtime;

use super::ask::{task_approve_id, task_cancel_id, task_estimate_id};
use super::ask_tests::{
    Stub, drawn_el, label, leader, pending, press, ready_with, shown, turn_ids, turns, type_in,
    view,
};
use super::start_tests::{Started, drive, runtime};
use crate::test_vault::TestVault;

/// A ready window with a typed task sent: its estimate waits.
fn with_task(cx: &mut TestAppContext, rt: &Runtime) -> (TestVault, Started, Arc<Stub>, u64) {
    let stub = Stub::with(Vec::new());
    let (v, started) = ready_with(cx, rt, stub.clone(), false);
    press(&started, "f6", cx);
    drive(rt, cx, |cx| shown(&started, cx));
    type_in(&started, "task: build an overview", cx);
    press(&started, "enter", cx);
    let id = turn_ids(&started, cx)[0];
    (v, started, stub, id)
}

fn composer_text(s: &Started, cx: &TestAppContext) -> String {
    let view = view(s, cx);
    cx.read(|cx| view.read(cx).composer_text(cx))
}

/// The estimate card shows the limits and the token estimate with its two
/// buttons, and nothing is asked before Approve; `a` approves.
#[gpui_kit::test]
fn a_task_shows_its_estimate_card_and_a_approves_it(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s, stub, id) = with_task(cx, &rt);
    assert_eq!(
        turns(&s, cx),
        [("build an overview".to_string(), "estimate".to_string())]
    );
    assert_eq!(composer_text(&s, cx), "", "the composer is emptied");
    assert!(drawn_el(&s, task_estimate_id(id), cx));
    assert_eq!(
        label(&s, task_estimate_id(id), cx),
        Some(estimate_lines(&Limits::TASK).join(" "))
    );
    assert!(
        label(&s, task_estimate_id(id), cx)
            .unwrap()
            .contains("up to about 4,500,000 tokens of input"),
        "the worst case comes first"
    );
    assert!(drawn_el(&s, task_approve_id(id), cx));
    assert!(drawn_el(&s, task_cancel_id(id), cx));
    drive(&rt, cx, |_| true);
    assert!(stub.asked().is_empty(), "nothing goes before Approve");

    press(&s, "a", cx);
    drive(&rt, cx, |cx| !pending(&s, cx));
    assert!(!drawn_el(&s, task_estimate_id(id), cx));
    let asked = stub.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, "build an overview");
}

/// A click on Cancel takes the estimate away and leaves one line.
#[gpui_kit::test]
fn cancel_removes_the_estimate(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s, stub, id) = with_task(cx, &rt);
    super::ask_tests::click(&s, task_cancel_id(id), cx);
    assert_eq!(
        turns(&s, cx),
        [("build an overview".to_string(), TASK_CANCELLED.to_string())]
    );
    assert!(!drawn_el(&s, task_estimate_id(id), cx));
    assert!(stub.asked().is_empty());
}

/// `x` cancels too; a click on Approve runs the task.
#[gpui_kit::test]
fn x_cancels_and_a_click_on_approve_runs(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s, stub, id) = with_task(cx, &rt);
    press(&s, "x", cx);
    assert_eq!(turns(&s, cx)[0].1, TASK_CANCELLED);

    press(&s, "i", cx);
    type_in(&s, "task: tidy my inbox", cx);
    press(&s, "enter", cx);
    let next = turn_ids(&s, cx)[1];
    assert_ne!(next, id);
    super::ask_tests::click(&s, task_approve_id(next), cx);
    drive(&rt, cx, |cx| !pending(&s, cx));
    assert_eq!(stub.asked().len(), 1);
    assert_eq!(stub.asked()[0].0, "tidy my inbox");
}

/// `task:` alone starts nothing and keeps the text; the leader's "start a
/// task" fills `task: ` in the composer.
#[gpui_kit::test]
fn an_empty_task_starts_nothing_and_the_leader_fills_the_draft(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, s) = ready_with(cx, &rt, stub.clone(), false);
    leader(&s, LeaderAction::AskTask, cx);
    drive(&rt, cx, |cx| shown(&s, cx));
    assert_eq!(composer_text(&s, cx), "task: ");
    press(&s, "enter", cx);
    assert!(turn_ids(&s, cx).is_empty());
    assert_eq!(composer_text(&s, cx), "task: ", "the text stays");
    assert!(stub.asked().is_empty());
}
