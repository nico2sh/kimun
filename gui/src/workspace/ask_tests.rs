//! UI integration tests for the Ask view (M7c G10a, ADR-0053: one view in a
//! slot, the Thread with its sources folded in): a real `Workspace` on a
//! real, indexed temp vault, and the questions answered by the in-app agent
//! over a scripted model ([`Stub`]), the model of a valid `llm.toml`.
//! Nothing here talks to a network.
//!
//! Each test owns a current-thread tokio runtime and drives it between
//! GPUI's `run_until_parked` (`start_tests::drive`): the ask jobs, the
//! flushes and the free-path lookups run there.
#![cfg(test)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext as _, Entity, TestAppContext};
use kimun_core::nfs::VaultPath;
use kimun_notes::agent::citations;
use kimun_notes::agent::llm::{
    ChatMessage, LlmClient, LlmError, ModelReply, ModelToolCall, ToolSpec, Usage,
};
use kimun_notes::agent::prompt::FALLBACK_OPENING;
use kimun_notes::agent::proposal::Proposal;
use kimun_notes::agent::tools::{PROPOSE_TOOL, READ_TOOL};
use kimun_notes::ask::actions::{GroupState, ItemState};
use kimun_notes::ask::diff::DiffLine;
use kimun_notes::ask::{TurnStatus, save};
use kimun_notes::keys::leader::LeaderAction;
use kimun_notes::logic::layout::{Panel, Side};
use kimun_notes::logic::layout_tree::Leaf;
use kimun_notes::logic::leader_route::LeaderRoute;
use kimun_notes::logic::message::{AppMessage, AskData, FileOp};
use kimun_notes::logic::nav::DrawerView;
use tokio::runtime::Runtime;

use super::ask::{
    APPLYING, ASK_ID, AskThen, AskView, BACK_ID, CLEARED, COMPOSER_ID, COMPOSER_PLACEHOLDER,
    COMPOSER_TITLE, COPIED, COPY_ANSWER, COPY_SELECTION, EMPTY_ID, EMPTY_INGEST_ID, EMPTY_INTRO,
    EMPTY_LINT_ID, LineKind, ListMarker, NEW_ID, NO_PROVIDER, RunStyle, SEND_ID, SOURCES_PART_ID,
    THINKING, TURNS_ID, answer_item_id, answer_label, answer_line_id, answer_lines, apply_label,
    card_append_id, card_confirm_id, card_delete_hint_id, card_detail_id, card_diff_id,
    card_dismiss_id, card_duplicate_id, card_hidden_id, card_id, card_key_id, card_mark_id,
    card_row_id, card_switch_id, card_undo_id, card_undo_note_id, footer_copy_id,
    footer_regenerate_id, footer_save_id, footer_save_wiki_id, retry_id, sources_toggle_id,
    turn_answer_id, turn_coverage_id, turn_element_id, turn_question_id, turn_status_id,
    turn_usage_id,
};
use super::ask_sources::READER_ID;
use super::files::row_id;
use super::modal::ModalKind;
use super::palette::PaletteRun;
use super::start_tests::{Started, drive, open_started, runtime, send, vault_start};
use super::tests::close;
use super::tree_view::{move_button_id, slot_menu_row_id};
use super::view_menu::{INGEST_ITEM, LEAVE_ZOOM_ITEM, LINT_ITEM, SlotMenuEntry, ZOOM_ITEM};
use super::{rail_cell_id, slot_id};
use crate::startup::FirstNote;
use crate::test_vault::{TestVault, test_vault};
use kimun_core::system::SystemPath;

/// The zoom chord with the default Linux/Windows keymap.
pub(super) const ZOOM: &str = "alt-m";

/// The answer the stub gives when no reply is queued.
const ANSWER: &str = "**Alpha** says hi [1].";

pub(super) const NOTES: &[(&str, &str)] = &[("a.md", "alpha"), ("b.md", "beta")];

fn path(p: &str) -> VaultPath {
    VaultPath::new(p)
}

// ---- A scripted model -----------------------------------------------------------

type Asked = Vec<(String, Vec<(String, String)>)>;

/// What the model reads before it answers: a note, or one section of it.
pub(super) type Read = (String, Option<String>);

/// One answer of the model: its text and what it reads first, or a failure.
pub(super) type Reply = Result<(String, Vec<Read>), String>;

/// A model for the Thread's in-app agent. Each question (a run's first
/// call) takes the next queued reply (else [`ANSWER`] after reading `a.md`):
/// it reads the notes the reply names, proposes what is queued when it may,
/// then answers. Records what was asked, whether it could propose, and
/// whether a lint report came with the question.
pub(super) struct Stub {
    replies: Mutex<VecDeque<Reply>>,
    /// The reply when none is queued.
    default: (String, Vec<Read>),
    asked: Mutex<Asked>,
    /// The proposals of the next answers that may propose, one entry for
    /// each.
    proposals: Mutex<VecDeque<Vec<Proposal>>>,
    /// The `propose_action` tool was offered, for each question.
    flags: Mutex<Vec<bool>>,
    /// Whether each question came with a lint report.
    lints: Mutex<Vec<bool>>,
    /// The text of the answer under way: every later call of the run
    /// answers with it.
    current: Mutex<String>,
}

impl Default for Stub {
    fn default() -> Self {
        Self {
            replies: Mutex::default(),
            default: (ANSWER.to_string(), vec![read("a.md")]),
            asked: Mutex::default(),
            proposals: Mutex::default(),
            flags: Mutex::default(),
            lints: Mutex::default(),
            current: Mutex::new(ANSWER.to_string()),
        }
    }
}

/// A read of the whole note `p`.
pub(super) fn read(p: &str) -> Read {
    (p.to_string(), None)
}

impl Stub {
    pub(super) fn with(replies: Vec<Result<&str, &str>>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(
                replies
                    .into_iter()
                    .map(|r| {
                        r.map(|text| (text.to_string(), vec![read("a.md")]))
                            .map_err(str::to_string)
                    })
                    .collect(),
            ),
            ..Self::default()
        })
    }

    /// A model that answers from `replies`, else with `default`.
    pub(super) fn scripted(replies: Vec<Reply>, default: (String, Vec<Read>)) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into()),
            current: Mutex::new(default.0.clone()),
            default,
            ..Self::default()
        })
    }

    /// A model whose answers each propose `proposals`.
    fn proposing(proposals: Vec<Proposal>) -> Arc<Self> {
        let stub = Self::default();
        stub.proposals.lock().unwrap().push_back(proposals);
        Arc::new(stub)
    }

    fn flags(&self) -> Vec<bool> {
        self.flags.lock().unwrap().clone()
    }

    fn lints(&self) -> Vec<bool> {
        self.lints.lock().unwrap().clone()
    }

    pub(super) fn asked(&self) -> Asked {
        self.asked.lock().unwrap().clone()
    }
}

/// `p` as the arguments of a `propose_action` call.
fn proposal_args(p: &Proposal) -> serde_json::Value {
    serde_json::to_value(p).expect("a proposal serializes")
}

#[async_trait::async_trait]
impl LlmClient for Stub {
    async fn chat(
        &self,
        system: &str,
        messages: &[ChatMessage],
        tools: &[ToolSpec],
    ) -> Result<(ModelReply, Usage), LlmError> {
        let question = match messages.last() {
            Some(ChatMessage::User(text)) if !system.starts_with(FALLBACK_OPENING) => {
                text.rsplit_once("Question: ").map(|(_, q)| q.to_string())
            }
            _ => None,
        };
        let Some(question) = question else {
            // A later call of the run: the answer under way.
            let text = self.current.lock().unwrap().clone();
            return Ok((ModelReply::Text(text), Usage::default()));
        };
        let history = messages[..messages.len() - 1]
            .chunks(2)
            .filter_map(|pair| match pair {
                [ChatMessage::User(q), ChatMessage::Assistant { text, .. }] => {
                    Some((q.clone(), text.clone()))
                }
                _ => None,
            })
            .collect();
        self.asked.lock().unwrap().push((question, history));
        let may_propose = tools.iter().any(|t| t.name == PROPOSE_TOOL);
        self.flags.lock().unwrap().push(may_propose);
        self.lints
            .lock()
            .unwrap()
            .push(system.contains("Notes checked:"));
        let reply = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(self.default.clone()));
        let (text, reads) = reply.map_err(LlmError::Protocol)?;
        *self.current.lock().unwrap() = text.clone();
        let mut calls: Vec<ModelToolCall> = reads
            .iter()
            .enumerate()
            .map(|(i, (path, section))| {
                let args = match section {
                    Some(section) => serde_json::json!({"path": path, "section": section}),
                    None => serde_json::json!({"path": path}),
                };
                ModelToolCall::new(format!("read{i}"), READ_TOOL, args)
            })
            .collect();
        if may_propose && let Some(proposals) = self.proposals.lock().unwrap().pop_front() {
            calls.extend(proposals.iter().enumerate().map(|(i, p)| {
                ModelToolCall::new(format!("propose{i}"), PROPOSE_TOOL, proposal_args(p))
            }));
        }
        if calls.is_empty() {
            return Ok((ModelReply::Text(text), Usage::default()));
        }
        Ok((
            ModelReply::Calls {
                text: String::new(),
                calls,
            },
            Usage::default(),
        ))
    }
}

// ---- Helpers -------------------------------------------------------------------

/// A vault holding [`NOTES`], started on `a.md`, indexed; the Thread asks
/// `stub`, the model of a valid `llm.toml`.
pub(super) fn ready(
    cx: &mut TestAppContext,
    rt: &Runtime,
    stub: Arc<Stub>,
) -> (TestVault, Started) {
    ready_with(cx, rt, stub, false)
}

/// [`ready`], the vault declaring a wiki first when `wiki`.
pub(super) fn ready_with(
    cx: &mut TestAppContext,
    rt: &Runtime,
    stub: Arc<Stub>,
    wiki: bool,
) -> (TestVault, Started) {
    let v = rt.block_on(test_vault(NOTES, &[]));
    if wiki {
        rt.block_on(v.vault.wiki_init(kimun_core::WikiInitOptions::default()))
            .unwrap();
    }
    let started = open_started(
        cx,
        vault_start(&v, FirstNote::Note(path("a.md"))),
        v.settings.clone(),
    );
    drive(rt, cx, |cx| {
        started.text(cx) == "alpha" && !started.indexing(cx)
    });
    use_agent(&started, &v, stub, cx);
    assert!(has_engine(&started, cx));
    // Wide: the sources sit beside the Thread (narrow drills into them).
    cx.simulate_window_resize(
        started.handle,
        gpui_kit::size(gpui_kit::px(5000.), gpui_kit::px(1000.)),
    );
    (v, started)
}

/// Point the app at a valid `llm.toml` in a temp dir kept for the test, and
/// make `stub` the model of its agent. The dir sits under the swept test root
/// of `kimun_notes::test_tmp`, so a later run removes it.
pub(super) fn use_agent(s: &Started, v: &TestVault, stub: Arc<Stub>, cx: &mut TestAppContext) {
    let dir = tempfile::TempDir::new_in(kimun_notes::test_tmp::root())
        .unwrap()
        .keep();
    let file = SystemPath::try_absolute(dir.join("llm.toml")).unwrap();
    std::fs::write(file.as_path(), VALID_LLM).unwrap();
    v.settings.write().unwrap().llm_path = Some(file);
    let engine = kimun_notes::ask::engine::AskEngine::with_llm(v.vault.clone(), stub);
    s.workspace.update(cx, |w, cx| {
        w.ask_test_engine = Some(engine);
        w.refresh_ask(cx);
    });
    cx.run_until_parked();
}

/// Write `text` to the app's `llm.toml`, or remove it with `None`, and let
/// the window read it again (as a route into Ask does).
pub(super) fn set_llm(s: &Started, text: Option<&str>, cx: &mut TestAppContext) {
    let file = cx.read(|cx| {
        s.workspace
            .read(cx)
            .settings
            .as_ref()
            .and_then(|settings| settings.read().unwrap().llm_path.clone())
            .expect("the app has an llm.toml path")
    });
    match text {
        Some(text) => std::fs::write(file.as_path(), text).unwrap(),
        None => {
            let _ = std::fs::remove_file(file.as_path());
        }
    }
    s.workspace.update(cx, |w, cx| w.refresh_ask(cx));
    cx.run_until_parked();
}

/// The AI provider goes away: `llm.toml` is removed and read again.
pub(super) fn lose_ask(s: &Started, cx: &mut TestAppContext) {
    set_llm(s, None, cx);
}

/// The AI provider comes back: a valid `llm.toml`, read again.
pub(super) fn regain_ask(s: &Started, cx: &mut TestAppContext) {
    set_llm(s, Some(VALID_LLM), cx);
}

/// A valid `llm.toml`: a local OpenAI-compatible model, which needs no key.
const VALID_LLM: &str =
    "provider = \"openai\"\nmodel = \"test-model\"\nbase_url = \"http://localhost:0\"\n";
/// A `llm.toml` that cannot be used: an unknown provider.
const BROKEN_LLM: &str = "provider = \"x\"\nmodel = \"m\"\n";

/// Point the app's `llm.toml` (`AppSettings::llm_path`) at a file in a new
/// temp dir, holding `text` when there is some. The dir lives as long as
/// the returned value.
fn use_llm_toml(v: &TestVault, text: Option<&str>) -> (tempfile::TempDir, SystemPath) {
    let dir = tempfile::TempDir::new().unwrap();
    let path = SystemPath::try_absolute(dir.path().join("llm.toml")).unwrap();
    if let Some(text) = text {
        std::fs::write(path.as_path(), text).unwrap();
    }
    v.settings.write().unwrap().llm_path = Some(path.clone());
    (dir, path)
}

/// The error a broken `llm.toml` at `path` gives: the reason Ask shows.
fn llm_error(path: &SystemPath) -> &'static str {
    let text = kimun_notes::agent::config::load_settings_at(path)
        .expect_err("the file is broken")
        .to_string();
    Box::leak(text.into_boxed_str())
}

pub(super) fn view(s: &Started, cx: &TestAppContext) -> Entity<AskView> {
    cx.read(|cx| {
        s.workspace
            .read(cx)
            .ask
            .clone()
            .expect("the Thread is built")
    })
}

/// Whether the turn `id`'s answer is drawn (made when it landed).
pub(super) fn drawn(s: &Started, id: u64, cx: &TestAppContext) -> bool {
    let view = view(s, cx);
    cx.read(|cx| view.read(cx).has_drawn_answer(id))
}

fn has_engine(s: &Started, cx: &TestAppContext) -> bool {
    let view = view(s, cx);
    cx.read(|cx| view.read(cx).has_engine())
}

pub(super) fn shown(s: &Started, cx: &TestAppContext) -> bool {
    cx.read(|cx| s.workspace.read(cx).ask_shown())
}

/// The turns: question, and the answer, `…` while pending, or the error.
pub(super) fn turns(s: &Started, cx: &TestAppContext) -> Vec<(String, String)> {
    let view = view(s, cx);
    cx.read(|cx| {
        view.read(cx)
            .thread()
            .turns()
            .iter()
            .map(|t| {
                let state = match &t.status {
                    TurnStatus::Done => t.answer.clone(),
                    TurnStatus::Error(e) => format!("error: {e}"),
                    TurnStatus::AwaitingApproval => "estimate".to_string(),
                    _ => "…".to_string(),
                };
                (t.question.clone(), state)
            })
            .collect()
    })
}

pub(super) fn selected(s: &Started, cx: &TestAppContext) -> Option<String> {
    let view = view(s, cx);
    cx.read(|cx| {
        view.read(cx)
            .thread()
            .selected()
            .map(|t| t.question.clone())
    })
}

pub(super) fn turn_ids(s: &Started, cx: &TestAppContext) -> Vec<u64> {
    let view = view(s, cx);
    cx.read(|cx| {
        view.read(cx)
            .thread()
            .turns()
            .iter()
            .map(|t| t.id)
            .collect()
    })
}

/// The newest turn's id.
pub(super) fn last_turn(s: &Started, cx: &TestAppContext) -> u64 {
    *turn_ids(s, cx).last().unwrap()
}

pub(super) fn pending(s: &Started, cx: &TestAppContext) -> bool {
    turns(s, cx).iter().any(|(_, state)| state == "…")
}

pub(super) fn press(s: &Started, key: &str, cx: &mut TestAppContext) {
    cx.update_window(s.handle, |_, window, cx| window.press(key, cx))
        .unwrap();
    cx.run_until_parked();
}

pub(super) fn type_in(s: &Started, text: &str, cx: &mut TestAppContext) {
    cx.update_window(s.handle, |_, window, cx| window.input(text, cx))
        .unwrap();
    cx.run_until_parked();
}

pub(super) fn click(s: &Started, id: impl Into<gpui_kit::SharedString>, cx: &mut TestAppContext) {
    let id = id.into();
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx)
    })
    .unwrap();
    cx.run_until_parked();
}

/// The Ask slot's menu items and whether each is enabled.
fn menu_items(s: &Started, cx: &mut TestAppContext) -> Vec<(String, bool)> {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        let ws = s.workspace.read(cx);
        let slot = ws
            .layout
            .view_slot(&DrawerView::Ask)
            .expect("ASK is placed");
        ws.slot_menu_entries(slot, DrawerView::Ask, cx)
            .into_iter()
            .filter_map(|entry| match entry {
                SlotMenuEntry::Item(item) => Some((item.label.to_string(), item.enabled)),
                SlotMenuEntry::Separator => None,
            })
            .collect()
    })
    .unwrap()
}

/// Whether the Ask slot's menu has an item `label`.
fn has_item(s: &Started, label: &str, cx: &mut TestAppContext) -> bool {
    menu_items(s, cx).iter().any(|(l, _)| l == label)
}

/// Whether the Ask slot's menu item `label` is present and disabled.
fn item_disabled(s: &Started, label: &str, cx: &mut TestAppContext) -> bool {
    menu_items(s, cx).iter().any(|(l, on)| l == label && !on)
}

/// Pick the Ask slot's menu item `label`, as the popup's click does.
fn pick(s: &Started, label: &str, cx: &mut TestAppContext) {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        s.workspace.update(cx, |ws, cx| {
            let slot = ws
                .layout
                .view_slot(&DrawerView::Ask)
                .expect("ASK is placed");
            let run = ws
                .slot_menu_entries(slot, DrawerView::Ask, cx)
                .into_iter()
                .find_map(|entry| match entry {
                    SlotMenuEntry::Item(item) if item.label == label => Some(item.run),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no menu item {label}"));
            run(ws, slot, window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
}

/// The element `id` of the last frame. The composer is a textarea, whose
/// frame takes the id of its state, not [`COMPOSER_ID`] (the kit's
/// `Textarea` sets only an accessibility id): it is found by its accessible
/// name.
pub(super) fn find_el(
    window: &gpui_kit::Window,
    id: impl Into<gpui_kit::SharedString>,
) -> Option<gpui_kit::test::ElementSnapshot> {
    use gpui_kit::test::TestQueryExt as _;
    let id = id.into();
    if id == COMPOSER_ID {
        window.try_find_by_label(COMPOSER_TITLE)
    } else {
        window.try_find(id)
    }
}

/// The accessible name of the element `id` in a fresh frame, if drawn.
pub(super) fn label(
    s: &Started,
    id: impl Into<gpui_kit::SharedString>,
    cx: &mut TestAppContext,
) -> Option<String> {
    let id = id.into();
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        find_el(window, id)
            .filter(|e| e.visible())
            .and_then(|e| e.label().map(str::to_string))
    })
    .unwrap()
}

/// The placeholder of the element `id` in a fresh frame, if drawn.
fn placeholder(
    s: &Started,
    id: impl Into<gpui_kit::SharedString>,
    cx: &mut TestAppContext,
) -> Option<String> {
    let id = id.into();
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        find_el(window, id).and_then(|e| e.placeholder().map(str::to_string))
    })
    .unwrap()
}

pub(super) fn focused(s: &Started, id: &'static str, cx: &mut TestAppContext) -> bool {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        find_el(window, id).expect(id).focused() == Some(true)
    })
    .unwrap()
}

pub(super) fn open_note(s: &Started, cx: &TestAppContext) -> Option<VaultPath> {
    cx.read(|cx| {
        s.workspace
            .read(cx)
            .active_state()
            .notes
            .as_ref()?
            .note
            .clone()
    })
}

fn disk(rt: &Runtime, v: &TestVault, p: &VaultPath) -> String {
    rt.block_on(v.vault.get_note_text(p)).unwrap()
}

/// F6, then `question` and Enter; driven until it is answered.
pub(super) fn ask(s: &Started, rt: &Runtime, question: &str, cx: &mut TestAppContext) {
    if !shown(s, cx) {
        press(s, "f6", cx);
        drive(rt, cx, |cx| shown(s, cx));
    }
    type_in(s, question, cx);
    press(s, "enter", cx);
    drive(rt, cx, |cx| !pending(s, cx));
}

pub(super) fn leader(s: &Started, action: LeaderAction, cx: &mut TestAppContext) {
    send(s, AppMessage::ExecuteLeaderAction(action), cx);
    cx.run_until_parked();
}

/// The views the slots of `side` show.
fn slot_views(s: &Started, side: Side, cx: &TestAppContext) -> Vec<DrawerView> {
    cx.read(|cx| s.workspace.read(cx).shown_on(side))
}

/// Whether the element `id` is drawn in a fresh frame.
pub(super) fn drawn_el(
    s: &Started,
    id: impl Into<gpui_kit::ElementId>,
    cx: &mut TestAppContext,
) -> bool {
    let id = id.into();
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some_and(|e| e.visible())
    })
    .unwrap()
}

/// Where the element `id` is laid out in a fresh frame.
pub(super) fn bounds(
    s: &Started,
    id: impl Into<gpui_kit::ElementId>,
    cx: &mut TestAppContext,
) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let id = id.into();
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.find(id).bounds()
    })
    .unwrap()
}

pub(super) fn zoomed(s: &Started, cx: &TestAppContext) -> Option<Leaf> {
    cx.read(|cx| s.workspace.read(cx).layout.zoomed())
}

/// ASK's slot (it is placed).
pub(super) fn ask_slot(s: &Started, cx: &TestAppContext) -> Leaf {
    cx.read(|cx| {
        Leaf::Slot(
            s.workspace
                .read(cx)
                .layout
                .view_slot(&DrawerView::Ask)
                .expect("ASK is placed"),
        )
    })
}

// ---- The answer's lines (no window) ----------------------------------------------

/// A dash item becomes a bullet; the citation range moves back by the cut.
#[test]
fn a_dash_item_becomes_a_bullet_with_its_ranges_moved() {
    let lines = answer_lines("- In March [4].");
    assert_eq!(lines[0].text.as_ref(), "In March [4].");
    assert_eq!(lines[0].list, Some((ListMarker::Bullet('-'), 0)));
    assert_eq!(lines[0].citations, [(9..12, 4)]);
}

/// A numbered item keeps its number text, and nesting sets the depth.
#[test]
fn a_nested_numbered_item_keeps_its_number_and_depth() {
    // A blank line first: right under `one`, `2. two` would be more of its
    // text (only a list starting at 1 interrupts a paragraph).
    let lines = answer_lines("1. one\n\n   2. two");
    assert_eq!(lines[2].list, Some((ListMarker::Number("2.".into()), 1)));
}

/// Emphasis at the start of a line is not a list marker.
#[test]
fn emphasis_at_line_start_is_not_a_bullet() {
    let lines = answer_lines("*really* good");
    assert_eq!(lines[0].list, None);
}

/// Runs and citations move back with the cut prefix.
#[test]
fn a_list_item_shifts_its_runs_and_citations() {
    let lines = answer_lines("- **bold** [2]");
    assert_eq!(lines[0].text.as_ref(), "bold [2]");
    assert_eq!(lines[0].runs[0].0, 0..4);
    assert!(lines[0].runs[0].1.bold);
    assert_eq!(lines[0].citations, [(5..8, 2)]);
}

/// Code and quote lines are never list items.
#[test]
fn code_and_quote_lines_starting_with_a_dash_are_not_items() {
    let lines = answer_lines("```\n- code\n```\n> - quoted");
    assert_eq!(lines[1].kind, LineKind::Code);
    assert_eq!(lines[1].list, None);
    let quote = lines.iter().find(|l| l.kind == LineKind::Quote).unwrap();
    assert_eq!(quote.list, None);
}

/// Numbered and nested items keep their markers in the accessible label.
#[test]
fn the_answer_label_keeps_list_markers() {
    let label = answer_label(&answer_lines("1. one\n  - two"));
    assert_eq!(label.as_ref(), "1. one\n  - two");
    let label = answer_label(&answer_lines("* star\n\t+ plus"));
    assert_eq!(label.as_ref(), "* star\n\t+ plus", "markers as written");
}

/// A nested item's text starts one step right of its parent's.
#[gpui_kit::test]
fn a_nested_list_item_indents_its_text(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(vec![Ok("- one\n  - two\n\nSee [1].")]));
    ask(&started, &rt, "why?", cx);
    let turn = turn_ids(&started, cx)[0];
    let row = bounds(&started, answer_line_id(turn, 0), cx);
    let first = bounds(&started, answer_item_id(turn, 0), cx);
    let second = bounds(&started, answer_item_id(turn, 1), cx);
    assert!(first.left() > row.left(), "text right of the marker");
    assert!(second.left() > first.left(), "{second:?} vs {first:?}");
}

/// Bold, italic and struck runs lose their sigils; inline code stays as it
/// is (never a citation); `[n]` is a citation; code, heading and quote
/// lines are verbatim in their role.
#[test]
fn an_answer_is_drawn_from_the_editors_markdown_model() {
    let lines = answer_lines(
        "A **bold** and *it* ~~x~~ `[2]` see [1].\n\n# Head [3]\n> quoted\n```\nlet **a** = 1;\n```",
    );
    let first = &lines[0];
    assert_eq!(first.kind, LineKind::Normal);
    assert_eq!(first.text.as_ref(), "A bold and it x `[2]` see [1].");
    let at = |needle: &str| {
        let start = first.text.find(needle).unwrap();
        start..start + needle.len()
    };
    let style_of = |range: std::ops::Range<usize>| {
        first
            .runs
            .iter()
            .find(|(r, _)| *r == range)
            .map(|(_, s)| *s)
    };
    assert_eq!(
        style_of(at("bold")),
        Some(RunStyle {
            bold: true,
            ..RunStyle::default()
        })
    );
    assert!(style_of(at("it")).is_some_and(|s| s.italic));
    assert!(style_of(at("x")).is_some_and(|s| s.strike));
    assert_eq!(
        style_of(at("`[2]`")),
        Some(RunStyle {
            code: true,
            ..RunStyle::default()
        }),
        "inline code is verbatim and never a citation"
    );
    assert_eq!(
        style_of(at("[1]")),
        Some(RunStyle {
            citation: true,
            ..RunStyle::default()
        })
    );
    assert_eq!(lines[1].text.as_ref(), "");
    assert_eq!(
        (lines[2].kind, lines[2].text.as_ref()),
        (LineKind::Heading, "# Head [3]")
    );
    assert_eq!(
        (lines[3].kind, lines[3].text.as_ref()),
        (LineKind::Quote, "> quoted")
    );
    assert_eq!(
        (lines[5].kind, lines[5].text.as_ref()),
        (LineKind::Code, "let **a** = 1;")
    );
    assert!(lines[5].runs.is_empty());
}

// ---- Asking --------------------------------------------------------------------

/// F6 shows the Thread with the composer focused; Enter asks; the pending
/// turn says `Thinking…`; the answer lands and is drawn; the next question
/// carries the first exchange as history.
#[gpui_kit::test]
fn a_question_is_asked_and_its_answer_drawn(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, started) = ready(cx, &rt, stub.clone());
    press(&started, "f6", cx);
    drive(&rt, cx, |cx| shown(&started, cx));
    assert!(
        focused(&started, COMPOSER_ID, cx),
        "the composer has the keyboard"
    );
    assert_eq!(
        label(&started, COMPOSER_ID, cx).as_deref(),
        Some(COMPOSER_TITLE)
    );
    assert_eq!(
        placeholder(&started, COMPOSER_ID, cx).as_deref(),
        Some(COMPOSER_PLACEHOLDER)
    );

    type_in(&started, "why?", cx);
    press(&started, "enter", cx);
    let id = turn_ids(&started, cx)[0];
    assert_eq!(turns(&started, cx), [("why?".to_string(), "…".to_string())]);
    assert_eq!(
        label(&started, turn_status_id(id), cx).as_deref(),
        Some(THINKING)
    );
    assert_eq!(
        {
            let view = view(&started, cx);
            cx.read(|cx| view.read(cx).composer_text(cx))
        },
        "",
        "the composer is emptied"
    );
    drive(&rt, cx, |cx| !pending(&started, cx));
    assert_eq!(
        turns(&started, cx),
        [("why?".to_string(), ANSWER.to_string())]
    );
    assert_eq!(
        label(&started, turn_answer_id(id), cx).as_deref(),
        Some("Alpha says hi [1].")
    );
    assert_eq!(stub.asked(), [("why?".to_string(), Vec::new())]);

    type_in(&started, "and then?", cx);
    click(&started, SEND_ID, cx);
    drive(&rt, cx, |cx| {
        !pending(&started, cx) && turns(&started, cx).len() == 2
    });
    assert_eq!(
        stub.asked()[1],
        (
            "and then?".to_string(),
            vec![("why?".to_string(), citations::strip(ANSWER))]
        )
    );
    assert_eq!(selected(&started, cx).as_deref(), Some("and then?"));
}

/// A blank question asks nothing; without an AI provider nothing is asked
/// either, and no turn is left thinking.
#[gpui_kit::test]
fn a_blank_question_or_no_provider_asks_nothing(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, started) = ready(cx, &rt, stub.clone());
    press(&started, "f6", cx);
    drive(&rt, cx, |cx| shown(&started, cx));
    type_in(&started, "   ", cx);
    press(&started, "enter", cx);
    assert!(turns(&started, cx).is_empty());

    lose_ask(&started, cx);
    assert!(!has_engine(&started, cx));
    let view = view(&started, cx);
    cx.update_window(started.handle, |_, window, cx| {
        view.update(cx, |view, cx| {
            view.composer
                .update(cx, |c, cx| c.set_value("why?", window, cx))
        })
    })
    .unwrap();
    press(&started, "enter", cx);
    click(&started, SEND_ID, cx);
    assert!(turns(&started, cx).is_empty());
    assert!(stub.asked().is_empty());
}

/// An answer for a turn the thread no longer waits on changes nothing: an
/// unknown id, a turn already answered, a turn cleared by New.
#[gpui_kit::test]
fn a_stale_answer_is_dropped(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    let id = turn_ids(&started, cx)[0];
    let stale = |turn_id: u64| {
        AppMessage::Ask(AskData::AnswerReady {
            turn_id,
            result: Ok(("stale".to_string(), Vec::new())),
            actions: None,
            review: Vec::new(),
            usage: None,
            coverage: None,
        })
    };
    send(&started, stale(id + 99), cx);
    send(&started, stale(id), cx);
    cx.run_until_parked();
    assert_eq!(
        turns(&started, cx),
        [("why?".to_string(), ANSWER.to_string())]
    );
    // A stale answer is never drawn; the accepted one still shows.
    assert!(!drawn(&started, id + 99, cx));
    assert_eq!(
        label(&started, turn_answer_id(id), cx).as_deref(),
        Some("Alpha says hi [1].")
    );
    leader(&started, LeaderAction::AskNew, cx);
    assert!(turns(&started, cx).is_empty());
    assert!(!drawn(&started, id, cx), "New drops the drawn answers");
    send(&started, stale(id), cx);
    cx.run_until_parked();
    assert!(turns(&started, cx).is_empty());
    assert!(!drawn(&started, id, cx));
}

/// A failed answer shows "✗ …" and Regenerate (r on the turns) asks the
/// same question again.
#[gpui_kit::test]
fn a_failure_shows_and_regenerate_retries(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(vec![Err("the model is asleep")]);
    let (_v, started) = ready(cx, &rt, stub.clone());
    ask(&started, &rt, "why?", cx);
    let id = turn_ids(&started, cx)[0];
    assert_eq!(
        turns(&started, cx),
        [("why?".to_string(), "error: the model is asleep".to_string())]
    );
    assert_eq!(
        label(&started, turn_status_id(id), cx).as_deref(),
        Some("the model is asleep")
    );
    assert!(label(&started, retry_id(id), cx).is_some());
    // Escape: the turn list; r regenerates.
    press(&started, "escape", cx);
    assert!(focused(&started, TURNS_ID, cx));
    press(&started, "r", cx);
    drive(&rt, cx, |cx| !pending(&started, cx));
    assert_eq!(
        turns(&started, cx),
        [("why?".to_string(), ANSWER.to_string())]
    );
    assert_eq!(stub.asked().len(), 2);
    assert_eq!(stub.asked()[1].0, "why?");
}

/// A failed turn has a Retry button that asks the same question again.
#[gpui_kit::test]
fn a_failed_turn_has_a_retry_button(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(vec![Err("the model is asleep")]);
    let (_v, started) = ready(cx, &rt, stub.clone());
    ask(&started, &rt, "why?", cx);
    let id = turn_ids(&started, cx)[0];
    assert_eq!(
        label(&started, turn_status_id(id), cx).as_deref(),
        Some("the model is asleep")
    );
    click(&started, retry_id(id), cx);
    drive(&rt, cx, |cx| !pending(&started, cx));
    assert_eq!(
        turns(&started, cx),
        [("why?".to_string(), ANSWER.to_string())]
    );
    assert_eq!(stub.asked().len(), 2);
}

/// Retry follows the Regenerate rule: it is off without an AI provider.
#[gpui_kit::test]
fn retry_is_disabled_without_a_provider(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(vec![Err("the model is asleep")]);
    let (_v, started) = ready(cx, &rt, stub);
    ask(&started, &rt, "why?", cx);
    let id = turn_ids(&started, cx)[0];
    cx.update_window(started.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_ne!(window.find(retry_id(id)).disabled(), Some(true));
    })
    .unwrap();
    lose_ask(&started, cx);
    cx.update_window(started.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(retry_id(id)).disabled(), Some(true));
    })
    .unwrap();
}

/// An empty thread says what Ask does and offers Ingest; Lint only in a wiki.
#[gpui_kit::test]
fn an_empty_thread_explains_ask_and_offers_ingest(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = ready(cx, &rt, Stub::with(Vec::new()));
    open_view(&s, &rt, cx);
    assert_eq!(label(&s, EMPTY_ID, cx).as_deref(), Some(EMPTY_INTRO));
    assert!(label(&s, EMPTY_INGEST_ID, cx).is_some());
    assert!(label(&s, EMPTY_LINT_ID, cx).is_none());
}

#[gpui_kit::test]
fn an_empty_thread_in_a_wiki_offers_lint(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = ready_with(cx, &rt, Stub::with(Vec::new()), true);
    open_view(&s, &rt, cx);
    assert!(label(&s, EMPTY_INGEST_ID, cx).is_some());
    assert!(label(&s, EMPTY_LINT_ID, cx).is_some());
}

/// The empty Lint button starts a Lint turn.
#[gpui_kit::test]
fn the_empty_lint_button_starts_a_lint_turn(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, s) = ready_with(cx, &rt, stub.clone(), true);
    open_view(&s, &rt, cx);
    click(&s, EMPTY_LINT_ID, cx);
    drive(&rt, cx, |cx| !turns(&s, cx).is_empty() && !pending(&s, cx));
    assert_eq!(stub.lints(), [true]);
}

#[gpui_kit::test]
fn an_empty_thread_without_a_provider_says_how_to_get_one(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = ready(cx, &rt, Stub::with(Vec::new()));
    open_view(&s, &rt, cx);
    // No AI provider: Ask needs one.
    lose_ask(&s, cx);
    assert_eq!(label(&s, EMPTY_ID, cx).as_deref(), Some(NO_PROVIDER));
    assert!(NO_PROVIDER.contains("Preferences, AI provider"));
    assert!(!NO_PROVIDER.contains("server"));
    assert!(label(&s, EMPTY_INGEST_ID, cx).is_none());
    assert_eq!(
        placeholder(&s, COMPOSER_ID, cx).as_deref(),
        Some(NO_PROVIDER)
    );
}

/// A broken `llm.toml`: the empty thread and the composer show its error,
/// not the provider text.
#[gpui_kit::test]
fn an_empty_thread_with_a_broken_llm_toml_shows_its_error(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, s) = ready(cx, &rt, Stub::with(Vec::new()));
    open_view(&s, &rt, cx);
    set_llm(&s, Some(BROKEN_LLM), cx);
    let llm = v.settings.read().unwrap().llm_path.clone().unwrap();
    let broken = llm_error(&llm);
    assert_eq!(label(&s, EMPTY_ID, cx).as_deref(), Some(broken));
    assert_eq!(placeholder(&s, COMPOSER_ID, cx).as_deref(), Some(broken));
}

/// Regenerate on an older turn rewinds it and asks its question again, with
/// the history before it; the newer turn stays.
#[gpui_kit::test]
fn regenerate_rewinds_and_asks_again(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(vec![Ok("one [1]"), Ok("two [1]"), Ok("one again [1]")]);
    let (_v, started) = ready(cx, &rt, stub.clone());
    ask(&started, &rt, "first", cx);
    ask(&started, &rt, "second", cx);
    // The composer is empty: Up selects the older turn.
    press(&started, "up", cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("first"));
    let first = turn_ids(&started, cx)[0];
    assert_eq!(
        label(&started, turn_answer_id(first), cx).as_deref(),
        Some("one [1]")
    );
    click(&started, footer_regenerate_id(first), cx);
    assert_eq!(turns(&started, cx)[0].1, "…");
    assert!(!drawn(&started, first, cx), "the rewound answer is dropped");
    drive(&rt, cx, |cx| !pending(&started, cx));
    assert_eq!(
        label(&started, turn_answer_id(first), cx).as_deref(),
        Some("one again [1]"),
        "the new answer is drawn"
    );
    assert_eq!(
        turns(&started, cx),
        [
            ("first".to_string(), "one again [1]".to_string()),
            ("second".to_string(), "two [1]".to_string())
        ]
    );
    assert_eq!(
        stub.asked().last().cloned(),
        Some(("first".to_string(), Vec::new()))
    );
}

/// Up/Down in the empty composer, and Up/Down/k/j on the turn list, move
/// the selected turn.
#[gpui_kit::test]
fn selection_keys_move_the_selected_turn(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    for q in ["one", "two", "three"] {
        ask(&started, &rt, q, cx);
    }
    assert_eq!(selected(&started, cx).as_deref(), Some("three"));
    press(&started, "up", cx);
    press(&started, "up", cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("one"));
    press(&started, "down", cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("two"));
    // With text in it, Up is the composer's.
    type_in(&started, "x", cx);
    press(&started, "up", cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("two"));
    press(&started, "escape", cx);
    assert!(focused(&started, TURNS_ID, cx));
    press(&started, "j", cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("three"));
    press(&started, "k", cx);
    press(&started, "k", cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("one"));
    press(&started, "down", cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("two"));
    // i: back to the composer.
    press(&started, "i", cx);
    assert!(focused(&started, COMPOSER_ID, cx));
    // Escape twice: the turns, then the composer again (ASK keeps the
    // keyboard; the editor beside it is not where Esc goes).
    press(&started, "escape", cx);
    assert!(focused(&started, TURNS_ID, cx));
    press(&started, "escape", cx);
    assert!(focused(&started, COMPOSER_ID, cx));
    let panel = cx.read(|cx| started.workspace.read(cx).focused_panel());
    assert_eq!(panel, Panel::Drawer(Side::Right));
    assert!(shown(&started, cx), "ASK stays shown");
}

/// Losing the AI provider keeps the view readable but disables asking
/// (the composer says so; Send, Regenerate and New are off, with the TUI's
/// reason): the rail entry goes, the view stays in its slot with its
/// turns, and its sources still expand; it coming back enables asking
/// again.
#[gpui_kit::test]
fn ask_loses_capability_keeps_thread_readable_with_asking_disabled(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, started) = ready(cx, &rt, stub.clone());
    ask(&started, &rt, "why?", cx);
    let id = turn_ids(&started, cx)[0];
    lose_ask(&started, cx);
    assert!(!has_engine(&started, cx));
    assert!(shown(&started, cx), "the view stays");
    assert!(!drawn_el(&started, rail_cell_id(DrawerView::Ask), cx));
    assert!(drawn_el(&started, slot_id(DrawerView::Ask), cx));
    // Still readable: the sources expand under the turn.
    click(&started, sources_toggle_id(last_turn(&started, cx)), cx);
    assert!(drawn_el(&started, SOURCES_PART_ID, cx));
    assert_eq!(
        placeholder(&started, COMPOSER_ID, cx).as_deref(),
        Some(NO_PROVIDER)
    );
    assert_eq!(
        label(&started, turn_answer_id(id), cx).as_deref(),
        Some("Alpha says hi [1].")
    );
    let view = view(&started, cx);
    cx.update_window(started.handle, |_, window, cx| {
        view.update(cx, |view, cx| {
            view.composer
                .update(cx, |c, cx| c.set_value("again?", window, cx))
        })
    })
    .unwrap();
    let actions = cx.read(|cx| view.read(cx).actions(cx));
    assert!(!actions.send && !actions.new);
    cx.update_window(started.handle, |_, window, cx| {
        window.render_frame(cx);
        for id in [SEND_ID, NEW_ID] {
            assert_eq!(window.find(id).disabled(), Some(true), "{id}");
        }
        assert_eq!(window.find(footer_regenerate_id(id)).disabled(), Some(true));
        assert_eq!(
            window.find(footer_regenerate_id(id)).description(),
            Some(NO_PROVIDER),
            "Regenerate says why it is off"
        );
        for id in [footer_copy_id(id), footer_save_id(id)] {
            assert_ne!(
                window.find(id.clone()).disabled(),
                Some(true),
                "reading the thread still works: {id}"
            );
        }
    })
    .unwrap();
    // The leader's steps that need the agent say why, in the TUI's words.
    let block = |action: LeaderAction, cx: &mut TestAppContext| {
        cx.read(|cx| {
            let w = started.workspace.read(cx);
            w.route_block(&w.route_of(action), Panel::Editor, cx)
        })
    };
    // The provider went away: Ask needs one.
    assert_eq!(block(LeaderAction::AskNew, cx), Some(NO_PROVIDER));
    assert_eq!(block(LeaderAction::AskRegenerate, cx), Some(NO_PROVIDER));
    assert_eq!(block(LeaderAction::AskFocus, cx), None, "already shown");
    assert_eq!(
        block(LeaderAction::OpenDrawer(DrawerView::Ask), cx),
        None,
        "shown: the leader only gives it the keyboard"
    );
    assert_eq!(block(LeaderAction::AskCopy, cx), None);
    leader(&started, LeaderAction::AskRegenerate, cx);
    assert_eq!(started.flash(cx).as_deref(), Some(NO_PROVIDER));
    assert_eq!(stub.asked().len(), 1);

    regain_ask(&started, cx);
    assert!(has_engine(&started, cx));
    assert_eq!(
        placeholder(&started, COMPOSER_ID, cx).as_deref(),
        Some(COMPOSER_PLACEHOLDER)
    );
    click(&started, SEND_ID, cx);
    drive(&rt, cx, |cx| {
        turns(&started, cx).len() == 2 && !pending(&started, cx)
    });
    assert_eq!(stub.asked()[1].0, "again?");
}

// ---- Beside the editor -------------------------------------------------------------

/// Leader `a a` shows ASK in its slot with the composer focused, and the
/// open note is untouched: still open, its unsaved edit still in the
/// buffer (nothing flushed, nothing let go), still drawn in the editor,
/// and note-scoped routes still act on it.
#[gpui_kit::test]
fn open_note_survives_entering_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    // This test is about the tick (its last step): a one-second one, from here on.
    v.settings.write().unwrap().autosave_interval_secs = 1;
    started.workspace.update(cx, |w, _| {
        let tx = w.tx.clone().expect("the app channel");
        w.active_state_mut()
            .notes
            .as_mut()
            .expect("a vault is open")
            .session
            .restart_autosave(&tx);
    });
    type_in(&started, "X", cx);
    press(&started, "ctrl-shift-b", cx);
    press(&started, "a", cx);
    press(&started, "a", cx);
    drive(&rt, cx, |cx| shown(&started, cx));
    assert!(focused(&started, COMPOSER_ID, cx));
    assert!(open_note(&started, cx).is_some_and(|n| n.is_like(&path("a.md"))));
    assert_eq!(
        started.text(cx),
        "Xalpha",
        "the edit is still in the buffer"
    );
    assert!(
        drawn_el(&started, "editor-panel", cx),
        "the editor stays drawn"
    );
    cx.read(|cx| {
        let w = started.workspace.read(cx);
        assert!(w.can_save());
        assert!(
            w.route_facts()
                .open_note()
                .is_some_and(|n| n.is_like(&path("a.md")))
        );
        assert_ne!(
            w.route_of(LeaderAction::NoteRename),
            LeaderRoute::NoNoteOpen
        );
        assert_eq!(w.focused_panel(), Panel::Drawer(Side::Right));
    });
    // The autosave tick still runs: the edit reaches the disk.
    drive(&rt, cx, |_| disk(&rt, &v, &path("a.md")) == "Xalpha");
}

/// ASK defaults to the right slot: F6 (and the rail) place it there, FILES
/// stays on the left, the editor between them.
#[gpui_kit::test]
fn ask_defaults_to_the_right_slot(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    assert_eq!(
        cx.read(|cx| started
            .workspace
            .read(cx)
            .layout
            .view_slot(&DrawerView::Ask)),
        None
    );
    press(&started, "f6", cx);
    drive(&rt, cx, |cx| shown(&started, cx));
    assert_eq!(slot_views(&started, Side::Right, cx), [DrawerView::Ask]);
    assert_eq!(slot_views(&started, Side::Left, cx), [DrawerView::Files]);
    let ask = bounds(&started, slot_id(DrawerView::Ask), cx);
    let editor = bounds(&started, "editor-panel", cx);
    assert!(ask.left() >= editor.right(), "{ask:?} right of {editor:?}");
}

/// The rail toggles ASK like any view: a click hides it (its placement
/// kept, the editor untouched), a click shows it again in the same slot
/// with its turns. Nothing that opens a note or an attachment takes it
/// down: it never shares the editor's place.
#[gpui_kit::test]
fn ask_toggles_like_any_view_and_never_replaces_the_editor(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    rt.block_on(v.vault.save_attachment(&path("notes.txt"), b"text"))
        .unwrap();
    click(&started, rail_cell_id(DrawerView::Ask), cx);
    assert!(shown(&started, cx));
    assert!(focused(&started, COMPOSER_ID, cx));
    let slot = ask_slot(&started, cx);
    assert_eq!(started.text(cx), "alpha", "the editor keeps its note");
    ask(&started, &rt, "why?", cx);

    // Toggle off: hidden, still placed; the editor is as it was.
    click(&started, rail_cell_id(DrawerView::Ask), cx);
    assert!(!shown(&started, cx));
    assert!(!drawn_el(&started, slot_id(DrawerView::Ask), cx));
    assert_eq!(ask_slot(&started, cx), slot);
    assert!(open_note(&started, cx).is_some_and(|n| n.is_like(&path("a.md"))));
    assert_eq!(started.text(cx), "alpha");
    // Toggle on: the same slot, the turns kept.
    click(&started, rail_cell_id(DrawerView::Ask), cx);
    assert!(shown(&started, cx));
    assert_eq!(ask_slot(&started, cx), slot);
    let id = turn_ids(&started, cx)[0];
    assert_eq!(
        label(&started, turn_answer_id(id), cx).as_deref(),
        Some("Alpha says hi [1].")
    );

    // A note opened from FILES: it opens in the editor, ASK stays. The
    // listing arrives in batches: wait for the row, not for any row.
    drive(&rt, cx, |cx| {
        cx.read(|cx| {
            let files = started.workspace.read(cx).files.clone().unwrap();
            files.read(cx).model().core().is_some_and(|core| {
                core.visible_rows()
                    .into_iter()
                    .any(|r| r.path().is_like(&path("b.md")))
            })
        })
    });
    let row = cx.read(|cx| {
        let files = started.workspace.read(cx).files.clone().unwrap();
        let pane = files.read(cx);
        let core = pane.model().core().expect("a listing");
        core.visible_rows()
            .into_iter()
            .find(|r| r.path().is_like(&path("b.md")))
            .map(|r| row_id(r).to_string())
            .expect("b.md is listed")
    });
    cx.update_window(started.handle, |_, window, cx| {
        window.render_frame(cx);
        window.double_click(row, cx)
    })
    .unwrap();
    drive(&rt, cx, |cx| {
        started.text(cx) == "beta" && !started.indexing(cx)
    });
    assert!(shown(&started, cx));
    assert!(drawn_el(&started, ASK_ID, cx));
    // An open request, and an attachment shown: the same.
    send(&started, AppMessage::open(path("a.md")), cx);
    drive(&rt, cx, |cx| {
        started.text(cx) == "alpha" && !started.indexing(cx)
    });
    assert!(shown(&started, cx));
    send(&started, AppMessage::OpenAttachment(path("notes.txt")), cx);
    drive(&rt, cx, |cx| {
        cx.read(|cx| started.workspace.read(cx).shown_attachment(cx))
            .is_some()
    });
    assert!(shown(&started, cx));
    assert_eq!(turns(&started, cx).len(), 1);
}

/// Escape on the turn list gives the composer the keyboard, and with ASK's
/// slot zoomed it never leaves the zoom (Esc never exits zoom, ADR-0053);
/// nor does Escape on the composer or on the sources list.
#[gpui_kit::test]
fn escape_in_the_turn_list_returns_to_the_composer_and_never_leaves_zoom(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    press(&started, ZOOM, cx);
    assert_eq!(zoomed(&started, cx), Some(ask_slot(&started, cx)));
    press(&started, "escape", cx);
    assert!(focused(&started, TURNS_ID, cx));
    press(&started, "escape", cx);
    assert!(focused(&started, COMPOSER_ID, cx));
    assert_eq!(zoomed(&started, cx), Some(ask_slot(&started, cx)));
    // The sources list's Escape too.
    press(&started, "escape", cx);
    press(&started, "s", cx);
    assert!(focused(&started, "ask-sources-list-rows", cx));
    press(&started, "escape", cx);
    assert!(focused(&started, COMPOSER_ID, cx));
    assert_eq!(zoomed(&started, cx), Some(ask_slot(&started, cx)));
    assert!(shown(&started, cx));
}

/// The slot menu's Zoom item zooms ASK's slot and, once zoomed, leaves.
#[gpui_kit::test]
fn the_zoom_item_zooms_the_thread_and_zooms_out(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    assert_eq!(zoomed(&started, cx), None);
    assert!(has_item(&started, ZOOM_ITEM, cx));
    pick(&started, ZOOM_ITEM, cx);
    assert_eq!(zoomed(&started, cx), Some(ask_slot(&started, cx)));
    assert!(!drawn_el(&started, "editor-panel", cx));
    assert!(has_item(&started, LEAVE_ZOOM_ITEM, cx));
    pick(&started, LEAVE_ZOOM_ITEM, cx);
    assert_eq!(zoomed(&started, cx), None);
    assert!(drawn_el(&started, "editor-panel", cx));
}

/// Zoomed, ASK takes the whole width right of the rail, the reader opened
/// on a source included: the turns, the sources part and the reader span
/// it, and the editor is not drawn (nothing moved: leaving zoom brings it
/// back beside ASK).
#[gpui_kit::test]
fn zoomed_ask_gives_the_thread_the_full_width_with_the_reader_open(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    let narrow = bounds(&started, ASK_ID, cx);
    leader(&started, LeaderAction::AskSource, cx);
    assert!(drawn_el(&started, READER_ID, cx));
    press(&started, ZOOM, cx);
    assert_eq!(zoomed(&started, cx), Some(ask_slot(&started, cx)));
    let (rail, width) = cx
        .update_window(started.handle, |_, window, cx| {
            window.render_frame(cx);
            (window.find("rail").bounds(), window.viewport_size().width)
        })
        .unwrap();
    let ask = bounds(&started, ASK_ID, cx);
    // The view sits inside the slot's margin, border and content padding.
    const INSET: f32 = 4. + 1. + 8.;
    assert!(
        close(ask.left(), f32::from(rail.right()) + INSET),
        "{ask:?}"
    );
    assert!(close(ask.right(), f32::from(width) - INSET), "{ask:?}");
    assert!(ask.size.width > narrow.size.width, "{ask:?} vs {narrow:?}");
    assert!(!drawn_el(&started, "editor-panel", cx));
    let part = bounds(&started, SOURCES_PART_ID, cx);
    let reader = bounds(&started, READER_ID, cx);
    assert!(drawn_el(&started, READER_ID, cx));
    // The sources are a pane at the view's right edge; the reader is in it.
    assert!(
        close(part.right(), f32::from(ask.right())),
        "{part:?} in {ask:?}"
    );
    assert!(
        f32::from(reader.right()) <= f32::from(part.right()) + 0.5,
        "{reader:?} in {part:?}"
    );
    // Leaving zoom: ASK back in its slot beside the editor.
    press(&started, ZOOM, cx);
    assert_eq!(zoomed(&started, cx), None);
    assert!(drawn_el(&started, "editor-panel", cx));
    assert!(close(
        bounds(&started, ASK_ID, cx).size.width,
        f32::from(narrow.size.width)
    ));
}

/// A narrow slot drills into the sources: the Thread is not drawn while
/// they are, the back button (and Esc, up from the composer door) returns.
#[gpui_kit::test]
fn a_narrow_slot_drills_into_the_sources_and_back(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    cx.simulate_window_resize(
        started.handle,
        gpui_kit::size(gpui_kit::px(900.), gpui_kit::px(1000.)),
    );
    ask(&started, &rt, "why?", cx);
    let id = turn_ids(&started, cx)[0];
    assert!(drawn_el(&started, turn_element_id(id), cx));
    click(&started, sources_toggle_id(last_turn(&started, cx)), cx);
    assert!(drawn_el(&started, SOURCES_PART_ID, cx));
    assert!(!drawn_el(&started, turn_element_id(id), cx), "drilled in");
    click(&started, BACK_ID, cx);
    assert!(!drawn_el(&started, SOURCES_PART_ID, cx));
    assert!(drawn_el(&started, turn_element_id(id), cx), "back");
    // Esc's door (the composer) goes up too.
    click(&started, sources_toggle_id(last_turn(&started, cx)), cx);
    assert!(drawn_el(&started, SOURCES_PART_ID, cx));
    press(&started, "escape", cx);
    press(&started, "escape", cx);
    assert!(!drawn_el(&started, SOURCES_PART_ID, cx));
}

/// Drilled into the sources the Thread's actions row is gone, but the zoom
/// button is not: it is in the drill-in header, and zooming widens the slot
/// so the sources sit beside the Thread again.
#[gpui_kit::test]
fn the_zoom_item_stays_reachable_while_drilled(cx: &mut TestAppContext) {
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
    assert!(!drawn_el(&started, turn_element_id(id), cx), "drilled in");
    assert!(has_item(&started, ZOOM_ITEM, cx));
    pick(&started, ZOOM_ITEM, cx);
    assert_eq!(zoomed(&started, cx), Some(ask_slot(&started, cx)));
    assert!(drawn_el(&started, SOURCES_PART_ID, cx));
}

/// Cycling the keyboard back to ASK (F6, leader `a a`) is not Esc: drilled
/// into the sources, the reader stays.
#[gpui_kit::test]
fn focusing_ask_does_not_leave_the_drilled_sources(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    cx.simulate_window_resize(
        started.handle,
        gpui_kit::size(gpui_kit::px(900.), gpui_kit::px(1000.)),
    );
    ask(&started, &rt, "why?", cx);
    click(&started, sources_toggle_id(last_turn(&started, cx)), cx);
    assert!(drawn_el(&started, SOURCES_PART_ID, cx));
    leader(&started, LeaderAction::AskFocus, cx);
    assert!(drawn_el(&started, SOURCES_PART_ID, cx), "still drilled in");
}

// ---- New, Copy, Save as note -----------------------------------------------------

/// New (the button, leader `a n`) clears the thread and gives the composer
/// the keyboard.
#[gpui_kit::test]
fn new_clears_the_thread(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    press(&started, "escape", cx);
    click(&started, NEW_ID, cx);
    assert!(turns(&started, cx).is_empty());
    assert!(focused(&started, COMPOSER_ID, cx));
    ask(&started, &rt, "again", cx);
    leader(&started, LeaderAction::AskNew, cx);
    assert!(turns(&started, cx).is_empty());
}

/// Whether the toast keyed `key` was shown and is still up.
fn toast_shown(s: &Started, key: &str, cx: &TestAppContext) -> bool {
    cx.read(|cx| s.workspace.read(cx).toasts.iter().any(|k| k == key))
}

/// The toast's Undo button runs this on the workspace.
fn undo_clear(s: &Started, cx: &mut TestAppContext) {
    let workspace = s.workspace.clone();
    cx.update_window(s.handle, |_, window, cx| {
        workspace.update(cx, |w, cx| w.undo_ask_clear(window, cx))
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn undo_brings_the_cleared_conversation_back(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    click(&started, NEW_ID, cx);
    assert!(turn_ids(&started, cx).is_empty());
    assert!(toast_shown(&started, CLEARED, cx));
    undo_clear(&started, cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("why?"));
    assert!(!toast_shown(&started, CLEARED, cx));
}

/// Undo after the user sent a new question does nothing: two threads are
/// never mixed.
#[gpui_kit::test]
fn undo_after_a_new_question_does_nothing(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    click(&started, NEW_ID, cx);
    ask(&started, &rt, "other?", cx);
    assert!(!toast_shown(&started, CLEARED, cx));
    undo_clear(&started, cx);
    let questions: Vec<String> = turns(&started, cx).into_iter().map(|(q, _)| q).collect();
    assert_eq!(questions, ["other?"]);
}

/// Clears a wiki vault's thread of one question with New, runs `start` to
/// begin another turn, and asserts that Undo then does nothing: the new turn
/// stays and the cleared question does not come back.
fn assert_undo_ignored_after(
    start: impl FnOnce(&Started, &Runtime, &mut TestAppContext),
    cx: &mut TestAppContext,
) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready_with(cx, &rt, Stub::with(Vec::new()), true);
    open_view(&started, &rt, cx);
    ask(&started, &rt, "why?", cx);
    click(&started, NEW_ID, cx);
    assert!(toast_shown(&started, CLEARED, cx));
    start(&started, &rt, cx);
    drive(&rt, cx, |cx| {
        !turns(&started, cx).is_empty() && !pending(&started, cx)
    });
    assert!(!toast_shown(&started, CLEARED, cx));
    let before = turns(&started, cx);
    assert_eq!(before.len(), 1, "{before:?}");
    assert_ne!(before[0].0, "why?");
    undo_clear(&started, cx);
    assert_eq!(turns(&started, cx), before);
}

/// Undo after an Ingest picked in the chooser started a turn does nothing.
#[gpui_kit::test]
fn undo_after_a_new_ingest_does_nothing(cx: &mut TestAppContext) {
    assert_undo_ignored_after(
        |s, rt, cx| {
            pick(s, INGEST_ITEM, cx);
            type_in(s, "a.md", cx);
            super::ingest_entry_tests::rows(s, rt, cx);
            press(s, "enter", cx);
        },
        cx,
    );
}

/// Undo after the Lint wiki item started a turn does nothing.
#[gpui_kit::test]
fn undo_after_a_new_lint_does_nothing(cx: &mut TestAppContext) {
    assert_undo_ignored_after(|s, _, cx| pick(s, LINT_ITEM, cx), cx);
}

/// Undo after a typed `lint` started a turn does nothing.
#[gpui_kit::test]
fn undo_after_a_typed_lint_does_nothing(cx: &mut TestAppContext) {
    assert_undo_ignored_after(
        |s, _, cx| {
            type_in(s, "lint", cx);
            press(s, "enter", cx);
        },
        cx,
    );
}

#[gpui_kit::test]
fn new_on_an_empty_thread_offers_no_undo(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    press(&started, "f6", cx);
    drive(&rt, cx, |cx| shown(&started, cx));
    assert!(turn_ids(&started, cx).is_empty());
    // The header button is disabled when empty; the leader route is not.
    let workspace = started.workspace.clone();
    cx.update_window(started.handle, |_, window, cx| {
        workspace.update(cx, |w, cx| w.enter_ask(AskThen::New, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!toast_shown(&started, CLEARED, cx));
}

/// Copy puts the selected answer on the clipboard, citations stripped, and
/// says so (the TUI's words).
#[gpui_kit::test]
fn copy_puts_the_answer_on_the_clipboard(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    let thread = view(&started, cx);
    let expected = cx.read(|cx| thread.read(cx).copy_text()).unwrap();
    assert_eq!(expected, citations::strip(ANSWER));
    click(&started, footer_copy_id(last_turn(&started, cx)), cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(expected.as_str()));
    assert_eq!(started.flash(cx).as_deref(), Some(COPIED));
    // Leader `a y` does the same.
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("other".into()));
    leader(&started, LeaderAction::AskCopy, cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(expected.as_str()));
}

/// Save as note offers the create dialog on `ask/<slug>` holding the turn;
/// confirming makes it (core) and opens it in the editor, ASK staying. With
/// that name taken, the dialog offers the free one and the note lands
/// there.
#[gpui_kit::test]
fn save_as_note_creates_the_note_under_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    let thread = view(&started, cx);
    let (suggested, content) = cx.read(|cx| thread.read(cx).save_payload()).unwrap();
    assert_eq!(suggested, save::suggested_path("why?"));
    click(&started, footer_save_id(last_turn(&started, cx)), cx);
    drive(&rt, cx, |cx| {
        started.shown_modal(cx) == Some(ModalKind::CreateNote)
    });
    press(&started, "enter", cx);
    drive(&rt, cx, |cx| {
        open_note(&started, cx).is_some_and(|n| n.is_like(&suggested))
    });
    assert_eq!(disk(&rt, &v, &suggested), content);
    assert!(shown(&started, cx), "ASK stays beside the new note");

    // Taken: the free name is offered (ShowCreateWithContent's door).
    let free = rt.block_on(v.vault.free_note_path(&suggested));
    assert!(!free.is_like(&suggested));
    send(
        &started,
        AppMessage::FileOp(FileOp::ShowCreateWithContent {
            path: suggested.clone(),
            content: content.clone(),
        }),
        cx,
    );
    drive(&rt, cx, |cx| {
        started.shown_modal(cx) == Some(ModalKind::CreateNote)
    });
    press(&started, "enter", cx);
    drive(&rt, cx, |cx| {
        open_note(&started, cx).is_some_and(|n| n.is_like(&free))
    });
    assert_eq!(disk(&rt, &v, &free), content);
    assert_eq!(disk(&rt, &v, &suggested), content, "the first is untouched");
}

/// In a vault with a wiki, the footer adds Save to the wiki: it makes a
/// wiki page in the wiki folder at once (no dialog), opens it with ASK
/// staying, and the page holds the wiki properties and no wikilink.
#[gpui_kit::test]
fn save_to_the_wiki_makes_a_wiki_page_and_opens_it(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, started) = ready_with(cx, &rt, Stub::with(Vec::new()), true);
    ask(&started, &rt, "why?", cx);
    let id = last_turn(&started, cx);
    assert_eq!(
        label(&started, footer_save_wiki_id(id), cx).as_deref(),
        Some("Save to the wiki")
    );
    assert!(label(&started, footer_save_id(id), cx).is_some());
    click(&started, footer_save_wiki_id(id), cx);
    let page = VaultPath::new("/wiki/why.md");
    drive(&rt, cx, |cx| {
        open_note(&started, cx).is_some_and(|n| n.is_like(&page))
    });
    assert_eq!(started.shown_modal(cx), None, "no dialog");
    let text = disk(&rt, &v, &page);
    assert!(text.contains("type: Answer"), "{text}");
    assert!(text.contains("description: Alpha says hi."), "{text}");
    assert!(text.contains("generated:"), "{text}");
    assert!(!text.contains("[["), "{text}");
    assert!(shown(&started, cx), "ASK stays beside the new page");
}

/// Without a wiki the footer is as before: Save as note, no Save to the
/// wiki.
#[gpui_kit::test]
fn save_to_the_wiki_is_not_offered_without_a_wiki(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    let id = last_turn(&started, cx);
    assert!(label(&started, footer_save_id(id), cx).is_some());
    assert_eq!(label(&started, footer_save_wiki_id(id), cx), None);
}

/// A saved answer that meets an open dialog is not "not found": the flash
/// says the answer was not saved and what to do.
#[gpui_kit::test]
fn a_saved_answer_meeting_a_modal_says_it_was_not_saved(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    let thread = view(&started, cx);
    let (path, content) = cx.read(|cx| thread.read(cx).save_payload()).unwrap();
    send(
        &started,
        AppMessage::FileOp(FileOp::ShowCreateWithContent {
            path: path.clone(),
            content: content.clone(),
        }),
        cx,
    );
    drive(&rt, cx, |cx| {
        started.shown_modal(cx) == Some(ModalKind::CreateNote)
    });
    // The dialog is open: a second save meets it.
    send(
        &started,
        AppMessage::FileOp(FileOp::ShowCreateWithContent { path, content }),
        cx,
    );
    drive(&rt, cx, |cx| {
        cx.read(|cx| {
            started
                .workspace
                .read(cx)
                .last_flash()
                .is_some_and(|(text, error)| error && text.contains("save the answer"))
        })
    });
}

/// Send follows the composer's text across sends: enabled once something
/// is typed, back to disabled once the question went, enabled again on the
/// next question's first key (the redraw is gated on blank/non-blank
/// flipping, and a send clears the composer without a change event).
#[gpui_kit::test]
fn send_is_enabled_again_for_the_question_after_a_send(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    let send_disabled = |cx: &mut TestAppContext| {
        cx.update_window(started.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find(SEND_ID).disabled()
        })
        .unwrap()
    };
    ask(&started, &rt, "why?", cx);
    assert_eq!(send_disabled(cx), Some(true), "empty after the send");
    type_in(&started, "a", cx);
    assert_ne!(send_disabled(cx), Some(true), "typing enables it");
}

// ---- Doors while nothing can answer ---------------------------------------

/// With no AI provider: the palette's `+ask` rows that need one are blocked
/// with the TUI's message (the top source too, the Thread not showing),
/// Copy and Save are not; F6 and leader `a a` flash the message and show
/// nothing.
#[gpui_kit::test]
fn the_doors_say_why_while_nothing_can_answer(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    lose_ask(&started, cx);
    let reasons = cx.read(|cx| {
        let entries = started
            .workspace
            .read(cx)
            .palette_entries(Panel::Editor, cx);
        let reason = |action: LeaderAction| {
            entries
                .iter()
                .find(|e| *e.run() == PaletteRun::Leaf(action))
                .map(|e| e.blocked())
        };
        [
            reason(LeaderAction::AskFocus),
            reason(LeaderAction::AskNew),
            reason(LeaderAction::AskRegenerate),
            reason(LeaderAction::AskCopy),
            reason(LeaderAction::AskSave),
            reason(LeaderAction::AskSource),
        ]
    });
    assert_eq!(
        reasons,
        [
            Some(Some(NO_PROVIDER)),
            Some(Some(NO_PROVIDER)),
            Some(Some(NO_PROVIDER)),
            Some(None),
            Some(None),
            Some(Some(NO_PROVIDER)),
        ]
    );
    press(&started, "f6", cx);
    assert_eq!(started.flash(cx).as_deref(), Some(NO_PROVIDER));
    assert!(!shown(&started, cx));
    leader(&started, LeaderAction::AskFocus, cx);
    assert_eq!(started.flash(cx).as_deref(), Some(NO_PROVIDER));
    assert!(!shown(&started, cx));
    assert!(open_note(&started, cx).is_some_and(|n| n.is_like(&path("a.md"))));
}

// ---- The Action group card -------------------------------------------------------

fn create(p: &str, text: &str) -> Proposal {
    Proposal::CreateNote {
        path: p.to_string(),
        text: text.to_string(),
        zone: None,
        source: None,
        checked_for_duplicates: false,
    }
}

/// The state of the group of the turn `id`.
pub(super) fn group_state(s: &Started, id: u64, cx: &TestAppContext) -> Option<GroupState> {
    let view = view(s, cx);
    cx.read(|cx| {
        view.read(cx)
            .thread()
            .turns()
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.actions.as_ref().map(|g| g.state))
    })
}

fn item_states(s: &Started, id: u64, cx: &TestAppContext) -> Vec<ItemState> {
    let view = view(s, cx);
    cx.read(|cx| {
        view.read(cx)
            .thread()
            .turns()
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.actions.as_ref())
            .map(|g| g.items.iter().map(|i| i.state.clone()).collect())
            .unwrap_or_default()
    })
}

fn ticks(s: &Started, id: u64, cx: &TestAppContext) -> Vec<bool> {
    let view = view(s, cx);
    cx.read(|cx| {
        view.read(cx)
            .thread()
            .turns()
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.actions.as_ref())
            .map(|g| g.items.iter().map(|i| i.ticked).collect())
            .unwrap_or_default()
    })
}

/// A started vault whose one question is answered with `stub`, the turn list
/// holding the keyboard. Returns the turn's id.
fn with_card(cx: &mut TestAppContext, rt: &Runtime, stub: Arc<Stub>) -> (TestVault, Started, u64) {
    let (v, s) = ready(cx, rt, stub);
    ask(&s, rt, "what next", cx);
    press(&s, "escape", cx);
    assert!(focused(&s, TURNS_ID, cx));
    let id = turn_ids(&s, cx)[0];
    (v, s, id)
}

fn finished(s: &Started, id: u64, cx: &TestAppContext) -> bool {
    group_state(s, id, cx) == Some(GroupState::Finished)
}

#[gpui_kit::test]
fn an_answer_with_a_group_draws_a_card_with_rows_and_both_buttons(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one"), create("c2.md", "two")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    assert!(drawn_el(&s, card_id(id), cx));
    for index in 0..2 {
        let row = label(&s, card_row_id(id, index), cx).expect("row is drawn");
        assert!(row.contains(&format!("c{}", index + 1)), "{row}");
    }
    assert!(drawn_el(&s, card_confirm_id(id), cx));
    assert!(drawn_el(&s, card_dismiss_id(id), cx));
    assert!(!drawn_el(&s, card_hidden_id(id), cx));
}

#[gpui_kit::test]
fn an_unticked_delete_row_comes_with_a_plain_hint(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let delete = Proposal::DeleteNote {
        path: "old.md".into(),
        expected_hash: "0123456789abcdef".into(),
    };
    let stub = Stub::proposing(vec![create("c1.md", "one"), delete]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    let row = label(&s, card_row_id(id, 1), cx).expect("the delete row is drawn");
    // A vault with no wiki: every target is in the user's notes.
    assert_eq!(row, "Delete old  in your notes");
    let hint = label(&s, card_delete_hint_id(id), cx).expect("the hint is drawn");
    assert!(hint.contains("only if you tick it"), "{hint}");
    // The ticked create can still be confirmed.
    assert!(drawn_el(&s, card_confirm_id(id), cx));
    assert!(!drawn_el(&s, card_hidden_id(id), cx));
}

/// Gives item 0 of the card of turn `id` the wiki zone with a way to the
/// inbox, as `prepare_zones` would in a vault with a wiki.
fn zone_item_in_the_wiki(s: &Started, id: u64, cx: &mut TestAppContext) {
    use kimun_core::Zone;
    use kimun_notes::ask::actions::ZoneSwitch;
    let v = view(s, cx);
    cx.update(|cx| {
        v.update(cx, |view, cx| {
            view.set_card_zone(
                id,
                0,
                Some(Zone::Wiki),
                Some(ZoneSwitch {
                    path: VaultPath::note_path_from("/inbox/c1"),
                    zone: Zone::General,
                }),
            );
            cx.notify();
        })
    });
}

#[gpui_kit::test]
fn a_card_row_names_its_zone_and_the_switch_moves_it(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one"), create("c2.md", "two")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    zone_item_in_the_wiki(&s, id, cx);
    let row = label(&s, card_row_id(id, 0), cx).expect("the row is drawn");
    assert!(row.ends_with("  in the wiki"), "{row}");
    assert_eq!(
        label(&s, card_switch_id(id, 0), cx).as_deref(),
        Some("Move to your notes")
    );
    assert!(
        !drawn_el(&s, card_switch_id(id, 1), cx),
        "no wiki: the second item cannot switch"
    );
    click(&s, card_switch_id(id, 0), cx);
    let row = label(&s, card_row_id(id, 0), cx).expect("the row is drawn");
    assert!(row.starts_with("Create /inbox/c1"), "{row}");
    assert!(row.ends_with("  in your notes"), "{row}");
    assert_eq!(
        label(&s, card_switch_id(id, 0), cx).as_deref(),
        Some("Move to the wiki")
    );
    // `w` moves it back.
    press(&s, "w", cx);
    let row = label(&s, card_row_id(id, 0), cx).expect("the row is drawn");
    assert!(row.ends_with("  in the wiki"), "{row}");
}

/// A create with a note from the same source names that note, and Append
/// instead turns the row into an append to it.
#[gpui_kit::test]
fn a_note_from_the_same_source_is_named_and_append_instead_turns_the_row(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    assert!(
        !drawn_el(&s, card_append_id(id, 0), cx),
        "no match, no action"
    );
    let v = view(&s, cx);
    cx.update(|cx| {
        v.update(cx, |view, cx| {
            view.set_card_duplicate(id, 0, VaultPath::note_path_from("notes/bees-old"));
            cx.notify();
        })
    });
    assert_eq!(
        label(&s, card_duplicate_id(id, 0), cx).as_deref(),
        Some("A note from this source exists: notes/bees-old")
    );
    assert_eq!(
        label(&s, card_append_id(id, 0), cx).as_deref(),
        Some("Append instead")
    );
    click(&s, card_append_id(id, 0), cx);
    let row = label(&s, card_row_id(id, 0), cx).expect("the row is drawn");
    assert!(row.starts_with("Append to notes/bees-old"), "{row}");
    assert!(!drawn_el(&s, card_append_id(id, 0), cx));
    assert!(!drawn_el(&s, card_duplicate_id(id, 0), cx));
}

#[gpui_kit::test]
fn a_confirmed_card_offers_no_switch(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    zone_item_in_the_wiki(&s, id, cx);
    assert!(drawn_el(&s, card_switch_id(id, 0), cx));
    press(&s, "c", cx);
    drive(&rt, cx, |cx| finished(&s, id, cx));
    assert!(!drawn_el(&s, card_switch_id(id, 0), cx));
    let row = label(&s, card_row_id(id, 0), cx).expect("the row is drawn");
    assert!(row.contains("in the wiki"), "the zone stays: {row}");
}

#[gpui_kit::test]
fn a_card_with_no_item_shows_the_hidden_count_and_only_dismiss(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    // A create from a source with no search for it is refused, and the
    // model never retries: each refusal counts as hidden.
    let from_source = |path: &str, source: &str| Proposal::CreateNote {
        path: path.to_string(),
        text: "x".to_string(),
        zone: None,
        source: Some(source.to_string()),
        checked_for_duplicates: false,
    };
    let stub = Stub::proposing(vec![
        from_source("a.md", "https://example.com/a"),
        from_source("b.md", "https://example.com/b"),
    ]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    let note = label(&s, card_hidden_id(id), cx).expect("hidden count is drawn");
    assert!(note.contains("2 proposed items are hidden"), "{note}");
    assert!(!drawn_el(&s, card_confirm_id(id), cx));
    assert!(drawn_el(&s, card_dismiss_id(id), cx));
    // `c` has nothing to confirm.
    press(&s, "c", cx);
    assert_eq!(group_state(&s, id, cx), Some(GroupState::Open));
}

#[gpui_kit::test]
fn a_digit_toggles_its_row_and_c_confirms_only_ticked_rows(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one"), create("c2.md", "two")]);
    let (v, s, id) = with_card(cx, &rt, stub);
    assert_eq!(ticks(&s, id, cx), [true, true]);
    press(&s, "2", cx);
    assert_eq!(ticks(&s, id, cx), [true, false]);
    press(&s, "2", cx);
    assert_eq!(ticks(&s, id, cx), [true, true]);
    press(&s, "2", cx);
    press(&s, "9", cx); // no such row
    assert_eq!(ticks(&s, id, cx), [true, false]);
    press(&s, "c", cx);
    drive(&rt, cx, |cx| finished(&s, id, cx));
    assert_eq!(
        item_states(&s, id, cx),
        [ItemState::Done, ItemState::NotRun]
    );
    assert_eq!(disk(&rt, &v, &path("c1.md")).trim(), "one");
}

#[gpui_kit::test]
fn clicking_a_row_toggles_it_and_clicking_confirm_runs_the_group(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one"), create("c2.md", "two")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    click(&s, card_row_id(id, 0), cx);
    assert_eq!(ticks(&s, id, cx), [false, true]);
    click(&s, card_confirm_id(id), cx);
    drive(&rt, cx, |cx| finished(&s, id, cx));
    assert_eq!(
        item_states(&s, id, cx),
        [ItemState::NotRun, ItemState::Done]
    );
}

#[gpui_kit::test]
fn a_finished_card_offers_undo_and_clicking_it_undoes_the_group(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one")]);
    let (v, s, id) = with_card(cx, &rt, stub);
    assert!(
        !drawn_el(&s, card_undo_id(id), cx),
        "no Undo before a confirm"
    );
    press(&s, "c", cx);
    // Undo waits for the continuation that follows the group.
    drive(&rt, cx, |cx| finished(&s, id, cx) && !pending(&s, cx));
    assert!(drawn_el(&s, card_undo_id(id), cx));
    click(&s, card_undo_id(id), cx);
    drive(&rt, cx, |cx| {
        group_state(&s, id, cx) == Some(GroupState::Undone)
    });
    assert!(!drawn_el(&s, card_undo_id(id), cx), "an undo runs once");
    let note = label(&s, card_undo_note_id(id), cx).expect("the undo says what it did");
    assert!(note.contains("1 removed"), "{note}");
    assert!(!rt.block_on(v.vault.exists(&path("c1.md"))));
}

/// After a confirm, Ask asks the model again with the results: the
/// continuation shows right under the card's turn, with its own title, and
/// the card keeps its Undo.
#[gpui_kit::test]
fn a_confirmed_card_is_followed_by_its_continuation(cx: &mut TestAppContext) {
    use kimun_notes::ask::session::CONTINUATION_TITLE;
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one")]);
    let (_v, s, id) = with_card(cx, &rt, stub.clone());
    press(&s, "c", cx);
    drive(&rt, cx, |cx| {
        turn_ids(&s, cx).len() == 2 && !pending(&s, cx)
    });
    assert!(finished(&s, id, cx));
    let next = turn_ids(&s, cx)[1];
    assert_eq!(turns(&s, cx)[1].0, CONTINUATION_TITLE);
    assert!(
        drawn_el(&s, turn_question_id(next), cx),
        "the title is drawn"
    );
    assert!(
        bounds(&s, turn_question_id(next), cx).origin.y > bounds(&s, card_id(id), cx).origin.y,
        "the continuation comes after the card"
    );
    assert!(
        drawn_el(&s, card_undo_id(id), cx),
        "the card keeps its Undo"
    );
    let asked = stub.asked();
    assert_eq!(asked.len(), 2);
    assert!(asked[1].0.contains("Done: Create c1"), "{:?}", asked[1].0);
}

#[gpui_kit::test]
fn clicking_a_regroup_row_shows_its_list(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one"), create("c2.md", "two")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    // A create item has a diff to open; take it off so only the list counts.
    let v = view(&s, cx);
    cx.update(|cx| v.update(cx, |view, _| view.clear_card_diffs(id)));
    // Only an item with a list has a mark.
    assert!(!drawn_el(&s, card_mark_id(id, 0), cx));
    cx.update(|cx| {
        v.update(cx, |view, _| {
            view.set_card_details(id, 0, vec!["/wiki/hive to /wiki/bees".into()])
        })
    });
    assert!(drawn_el(&s, card_mark_id(id, 0), cx));
    assert!(!drawn_el(&s, card_mark_id(id, 1), cx));
    assert!(!drawn_el(&s, card_detail_id(id, 0, 0), cx));
    click(&s, card_mark_id(id, 0), cx);
    assert_eq!(
        label(&s, card_detail_id(id, 0, 0), cx).as_deref(),
        Some("/wiki/hive to /wiki/bees")
    );
    assert_eq!(ticks(&s, id, cx), [true, true], "the mark does not tick");
    click(&s, card_mark_id(id, 0), cx);
    assert!(!drawn_el(&s, card_detail_id(id, 0, 0), cx));
    click(&s, card_row_id(id, 0), cx);
    assert_eq!(ticks(&s, id, cx), [false, true], "the row still ticks");
}

#[gpui_kit::test]
fn the_d_key_opens_and_closes_every_list(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one"), create("c2.md", "two")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    let v = view(&s, cx);
    cx.update(|cx| v.update(cx, |view, _| view.clear_card_diffs(id)));
    // No list: `d` does nothing.
    press(&s, "d", cx);
    assert!(!drawn_el(&s, card_detail_id(id, 0, 0), cx));
    cx.update(|cx| {
        v.update(cx, |view, _| {
            view.set_card_details(id, 0, vec!["/wiki/hive to /wiki/bees".into()]);
            view.set_card_details(id, 1, vec!["/wiki/queen to /wiki/bees".into()]);
        })
    });
    press(&s, "d", cx);
    assert!(drawn_el(&s, card_detail_id(id, 0, 0), cx));
    assert!(drawn_el(&s, card_detail_id(id, 1, 0), cx));
    press(&s, "d", cx);
    assert!(!drawn_el(&s, card_detail_id(id, 0, 0), cx));
    assert!(!drawn_el(&s, card_detail_id(id, 1, 0), cx));
}

#[gpui_kit::test]
fn an_expanded_item_draws_its_diff_and_a_collapsed_one_only_its_label(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    let v = view(&s, cx);
    cx.update(|cx| {
        v.update(cx, |view, _| {
            view.set_card_diff(
                id,
                0,
                vec![
                    DiffLine::Same("keep".into()),
                    DiffLine::Removed("old line".into()),
                    DiffLine::Added("new line".into()),
                ],
            )
        })
    });
    // Collapsed: the row and its mark, no diff lines.
    assert!(drawn_el(&s, card_row_id(id, 0), cx));
    assert!(drawn_el(&s, card_mark_id(id, 0), cx));
    assert!(!drawn_el(&s, card_diff_id(id, 0, 0), cx));
    click(&s, card_mark_id(id, 0), cx);
    assert!(drawn_el(&s, card_row_id(id, 0), cx));
    assert_eq!(
        label(&s, card_diff_id(id, 0, 0), cx).as_deref(),
        Some("  keep")
    );
    assert_eq!(
        label(&s, card_diff_id(id, 0, 1), cx).as_deref(),
        Some("- old line")
    );
    assert_eq!(
        label(&s, card_diff_id(id, 0, 2), cx).as_deref(),
        Some("+ new line")
    );
    click(&s, card_mark_id(id, 0), cx);
    assert!(drawn_el(&s, card_row_id(id, 0), cx));
    assert!(!drawn_el(&s, card_diff_id(id, 0, 1), cx));
}

#[gpui_kit::test]
fn a_long_diff_draws_forty_lines_and_a_note(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    let v = view(&s, cx);
    cx.update(|cx| {
        v.update(cx, |view, _| {
            view.set_card_diff(
                id,
                0,
                (0..45).map(|i| DiffLine::Added(format!("r{i}"))).collect(),
            )
        })
    });
    click(&s, card_mark_id(id, 0), cx);
    // The window is short, so ask for the element itself, drawn or not clipped.
    let found = |line: usize, cx: &mut TestAppContext| {
        cx.update_window(s.handle, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find(card_diff_id(id, 0, line))
                .and_then(|e| e.label().map(str::to_string))
        })
        .unwrap()
    };
    assert_eq!(found(39, cx).as_deref(), Some("+ r39"));
    assert_eq!(found(40, cx).as_deref(), Some("... 5 more lines"));
    assert_eq!(found(41, cx), None);
}

#[gpui_kit::test]
fn the_d_key_opens_the_list_after_a_confirm(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    let v = view(&s, cx);
    cx.update(|cx| {
        v.update(cx, |view, _| {
            view.set_card_details(id, 0, vec!["/wiki/hive to /wiki/bees".into()]);
        })
    });
    press(&s, "c", cx);
    drive(&rt, cx, |cx| finished(&s, id, cx) && !pending(&s, cx));
    // The continuation that follows the confirm is selected: go back.
    cx.update(|cx| v.update(cx, |view, cx| view.select_turn(id, cx)));
    assert!(!drawn_el(&s, card_detail_id(id, 0, 0), cx));
    // The confirmed card still shows its list on `d`, as in the terminal app.
    press(&s, "d", cx);
    assert!(drawn_el(&s, card_detail_id(id, 0, 0), cx));
    press(&s, "d", cx);
    assert!(!drawn_el(&s, card_detail_id(id, 0, 0), cx));
}

#[gpui_kit::test]
fn a_second_confirm_sends_no_second_job(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![Proposal::AppendNote {
        path: "a.md".to_string(),
        text: "\nmore".to_string(),
        zone: None,
    }]);
    let (v, s, id) = with_card(cx, &rt, stub);
    press(&s, "c", cx);
    assert_eq!(group_state(&s, id, cx), Some(GroupState::Running));
    // The running card's apply button is off, and `c` is not taken.
    press(&s, "c", cx);
    assert_eq!(
        label(&s, card_confirm_id(id), cx).as_deref(),
        Some(APPLYING)
    );
    drive(&rt, cx, |cx| finished(&s, id, cx));
    assert_eq!(disk(&rt, &v, &path("a.md")).matches("more").count(), 1);
}

#[gpui_kit::test]
fn x_and_dismiss_close_the_card(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one")]);
    let (_v, s, id) = with_card(cx, &rt, stub.clone());
    press(&s, "x", cx);
    assert_eq!(group_state(&s, id, cx), Some(GroupState::Dismissed));
    assert!(!drawn_el(&s, card_id(id), cx));
    stub.proposals
        .lock()
        .unwrap()
        .push_back(vec![create("c2.md", "two")]);
    type_in_turn(&s, &rt, "again", cx);
    let second = turn_ids(&s, cx)[1];
    assert!(drawn_el(&s, card_id(second), cx));
    click(&s, card_dismiss_id(second), cx);
    assert_eq!(group_state(&s, second, cx), Some(GroupState::Dismissed));
    assert!(!drawn_el(&s, card_id(second), cx));
}

/// A second question, asked from the turn list.
fn type_in_turn(s: &Started, rt: &Runtime, question: &str, cx: &mut TestAppContext) {
    press(s, "i", cx);
    type_in(s, question, cx);
    press(s, "enter", cx);
    drive(rt, cx, |cx| !pending(s, cx));
    press(s, "escape", cx);
}

#[gpui_kit::test]
fn card_keys_do_nothing_without_an_open_card(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(vec![]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    let before = turns(&s, cx);
    for key in ["1", "c", "x"] {
        press(&s, key, cx);
    }
    assert_eq!(group_state(&s, id, cx), None);
    assert_eq!(turns(&s, cx), before);
    assert!(!drawn_el(&s, card_id(id), cx));
}

#[gpui_kit::test]
fn a_finished_run_shows_done_failed_and_not_run(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![
        create("c1.md", "one"),
        Proposal::RenameNote {
            from: "nothing-here.md".to_string(),
            to: "elsewhere.md".to_string(),
        },
        create("c3.md", "three"),
    ]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    press(&s, "c", cx);
    drive(&rt, cx, |cx| finished(&s, id, cx));
    let row = |index, cx: &mut TestAppContext| label(&s, card_row_id(id, index), cx).unwrap();
    assert!(row(0, cx).ends_with("done"), "{}", row(0, cx));
    assert!(row(1, cx).contains("failed: "), "{}", row(1, cx));
    assert!(row(2, cx).ends_with("not run"), "{}", row(2, cx));
    assert!(!drawn_el(&s, card_confirm_id(id), cx));
    assert!(!drawn_el(&s, card_dismiss_id(id), cx));
}

#[gpui_kit::test]
fn a_finished_run_reloads_the_open_note(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![Proposal::AppendNote {
        path: "a.md".to_string(),
        text: "\nmore".to_string(),
        zone: None,
    }]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    assert_eq!(s.text(cx), "alpha");
    press(&s, "c", cx);
    drive(&rt, cx, |cx| finished(&s, id, cx));
    drive(&rt, cx, |cx| s.text(cx).contains("more"));
}

#[gpui_kit::test]
fn regenerate_is_blocked_while_a_group_runs(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one")]);
    let (_v, s, id) = with_card(cx, &rt, stub.clone());
    press(&s, "c", cx);
    assert_eq!(group_state(&s, id, cx), Some(GroupState::Running));
    let (off, why) = regenerate_button(&s, id, cx);
    assert!(off);
    assert_eq!(why.as_deref(), Some(kimun_notes::ask::session::BUSY));
    press(&s, "r", cx);
    assert_eq!(turns(&s, cx)[0].1, ANSWER, "the turn is not rewound");
    drive(&rt, cx, |cx| finished(&s, id, cx));
    assert_eq!(stub.asked().len(), 1);
    assert_eq!(regenerate_button(&s, id, cx), (false, None));
}

/// The footer's Regenerate button of turn `id` as drawn: whether it is off,
/// and its tooltip (the reason, while it is).
pub(super) fn regenerate_button(
    s: &Started,
    id: u64,
    cx: &mut TestAppContext,
) -> (bool, Option<String>) {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        let button = window.find(footer_regenerate_id(id));
        (
            button.disabled() == Some(true),
            button.description().map(str::to_string),
        )
    })
    .unwrap()
}

/// New while a group runs would drop the turn that sends the reload of the
/// changed notes: the button is off with the busy tooltip, and the leaf
/// flashes the busy message.
#[gpui_kit::test]
fn new_is_refused_while_a_group_runs(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    press(&s, "c", cx);
    assert_eq!(group_state(&s, id, cx), Some(GroupState::Running));
    let view = view(&s, cx);
    let actions = cx.read(|cx| view.read(cx).actions(cx));
    assert!(!actions.new);
    assert_eq!(actions.new_tip, Some(super::ask::BUSY));
    leader(&s, LeaderAction::AskNew, cx);
    assert_eq!(turn_ids(&s, cx), vec![id], "the thread is kept");
    assert_eq!(s.flash(cx).as_deref(), Some(super::ask::BUSY));
    // The continuation that follows the group keeps Ask busy until it answers.
    drive(&rt, cx, |cx| finished(&s, id, cx) && !pending(&s, cx));
    assert!(cx.read(|cx| view.read(cx).actions(cx).new));
}

/// Undo while a turn thinks (the continuation after a confirm, or a new
/// question) is refused with the busy message, as New is.
#[gpui_kit::test]
fn undo_is_refused_while_a_turn_thinks(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one")]);
    let (v, s, id) = with_card(cx, &rt, stub);
    press(&s, "c", cx);
    drive(&rt, cx, |cx| finished(&s, id, cx) && !pending(&s, cx));
    press(&s, "i", cx);
    type_in(&s, "next?", cx);
    press(&s, "enter", cx);
    assert!(pending(&s, cx), "the new turn thinks");
    click(&s, card_undo_id(id), cx);
    assert_eq!(group_state(&s, id, cx), Some(GroupState::Finished));
    assert_eq!(s.flash(cx).as_deref(), Some(super::ask::BUSY));
    assert!(rt.block_on(v.vault.exists(&path("c1.md"))));
}

#[gpui_kit::test]
fn the_ask_job_allows_actions(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(vec![]);
    let (_v, _s, _id) = with_card(cx, &rt, stub.clone());
    assert_eq!(stub.flags(), [true]);
}

// ---- Lint wiki -----------------------------------------------------------------

/// The plain message of a vault with no wiki (the terminal app's words).
const NO_WIKI: &str = "This vault has no wiki. Lint needs a wiki.";

/// Whether every wiki read of the view has landed.
fn wiki_settled(s: &Started, cx: &TestAppContext) -> bool {
    view(s, cx).read_with(cx, |view, _| view.wiki_settled())
}

/// Drive until the wiki reads have landed.
pub(super) fn settle_wiki(s: &Started, rt: &Runtime, cx: &mut TestAppContext) {
    drive(rt, cx, |cx| wiki_settled(s, cx));
}

/// Show the view and let the wiki read settle.
pub(super) fn open_view(s: &Started, rt: &Runtime, cx: &mut TestAppContext) {
    press(s, "f6", cx);
    drive(rt, cx, |cx| shown(s, cx));
    settle_wiki(s, rt, cx);
}

/// The Lint wiki item shows only in a vault that declares a wiki.
#[gpui_kit::test]
fn lint_wiki_shows_only_in_a_wiki_vault(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, plain) = ready_with(cx, &rt, Stub::with(Vec::new()), false);
    open_view(&plain, &rt, cx);
    assert!(!has_item(&plain, LINT_ITEM, cx));
    let (_w, wiki) = ready_with(cx, &rt, Stub::with(Vec::new()), true);
    open_view(&wiki, &rt, cx);
    assert!(has_item(&wiki, LINT_ITEM, cx));
}

/// A click starts a Lint turn: it shows `Lint wiki` and the model gets a
/// lint report.
#[gpui_kit::test]
fn clicking_lint_wiki_starts_a_lint_turn(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, started) = ready_with(cx, &rt, stub.clone(), true);
    open_view(&started, &rt, cx);
    pick(&started, LINT_ITEM, cx);
    drive(&rt, cx, |cx| {
        !turns(&started, cx).is_empty() && !pending(&started, cx)
    });
    assert_eq!(turns(&started, cx)[0].0, "Lint wiki");
    assert_eq!(stub.lints(), [true]);
}

/// Typing the word `lint` in a wiki vault starts a typed Lint turn (the
/// terminal app's rule), not a normal question.
#[gpui_kit::test]
fn typing_lint_in_a_wiki_vault_starts_a_lint_turn(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, started) = ready_with(cx, &rt, stub.clone(), true);
    open_view(&started, &rt, cx);
    type_in(&started, "lint", cx);
    press(&started, "enter", cx);
    drive(&rt, cx, |cx| {
        !turns(&started, cx).is_empty() && !pending(&started, cx)
    });
    assert_eq!(turns(&started, cx)[0].0, "lint");
    assert_eq!(stub.lints(), [true]);
}

/// A sentence with the word `lint` in it stays a normal question.
#[gpui_kit::test]
fn a_sentence_with_lint_in_it_stays_a_normal_question(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, started) = ready_with(cx, &rt, stub.clone(), true);
    open_view(&started, &rt, cx);
    type_in(&started, "lint the wiki", cx);
    press(&started, "enter", cx);
    drive(&rt, cx, |cx| {
        !turns(&started, cx).is_empty() && !pending(&started, cx)
    });
    assert_eq!(turns(&started, cx)[0].0, "lint the wiki");
    assert_eq!(stub.lints(), [false]);
}

/// The lint leaf while a turn runs says the same as the ingest leaf.
#[gpui_kit::test]
fn the_lint_leaf_while_a_turn_runs_says_busy(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready_with(cx, &rt, Stub::with(Vec::new()), true);
    open_view(&started, &rt, cx);
    type_in(&started, "why?", cx);
    press(&started, "enter", cx);
    assert!(pending(&started, cx));
    leader(&started, LeaderAction::AskLint, cx);
    assert_eq!(started.flash(cx).as_deref(), Some(super::ask::BUSY));
    drive(&rt, cx, |cx| !pending(&started, cx));
}

/// Ask can turn busy while the lint reads the wiki declaration: the start
/// that follows the read says busy too, as the TUI does, and adds no turn.
#[gpui_kit::test]
fn a_lint_start_that_finds_ask_busy_says_busy(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready_with(cx, &rt, Stub::with(Vec::new()), true);
    open_view(&started, &rt, cx);
    type_in(&started, "why?", cx);
    press(&started, "enter", cx);
    assert!(pending(&started, cx));
    let view = view(&started, cx);
    cx.update(|cx| view.update(cx, |view, cx| view.submit_lint(cx)));
    assert_eq!(started.flash(cx).as_deref(), Some(super::ask::BUSY));
    assert_eq!(turns(&started, cx).len(), 1, "no lint turn");
    drive(&rt, cx, |cx| !pending(&started, cx));
}

/// The leader leaf `a l` runs the same code as the button.
#[gpui_kit::test]
fn the_lint_leaf_starts_a_lint_turn(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, started) = ready_with(cx, &rt, stub.clone(), true);
    leader(&started, LeaderAction::AskLint, cx);
    drive(&rt, cx, |cx| {
        shown(&started, cx) && !turns(&started, cx).is_empty() && !pending(&started, cx)
    });
    settle_wiki(&started, &rt, cx);
    assert_eq!(turns(&started, cx)[0].0, "Lint wiki");
    assert_eq!(stub.lints(), [true]);
}

/// In a vault without a wiki the leaf starts nothing and says why.
#[gpui_kit::test]
fn the_lint_leaf_in_a_plain_vault_shows_the_plain_message(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, started) = ready_with(cx, &rt, stub.clone(), false);
    leader(&started, LeaderAction::AskLint, cx);
    drive(&rt, cx, |cx| started.flash(cx).is_some());
    assert_eq!(started.flash(cx).as_deref(), Some(NO_WIKI));
    assert!(turns(&started, cx).is_empty());
    assert!(stub.asked().is_empty());
}

/// A wiki declared after the view opened is found when lint is asked for
/// (the leaf reads the declaration again).
#[gpui_kit::test]
fn a_wiki_declared_after_opening_is_found_when_lint_is_asked(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (v, started) = ready_with(cx, &rt, stub.clone(), false);
    open_view(&started, &rt, cx);
    assert!(!has_item(&started, LINT_ITEM, cx));
    rt.block_on(v.vault.wiki_init(kimun_core::WikiInitOptions::default()))
        .unwrap();
    leader(&started, LeaderAction::AskLint, cx);
    drive(&rt, cx, |cx| {
        !turns(&started, cx).is_empty() && !pending(&started, cx)
    });
    assert_eq!(turns(&started, cx)[0].0, "Lint wiki");
    assert_eq!(stub.lints(), [true]);
    assert!(started.flash(cx).as_deref() != Some(NO_WIKI));
    // The request found the wiki, so the button shows now.
    settle_wiki(&started, &rt, cx);
    assert!(has_item(&started, LINT_ITEM, cx));
}

/// While a turn waits for its answer the button is disabled.
#[gpui_kit::test]
fn lint_wiki_is_disabled_while_a_turn_runs(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready_with(cx, &rt, Stub::with(Vec::new()), true);
    open_view(&started, &rt, cx);
    let disabled = |cx: &mut TestAppContext| item_disabled(&started, LINT_ITEM, cx).then_some(true);
    assert_ne!(disabled(cx), Some(true));
    type_in(&started, "why?", cx);
    press(&started, "enter", cx);
    // Before the runtime runs, the answer has not landed.
    assert!(pending(&started, cx));
    assert_eq!(disabled(cx), Some(true));
    drive(&rt, cx, |cx| !pending(&started, cx));
    assert_ne!(disabled(cx), Some(true));
}

/// A wiki applied in Preferences (the window's views load again) shows the
/// button without the user asking for lint.
#[gpui_kit::test]
fn a_wiki_applied_in_preferences_shows_the_button(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, started) = ready_with(cx, &rt, Stub::with(Vec::new()), false);
    open_view(&started, &rt, cx);
    assert!(!has_item(&started, LINT_ITEM, cx));
    rt.block_on(v.vault.wiki_init(kimun_core::WikiInitOptions::default()))
        .unwrap();
    // The handler of `PreferencesEvent::Reindexed`.
    started.workspace.update(cx, |w, cx| w.index_rebuilt(cx));
    settle_wiki(&started, &rt, cx);
    assert!(has_item(&started, LINT_ITEM, cx));
}

/// Showing the view again reads the declaration again, so a wiki made by
/// other means appears too.
#[gpui_kit::test]
fn showing_the_view_again_finds_a_wiki_made_meanwhile(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, started) = ready_with(cx, &rt, Stub::with(Vec::new()), false);
    open_view(&started, &rt, cx);
    assert!(!has_item(&started, LINT_ITEM, cx));
    rt.block_on(v.vault.wiki_init(kimun_core::WikiInitOptions::default()))
        .unwrap();
    leader(&started, LeaderAction::AskFocus, cx);
    settle_wiki(&started, &rt, cx);
    assert!(has_item(&started, LINT_ITEM, cx));
}

// ---- Ingest --------------------------------------------------------------------

/// The Ingest item shows in every vault, wiki or not.
#[gpui_kit::test]
fn the_ingest_button_shows_in_a_plain_vault_and_in_a_wiki_vault(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, plain) = ready_with(cx, &rt, Stub::with(Vec::new()), false);
    open_view(&plain, &rt, cx);
    assert!(has_item(&plain, INGEST_ITEM, cx));
    let (_w, wiki) = ready_with(cx, &rt, Stub::with(Vec::new()), true);
    open_view(&wiki, &rt, cx);
    assert!(has_item(&wiki, INGEST_ITEM, cx));
}

/// While a turn waits for its answer the button is disabled, and a click
/// opens nothing.
#[gpui_kit::test]
fn ingest_is_disabled_while_a_turn_runs(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready_with(cx, &rt, Stub::with(Vec::new()), false);
    open_view(&started, &rt, cx);
    let disabled =
        |cx: &mut TestAppContext| item_disabled(&started, INGEST_ITEM, cx).then_some(true);
    assert_ne!(disabled(cx), Some(true));
    type_in(&started, "why?", cx);
    press(&started, "enter", cx);
    assert!(pending(&started, cx));
    assert_eq!(disabled(cx), Some(true));
    pick(&started, INGEST_ITEM, cx);
    assert_eq!(started.shown_modal(cx), None);
    drive(&rt, cx, |cx| !pending(&started, cx));
    assert_ne!(disabled(cx), Some(true));
}

/// Confirming the save card (here: a note copied into the sources of a
/// wiki) starts the follow-up turn, as in the terminal app.
#[gpui_kit::test]
fn confirming_the_save_card_starts_the_follow_up_turn(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, s) = ready_with(cx, &rt, stub.clone(), true);
    open_view(&s, &rt, cx);
    pick(&s, INGEST_ITEM, cx);
    type_in(&s, "a.md", cx);
    super::ingest_entry_tests::rows(&s, &rt, cx);
    press(&s, "enter", cx);
    drive(&rt, cx, |cx| {
        !turn_ids(&s, cx).is_empty() && !pending(&s, cx)
    });
    let id = turn_ids(&s, cx)[0];
    assert_eq!(group_state(&s, id, cx), Some(GroupState::Open));
    assert!(stub.asked().is_empty(), "the card comes first");
    click(&s, card_confirm_id(id), cx);
    drive(&rt, cx, |cx| {
        turn_ids(&s, cx).len() == 2 && !pending(&s, cx)
    });
    assert_eq!(group_state(&s, id, cx), Some(GroupState::Finished));
    assert!(
        turns(&s, cx)[1].0.ends_with("-a: wiki changes"),
        "{:?}",
        turns(&s, cx)
    );
    assert_eq!(stub.asked().len(), 1);
}

/// While Ask is busy the Lint and Ingest buttons say so in their tooltip,
/// not why nothing can answer; idle, that is the reason.
#[gpui_kit::test]
fn lint_and_ingest_say_ask_is_busy_while_a_turn_runs(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready_with(cx, &rt, Stub::with(Vec::new()), true);
    open_view(&started, &rt, cx);
    // The slot menu's Ingest… and Lint wiki rows as drawn: each one's
    // tooltip (why it is off, none while it is on).
    let tips = |cx: &mut TestAppContext| {
        let tips = cx
            .update_window(started.handle, |_, window, cx| {
                window.render_frame(cx);
                window.click(move_button_id(DrawerView::Ask), cx);
                window.render_frame(cx);
                let tips = [INGEST_ITEM, LINT_ITEM].map(|item| {
                    window
                        .find(slot_menu_row_id(item))
                        .description()
                        .map(str::to_string)
                });
                window.press("escape", cx);
                tips
            })
            .unwrap();
        cx.run_until_parked();
        tips
    };
    let run = |cx: &mut TestAppContext| {
        let view = view(&started, cx);
        cx.read(|cx| view.read(cx).actions(cx).run)
    };
    assert!(run(cx));
    assert_eq!(tips(cx), [None, None]);
    type_in(&started, "why?", cx);
    press(&started, "enter", cx);
    assert!(pending(&started, cx));
    assert!(!run(cx));
    let busy = Some(super::ask::BUSY.to_string());
    assert_eq!(tips(cx), [busy.clone(), busy]);
    drive(&rt, cx, |cx| !pending(&started, cx));
    assert!(run(cx));
}

/// Press at `from` and drag to `to` (window coordinates), as the mouse does.
fn drag(
    s: &Started,
    from: gpui_kit::Point<gpui_kit::Pixels>,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    cx: &mut TestAppContext,
) {
    use gpui_kit::{Modifiers, MouseButton};
    let mut visual = gpui_kit::VisualTestContext::from_window(s.handle, cx);
    visual.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    visual.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
}

/// The text the window's mouse selection holds.
fn selected_text(s: &Started, cx: &mut TestAppContext) -> String {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        gpui_kit::base::TextSelection::selected_text(window, cx)
    })
    .unwrap()
}

/// A drag over an answer selects its text as shown, line by line, and the
/// copy chord puts the selection on the clipboard. The answer's Copy
/// button still copies the whole answer.
#[gpui_kit::test]
fn dragging_over_an_answer_selects_its_lines_and_the_copy_chord_copies_them(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{point, px};
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(vec![Ok("First line of the answer.\n\nSecond line [1].")]);
    let (_v, started) = ready(cx, &rt, stub);
    ask(&started, &rt, "why?", cx);
    let turn = turn_ids(&started, cx)[0];
    let first = bounds(&started, answer_line_id(turn, 0), cx);
    let last = bounds(&started, answer_line_id(turn, 2), cx);
    drag(
        &started,
        first.origin + point(px(1.), px(4.)),
        point(last.right() - px(1.), last.top() + px(4.)),
        cx,
    );
    assert_eq!(
        selected_text(&started, cx),
        "First line of the answer.\nSecond line [1]."
    );
    press(&started, super::start_tests::copy_key(), cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(
        copied.as_deref(),
        Some("First line of the answer.\nSecond line [1].")
    );

    // Part of one line: from its start to a few characters in.
    drag(
        &started,
        first.origin + point(px(1.), px(4.)),
        first.origin + point(px(30.), px(4.)),
        cx,
    );
    let part = selected_text(&started, cx);
    assert!(
        !part.is_empty() && "First line of the answer.".starts_with(&part) && part.len() < 25,
        "{part:?}"
    );
}

/// A drag over a line with a citation selects it and does not open the
/// sources: only a click on the number does.
#[gpui_kit::test]
fn a_drag_over_a_citation_line_selects_and_opens_nothing(cx: &mut TestAppContext) {
    use gpui_kit::{point, px};
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    let turn = turn_ids(&started, cx)[0];
    let line = bounds(&started, answer_line_id(turn, 0), cx);
    drag(
        &started,
        line.origin + point(px(1.), px(4.)),
        point(line.right() - px(1.), line.top() + px(4.)),
        cx,
    );
    // The answer as shown: markdown signs gone, the number kept.
    assert_eq!(selected_text(&started, cx), "Alpha says hi [1].");
    let thread = view(&started, cx);
    let open = cx.read(|cx| thread.read(cx).sources_open());
    assert!(!open, "a drag is not a click on the number");
}

/// A right press on an answer opens a menu with Copy, which copies the
/// text the mouse selected. With nothing selected, Copy is off.
#[gpui_kit::test]
fn the_answer_menu_copies_the_selection(cx: &mut TestAppContext) {
    use super::row_menu_tests::in_workspace::{menu_item_disabled, menu_labels, pick, right_click};
    use gpui_kit::{ClipboardItem, point, px};
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(vec![Ok("First line of the answer.\n\nSecond line [1].")]);
    let (_v, started) = ready(cx, &rt, stub);
    ask(&started, &rt, "why?", cx);
    let turn = turn_ids(&started, cx)[0];
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));

    // Nothing selected: the item is there, but off.
    right_click(&started, turn_answer_id(turn), cx);
    assert_eq!(
        menu_labels(&started, cx),
        [COPY_SELECTION, COPY_ANSWER, "Save as note", "Regenerate"]
    );
    assert!(
        menu_item_disabled(&started, COPY_SELECTION, cx),
        "off with nothing selected"
    );
    press(&started, "escape", cx);

    // A selection, then the menu: Copy puts it on the clipboard.
    let first = bounds(&started, answer_line_id(turn, 0), cx);
    let last = bounds(&started, answer_line_id(turn, 2), cx);
    drag(
        &started,
        first.origin + point(px(1.), px(4.)),
        point(last.right() - px(1.), last.top() + px(4.)),
        cx,
    );
    right_click(&started, turn_answer_id(turn), cx);
    assert!(
        !menu_item_disabled(&started, COPY_SELECTION, cx),
        "on with a selection"
    );
    pick(&started, COPY_SELECTION, cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(
        copied.as_deref(),
        Some("First line of the answer.\nSecond line [1].")
    );
    assert_eq!(
        started.flash(cx).as_deref(),
        Some("copied"),
        "the_ask_selection_copy_shows_a_notice"
    );
}

/// The answer menu's Copy copies what the copy chord copies. A selection
/// of an indented code line holds the indentation, and both trim it (the
/// kit's chord trims what it copies).
#[gpui_kit::test]
fn the_answer_menu_copies_what_the_copy_chord_copies(cx: &mut TestAppContext) {
    use super::row_menu_tests::in_workspace::{pick, right_click};
    use gpui_kit::{point, px};
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(vec![Ok("```\n    let x = 1;\n```\n\nSee [1].")]);
    let (_v, started) = ready(cx, &rt, stub);
    ask(&started, &rt, "why?", cx);
    let turn = turn_ids(&started, cx)[0];
    let code = bounds(&started, answer_line_id(turn, 1), cx);
    drag(
        &started,
        code.origin + point(px(1.), px(4.)),
        point(code.right() - px(1.), code.top() + px(4.)),
        cx,
    );
    let selected = selected_text(&started, cx);
    assert!(
        selected.starts_with("    let x"),
        "the selection keeps the indentation: {selected:?}"
    );

    press(&started, super::start_tests::copy_key(), cx);
    let chord = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(chord.as_deref(), Some(selected.trim()));

    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into()));
    right_click(&started, turn_answer_id(turn), cx);
    pick(&started, COPY_SELECTION, cx);
    let menu = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(menu, chord, "the menu copies what the chord copies");
}

/// Every answered turn has its own footer, not only the selected one, and
/// the `N sources` button counts that turn's sources.
#[gpui_kit::test]
fn every_answered_turn_has_a_footer(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "one?", cx);
    ask(&started, &rt, "two?", cx);
    let ids = turn_ids(&started, cx);
    for id in &ids {
        assert!(label(&started, footer_copy_id(*id), cx).is_some(), "{id}");
        assert!(label(&started, footer_save_id(*id), cx).is_some(), "{id}");
        assert!(
            label(&started, footer_regenerate_id(*id), cx).is_some(),
            "{id}"
        );
    }
    assert_eq!(
        label(&started, sources_toggle_id(ids[0]), cx).as_deref(),
        Some("1 source")
    );
}

/// A footer button acts on its own turn, selecting it: Copy on the first
/// turn copies the first answer while the second is selected.
#[gpui_kit::test]
fn footer_copy_copies_its_own_turn(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(vec![Ok("first [1]."), Ok("second [1].")]);
    let (_v, started) = ready(cx, &rt, stub);
    ask(&started, &rt, "one?", cx);
    ask(&started, &rt, "two?", cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("two?"));
    let first = turn_ids(&started, cx)[0];
    click(&started, footer_copy_id(first), cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("one?"));
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("first."));
}

/// The answer menu of an unselected turn selects it and acts on it.
#[gpui_kit::test]
fn the_answer_menu_acts_on_its_own_turn(cx: &mut TestAppContext) {
    use super::row_menu_tests::in_workspace::{pick, right_click};
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(vec![Ok("first [1]."), Ok("second [1].")]);
    let (_v, started) = ready(cx, &rt, stub);
    ask(&started, &rt, "one?", cx);
    ask(&started, &rt, "two?", cx);
    let first = turn_ids(&started, cx)[0];
    right_click(&started, turn_answer_id(first), cx);
    pick(&started, COPY_ANSWER, cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("one?"));
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("first."));
}

/// The `N sources` button of another answer opens that answer's sources;
/// it does not shut the part the selected turn has open.
#[gpui_kit::test]
fn the_sources_button_of_another_answer_opens_its_sources(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "one?", cx);
    ask(&started, &rt, "two?", cx);
    let ids = turn_ids(&started, cx);
    click(&started, sources_toggle_id(ids[0]), cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("one?"));
    assert!(drawn_el(&started, SOURCES_PART_ID, cx));
    click(&started, sources_toggle_id(ids[1]), cx);
    assert_eq!(selected(&started, cx).as_deref(), Some("two?"));
    assert!(drawn_el(&started, SOURCES_PART_ID, cx));
    let thread = view(&started, cx);
    assert!(cx.read(|cx| thread.read(cx).sources_open()));
}

/// The actions row is gone: its buttons live in the slot header and menu.
#[gpui_kit::test]
fn the_ask_view_has_no_actions_row(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = ready_with(cx, &rt, Stub::with(Vec::new()), true);
    open_view(&s, &rt, cx);
    // Only the empty thread's own buttons carry Ingest and Lint; the old
    // actions row ids are gone.
    assert!(label(&s, "ask-lint", cx).is_none());
    assert!(label(&s, "ask-ingest", cx).is_none());
    assert!(label(&s, "ask-zoom", cx).is_none());
    assert!(label(&s, EMPTY_LINT_ID, cx).is_some());
    assert!(label(&s, EMPTY_INGEST_ID, cx).is_some());
    // New is the header's button, drawn by the slot.
    assert!(label(&s, NEW_ID, cx).is_some());
}

/// The selected turn carries `selected`; its question line exists for the
/// fill. (The fill color is checked by
/// hand: the test window exposes no styles.)
#[gpui_kit::test]
fn selected_turn_marks_its_question_only(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    for q in ["one", "two"] {
        ask(&started, &rt, q, cx);
    }
    let ids = turn_ids(&started, cx);
    let state = |id: gpui_kit::ElementId, cx: &mut TestAppContext| {
        cx.update_window(started.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).and_then(|e| e.selected())
        })
        .unwrap()
    };
    assert_eq!(state(turn_element_id(ids[1]).into(), cx), Some(true));
    assert_eq!(state(turn_element_id(ids[0]).into(), cx), Some(false));
    for id in &ids {
        assert!(drawn_el(&started, turn_question_id(*id), cx));
    }
}

#[test]
fn apply_label_counts_the_ticked_changes() {
    assert_eq!(apply_label(1), "Apply 1 change");
    assert_eq!(apply_label(3), "Apply 3 changes");
}

#[gpui_kit::test]
fn the_apply_button_follows_the_ticks(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one"), create("c2.md", "two")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    assert_eq!(
        label(&s, card_confirm_id(id), cx).as_deref(),
        Some("Apply 2 changes")
    );
    click(&s, card_row_id(id, 0), cx);
    assert_eq!(
        label(&s, card_confirm_id(id), cx).as_deref(),
        Some("Apply 1 change")
    );
    click(&s, card_row_id(id, 1), cx);
    assert!(drawn_el(&s, card_confirm_id(id), cx));
    // Nothing ticked: the button stays but is off, so a click does nothing.
    click(&s, card_confirm_id(id), cx);
    assert_eq!(group_state(&s, id, cx), Some(GroupState::Open));
}

#[gpui_kit::test]
fn a_running_card_draws_both_buttons_off_and_says_applying(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![Proposal::AppendNote {
        path: "a.md".to_string(),
        text: "\nmore".to_string(),
        zone: None,
    }]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    press(&s, "c", cx);
    assert_eq!(group_state(&s, id, cx), Some(GroupState::Running));
    assert_eq!(
        label(&s, card_confirm_id(id), cx).as_deref(),
        Some(APPLYING)
    );
    assert!(drawn_el(&s, card_dismiss_id(id), cx));
}

#[gpui_kit::test]
fn digit_hints_show_only_with_the_keyboard_on_the_turns(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::proposing(vec![create("c1.md", "one"), create("c2.md", "two")]);
    let (_v, s, id) = with_card(cx, &rt, stub);
    assert!(drawn_el(&s, card_key_id(id, 0), cx));
    press(&s, "i", cx);
    assert!(!focused(&s, TURNS_ID, cx));
    assert!(!drawn_el(&s, card_key_id(id, 0), cx));
    press(&s, "escape", cx);
    assert!(drawn_el(&s, card_key_id(id, 1), cx));
}

// ---- The in-app agent ----------------------------------------------------------

/// A model that answers every chat with one text and reports fixed tokens.
fn fake_llm() -> kimun_notes::agent::testing::ScriptedLlm {
    kimun_notes::agent::testing::ScriptedLlm::always(
        "Alpha it is [1].",
        kimun_notes::agent::llm::Usage {
            input: 1000,
            cached_input: 200,
            output: 50,
        },
    )
}

/// A vault with `llm.toml` set up: ASK is in the rail from the start, a
/// question goes to the agent, and its answer shows the muted usage line.
#[gpui_kit::test]
fn the_agent_answers_and_shows_its_usage(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = rt.block_on(test_vault(NOTES, &[]));
    let _llm = use_llm_toml(&v, Some(VALID_LLM));
    let started = open_started(
        cx,
        vault_start(&v, FirstNote::Note(path("a.md"))),
        v.settings.clone(),
    );
    drive(&rt, cx, |cx| {
        started.text(cx) == "alpha" && !started.indexing(cx)
    });
    assert!(cx.read(|cx| started.workspace.read(cx).caps().ask));
    assert!(has_engine(&started, cx));
    assert!(cx.read(|cx| started.workspace.read(cx).ask_unavailable().is_none()));
    // The agent from the file talks to a real provider: a scripted model
    // answers instead.
    let agent =
        kimun_notes::ask::engine::AskEngine::with_llm(v.vault.clone(), Arc::new(fake_llm()));
    started.workspace.update(cx, |w, cx| {
        w.ask_test_engine = Some(agent);
        w.refresh_ask(cx);
    });

    ask(&started, &rt, "alpha", cx);
    let id = turn_ids(&started, cx)[0];
    assert_eq!(
        label(&started, turn_answer_id(id), cx).as_deref(),
        Some("Alpha it is [1].")
    );
    assert_eq!(
        label(&started, turn_usage_id(id), cx).as_deref(),
        Some("1200 in · 50 out tokens")
    );
}

/// A broken `llm.toml` keeps Ask off with the file's error as the reason.
#[gpui_kit::test]
fn a_broken_llm_toml_shows_its_error(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = rt.block_on(test_vault(NOTES, &[]));
    let started = open_started(
        cx,
        vault_start(&v, FirstNote::Note(path("a.md"))),
        v.settings.clone(),
    );
    drive(&rt, cx, |cx| {
        started.text(cx) == "alpha" && !started.indexing(cx)
    });
    let (_dir, llm) = use_llm_toml(&v, Some(BROKEN_LLM));
    let broken = llm_error(&llm);
    started.workspace.update(cx, |w, cx| w.refresh_ask(cx));
    assert!(!has_engine(&started, cx));
    let w = |cx: &TestAppContext| {
        cx.read(|cx| {
            let w = started.workspace.read(cx);
            (
                w.caps().ask,
                w.ask_unavailable(),
                w.ask_block(kimun_notes::logic::leader_route::AskStep::Focus),
            )
        })
    };
    assert_eq!(w(cx), (false, Some(broken), Some(broken)));
}

/// `llm.toml` is read again when the window becomes active: a file written
/// in a terminal (`kimun llm set`) while the user was in another window puts
/// ASK in the rail when the user comes back, with no route into Ask.
#[gpui_kit::test]
fn an_edited_llm_toml_takes_effect_when_the_window_is_active_again(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = rt.block_on(test_vault(NOTES, &[]));
    let (_dir, llm) = use_llm_toml(&v, None);
    let started = open_started(
        cx,
        vault_start(&v, FirstNote::Note(path("a.md"))),
        v.settings.clone(),
    );
    drive(&rt, cx, |cx| {
        started.text(cx) == "alpha" && !started.indexing(cx)
    });
    assert!(!cx.read(|cx| started.workspace.read(cx).caps().ask));
    gpui_kit::VisualTestContext::from_window(started.handle, cx).deactivate_window();
    std::fs::write(llm.as_path(), VALID_LLM).unwrap();
    cx.update_window(started.handle, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    assert!(cx.read(|cx| started.workspace.read(cx).caps().ask));
    assert!(cx.read(|cx| started.workspace.read(cx).ask_unavailable().is_none()));
    assert!(
        !shown(&started, cx),
        "the window activation opens no Ask view"
    );
}

/// `llm.toml` is read again when the user goes to Ask: a file written while
/// the app runs makes Ask available on F6.
#[gpui_kit::test]
fn an_edited_llm_toml_takes_effect_on_the_next_route_into_ask(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = rt.block_on(test_vault(NOTES, &[]));
    let (_dir, llm) = use_llm_toml(&v, None);
    let started = open_started(
        cx,
        vault_start(&v, FirstNote::Note(path("a.md"))),
        v.settings.clone(),
    );
    drive(&rt, cx, |cx| {
        started.text(cx) == "alpha" && !started.indexing(cx)
    });
    assert!(!cx.read(|cx| started.workspace.read(cx).caps().ask));
    assert!(!has_engine(&started, cx));
    std::fs::write(llm.as_path(), VALID_LLM).unwrap();
    press(&started, "f6", cx);
    drive(&rt, cx, |cx| shown(&started, cx));
    assert!(cx.read(|cx| started.workspace.read(cx).caps().ask));
    assert!(has_engine(&started, cx));
    assert!(cx.read(|cx| started.workspace.read(cx).ask_unavailable().is_none()));
}

/// The cut of a long ingest source shows as one muted line under the answer.
/// The runtime is not driven after the regenerate, so the answer below is the
/// one that lands.
#[gpui_kit::test]
fn an_answer_shows_the_coverage_line_of_a_cut_source(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    let id = turn_ids(&started, cx)[0];
    assert_eq!(label(&started, turn_coverage_id(id), cx), None);
    let view = view(&started, cx);
    view.update(cx, |view, cx| view.regenerate(cx));
    assert!(pending(&started, cx));
    view.update(cx, |view, cx| {
        let data = AskData::AnswerReady {
            turn_id: id,
            result: Ok(("Done.".to_string(), Vec::new())),
            actions: None,
            review: Vec::new(),
            usage: None,
            coverage: Some(Box::new(
                "Read the first 30,000 of 82,000 characters".into(),
            )),
        };
        view.on_data(data, cx)
    });
    cx.run_until_parked();
    assert_eq!(
        label(&started, turn_coverage_id(id), cx).as_deref(),
        Some("Read the first 30,000 of 82,000 characters")
    );
}

/// A long source is read in parts, each in its own turn with its own line
/// under the answer. Dismissing a part's card starts the next part, and a
/// part whose answer has no card starts the next one at once.
#[gpui_kit::test]
fn a_long_source_is_read_in_parts_each_with_its_line(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    // Only the first answer (part 1) proposes a card.
    let stub = Stub::proposing(vec![create("c1.md", "one")]);
    let (v, s) = ready(cx, &rt, stub.clone());
    let text = (1..=82)
        .map(|i| format!("Paragraph {i:02}. {}", "b".repeat(984)))
        .collect::<Vec<_>>()
        .join("\n\n");
    rt.block_on(v.vault.create_note(&path("long.md"), &text))
        .unwrap();
    ask(&s, &rt, "ingest long", cx);
    let first = turn_ids(&s, cx)[0];
    assert_eq!(turn_ids(&s, cx).len(), 1, "part 2 waits for the card");
    assert_eq!(
        label(&s, turn_coverage_id(first), cx).as_deref(),
        Some("Part 1 of 3")
    );
    click(&s, card_dismiss_id(first), cx);
    drive(&rt, cx, |cx| {
        turn_ids(&s, cx).len() == 3 && !pending(&s, cx)
    });
    let ids = turn_ids(&s, cx);
    assert_eq!(turns(&s, cx)[1].0, "Ingest long: part 2 of 3");
    for (n, id) in ids.iter().enumerate().skip(1) {
        assert_eq!(
            label(&s, turn_coverage_id(*id), cx),
            Some(format!("Part {} of 3", n + 1))
        );
    }
    assert_eq!(stub.asked().len(), 3, "one model run per part");
}

/// Each turn's question and the label of its card's first item.
fn card_labels(s: &Started, cx: &TestAppContext) -> Vec<(String, Option<String>)> {
    let view = view(s, cx);
    cx.read(|cx| {
        view.read(cx)
            .thread()
            .turns()
            .iter()
            .map(|t| {
                let label = t.actions.as_ref().map(|g| g.items[0].label.clone());
                (t.question.clone(), label)
            })
            .collect()
    })
}

/// Drop `paths` on the middle of the Ask view, as the platform does: the
/// drag enters, moves, and is released. The platform sends no plain mouse
/// move, so the last input stays the keyboard when the test typed before.
fn drop_on_ask(s: &Started, paths: Vec<std::path::PathBuf>, cx: &mut TestAppContext) {
    use gpui_kit::{ExternalPaths, FileDropEvent};
    let position = bounds(s, ASK_ID, cx).center();
    let mut visual = gpui_kit::VisualTestContext::from_window(s.handle, cx);
    visual.simulate_event(FileDropEvent::Entered {
        position,
        paths: ExternalPaths(paths.into()),
    });
    visual.simulate_event(FileDropEvent::Pending { position });
    visual.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
}

/// A file dropped on the Ask view starts the same ingest as `ingest <path>`
/// typed in the composer: the same start turn and the same card. Of
/// several files only the first is read, and a flash says so. A PDF fails
/// its start turn with the plain message, as typed.
#[gpui_kit::test]
fn a_dropped_path_starts_the_same_flow_as_the_typed_command(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let stub = Stub::with(Vec::new());
    let (_v, s) = ready_with(cx, &rt, stub.clone(), true);
    open_view(&s, &rt, cx);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("bees.txt");
    std::fs::write(&file, "Bees dance.\n").unwrap();
    let other = dir.path().join("wasps.txt");
    std::fs::write(&other, "Wasps sting.\n").unwrap();

    type_in(&s, &format!("ingest {}", file.display()), cx);
    press(&s, "enter", cx);
    drive(&rt, cx, |cx| {
        turn_ids(&s, cx).len() == 1 && !pending(&s, cx)
    });
    drop_on_ask(&s, vec![file.clone(), other], cx);
    drive(&rt, cx, |cx| {
        turn_ids(&s, cx).len() == 2 && !pending(&s, cx)
    });
    let labels = card_labels(&s, cx);
    let expected = (
        "Ingest bees.txt".to_string(),
        Some("Save bees.txt as a source".to_string()),
    );
    assert_eq!(labels, vec![expected.clone(), expected]);
    assert_eq!(s.flash(cx).as_deref(), Some(super::ask::ONE_SOURCE));
    assert!(stub.asked().is_empty(), "the card comes first");

    let pdf = dir.path().join("paper.pdf");
    std::fs::write(&pdf, "%PDF-1.7\n").unwrap();
    drop_on_ask(&s, vec![pdf], cx);
    drive(&rt, cx, |cx| {
        turn_ids(&s, cx).len() == 3 && !pending(&s, cx)
    });
    assert_eq!(
        turns(&s, cx)[2].1,
        "error: Ask reads text and Markdown files only. Add the text to a note, or paste it into the message."
    );

    // A drag that leaves the window drops nothing, also on a later click.
    // The next press, over the view or outside it, forgets its files, so a
    // later in-app drag cannot drop them either (a system file drag sends
    // no press).
    let ask_center = bounds(&s, ASK_ID, cx).center();
    let outside = gpui_kit::point(gpui_kit::px(10.), ask_center.y);
    for press_at in [ask_center, outside] {
        use gpui_kit::{ExternalPaths, FileDropEvent, Modifiers, MouseButton};
        let files_over = |cx: &mut TestAppContext| {
            let view = view(&s, cx);
            cx.read(|cx| view.read(cx).has_files_over())
        };
        let mut visual = gpui_kit::VisualTestContext::from_window(s.handle, cx);
        visual.simulate_event(FileDropEvent::Entered {
            position: ask_center,
            paths: ExternalPaths(vec![file.clone()].into()),
        });
        visual.simulate_event(FileDropEvent::Exited);
        assert!(files_over(cx), "the drag was over the view");
        let mut visual = gpui_kit::VisualTestContext::from_window(s.handle, cx);
        visual.simulate_mouse_down(press_at, MouseButton::Left, Modifiers::default());
        assert!(!files_over(cx), "a press forgets the files");
        let mut visual = gpui_kit::VisualTestContext::from_window(s.handle, cx);
        visual.simulate_mouse_up(press_at, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    }
    assert_eq!(turn_ids(&s, cx).len(), 3);
}

/// An Ask delete of the open note (`FileOp::Deleted` from the shared Ask
/// session) empties the note's group and keeps the Ask thread and its
/// turns, as the terminal app does.
#[gpui_kit::test]
fn deleting_the_open_note_keeps_the_ask_thread(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, started) = ready(cx, &rt, Stub::with(Vec::new()));
    ask(&started, &rt, "why?", cx);
    assert_eq!(open_note(&started, cx), Some(path("a.md")));
    rt.block_on(v.vault.delete_note(&path("a.md"))).unwrap();
    send(
        &started,
        AppMessage::FileOp(FileOp::Deleted(path("a.md"))),
        cx,
    );
    cx.run_until_parked();
    assert_eq!(turn_ids(&started, cx).len(), 1);
    assert_eq!(selected(&started, cx).as_deref(), Some("why?"));
    // The group lets the note go, so nothing saves to the removed path.
    assert_eq!(open_note(&started, cx), None);
    let session_path = cx.read(|cx| {
        started
            .workspace
            .read(cx)
            .active_state()
            .notes
            .as_ref()
            .map(|h| h.session.path().clone())
    });
    assert!(
        session_path.as_ref().is_none_or(|p| p.is_root_or_empty()),
        "{session_path:?}"
    );
}
