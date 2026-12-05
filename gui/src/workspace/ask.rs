//! The **Ask workspace** (M7c G10a/b, ADR-0053): the view ASK, one
//! view in a slot (right by default, `view_registry`'s `home_right`) that
//! shows the **Thread** with the selected turn's sources and the **Source
//! reader** folded in (CONTEXT.md: **Ask workspace**, **Thread**, **Turn**,
//! **Sources view**, **Source reader**). The thread model and its rules are
//! the logic's (`kimun_notes::ask::Thread`, `ask::jobs`, `ask::save`,
//! `logic::ask_flow::AskFlow`); this file draws it and drives it.
//!
//! **The view.** The turns, oldest first, in one scrolling column: each
//! turn's question, then its answer, or a status line while it is pending
//! (`Thinking…`) or failed (the message and a Retry button). The selected
//! turn carries the selected state, and only its question line shows the
//! selected fill. Each answered turn has a footer: Copy, Save as note,
//! Save to the wiki (in a vault with a wiki only), Regenerate and, with
//! sources, an `N sources` toggle; each acts on
//! its own turn (it selects it first). Under the turns sits the composer
//! (a textarea that grows to six lines, then scrolls) with Send. There is no actions row: New is the `+`
//! button in the slot header, left of the `⋯` (drawn by the workspace,
//! `view_menu::view_header_button`), and the slot menu starts with New
//! conversation, Ingest… and, in a wiki vault, Lint wiki, then the shared
//! Zoom, Move view… and Close slot (`view_menu`). The commands are enabled
//! by the TUI's rule (`sync_actions`): Send needs an Ask engine and a
//! question, the turn actions a turn; Regenerate and New also need the
//! Ask engine (the leader gates them so).
//!
//! **Sources, beside or instead.** The toggle (or `s` on the turn list,
//! leader `a o`, a citation) opens the selected turn's sources: the
//! [`super::ask_sources`] list and its reader. In a wide slot (zoomed, or
//! [`WIDE_REMS`] and up) they are a pane at the view's right, the Thread
//! beside them. In a narrow slot they replace the Thread (drill-in): a
//! back header, and Esc once the reader is back, go up. The part follows
//! the selected turn (`AskFlow`, the one record) and stays open across
//! selection moves until toggled shut.
//!
//! **Answers** are drawn by the shared answer rules (`kimun_notes::ask::
//! markdown`, the TUI's too, over the editor's markdown model; mapped by
//! [`answer_lines`]), once, when the answer lands: code lines in the monospace face,
//! headings semibold, quotes muted, and on ordinary lines bold, italic and
//! struck-through runs with their sigils hidden and inline code verbatim on
//! a tint; the `[n]` citations in the accent colour. A citation that names
//! one of the turn's sources is a link (a pointing hand over it): a click
//! selects the turn, expands its sources and opens the reader on that
//! source (the TUI's `click_turns`, the reader entered from a citation).
//!
//! **Pasted text** (spec Q17, the TUI's rules in `kimun_notes::ask::paste`).
//! A paste keeps every line, its endings made LF. A paste of more than 500
//! characters is a chip, an atomic inline token labelled `pasted 2,400
//! characters`: Backspace or a click removes it, and its full text goes
//! with the question as a pasted block. With a chip the typed text is
//! always a question, never `ingest` or `lint`. The turn shows the chip,
//! never the pasted text.
//!
//! **Keys** (the TUI's). The composer: Enter sends; Shift+Enter adds a line;
//! Escape gives the turn list the keyboard; with the composer empty,
//! Up/Down move the selection; PageUp/PageDown scroll the turns. The turn list: Up/Down (k/j) move the
//! selection, PageUp/PageDown/Home/End scroll, i or / go back to the
//! composer, s expands (or shuts) the sources and gives their list the
//! keyboard, y copies, e saves as a note, r regenerates; Escape gives the
//! composer the keyboard back (never leaving the slot, so never a zoom).
//! The sources list's own keys are [`super::ask_sources`]'.
//!
//! **The Action group card.** An answer that proposes note actions shows a
//! card under it: a checkbox row for each item (text from the shared label),
//! the hidden-count line, and the buttons: `Apply N changes` (`Applying…`
//! while it runs) and `Dismiss`. While the turn list has the keyboard, the
//! selected turn's open group shows a digit beside each of its first nine
//! rows and `1` to `9` tick a row, `c` applies, `x` dismisses; a click does
//! the same (rows 10 to 15 have no digit, so they take a click).
//! The run is the shared `ask::session`'s: after it each row shows its state
//! word, open notes reload and the file tree updates. Regenerate waits while
//! the group runs.
//!
//! **The empty thread** shows an intro text and two starter buttons. **New
//! conversation** keeps the cleared thread for **Undo** (a toast) until a
//! turn starts. A right click on an answer opens its context menu. Answers
//! draw list items with bullets or numbers.
//!
//! **Asking.** Send pushes a pending turn and spawns the logic's ask job on
//! tokio; its `AppMessage::Ask(AnswerReady)` completes or fails the turn
//! (a stale id is dropped by `Thread`). Regenerate rewinds the selected
//! turn and asks again. Both follow the bottom: a new turn, and an answer
//! that lands on the selected turn, scroll into view.
//!
//! **The workspace's side** (below): ASK is shown and hidden like any view
//! (rail, leader, side toggles, presets, the saved layout); it never
//! replaces the editor area, so the open note stays open and untouched
//! while Ask shows. The rail entry is capability-gated (an AI provider set
//! up in `llm.toml`); losing the capability keeps the view readable, asking
//! disabled. The thread lives in memory for the vault session, one at a
//! time, shown or not.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{
    Enter, Escape, InlineToken, InlineTokenClickEvent, InputContent, InputEvent, InputToken,
    MoveDown, MovePageDown, MovePageUp, MoveUp, Paste, Textarea, TextareaState,
};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, ClipboardItem, Context, DragMoveEvent, ElementId,
    Entity, EntityInputHandler as _, EventEmitter, ExternalPaths, FocusHandle, Focusable,
    FontStyle, FontWeight, HighlightStyle, InteractiveElement as _, InteractiveText, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _, Render, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, StrikethroughStyle, Styled as _,
    StyledText, Subscription, Task, Window, div, point, px, rems,
};
use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;
use kimun_core::system::SystemPath;
use kimun_notes::agent::context::Coverage;
use kimun_notes::agent::llm::Usage;
use kimun_notes::ask::actions::{APP_ACTOR, ActionGroup, GroupState, agent_actor, hidden_note};
use kimun_notes::ask::availability::{self, AgentState, AskAvailability, LlmFile};
use kimun_notes::ask::diff::{DiffLine, card_lines};
use kimun_notes::ask::engine::AskEngine;
use kimun_notes::ask::ingest::{IngestArg, IngestStart};
use kimun_notes::ask::lint::LintError;
use kimun_notes::ask::save::SaveTarget;
use kimun_notes::ask::session::{self, Typed};
use kimun_notes::ask::task::{self, TASK_DRAFT, parse_task};
use kimun_notes::ask::{AskSource, Thread, Turn, TurnStatus, markdown, paste, save};
use kimun_notes::logic::clip_flow::read_declaration;
use kimun_notes::logic::input::{Key, KeyInput, Mods};
use kimun_notes::logic::layout_tree::{Focus, Leaf};
use kimun_notes::logic::leader_route::AskStep;
use kimun_notes::logic::message::{AppTx, AskData};
use kimun_notes::logic::nav::DrawerView;
use kimun_notes::logic::view_registry::{self, Caps};

use super::ask_line::SelectableLine;
use super::ask_sources::SourcesView;
use super::note::Closing;
use super::route::NO_WORKSPACE;
use super::tree_view::{SlotAware, SlotContext};
use super::{ToastAction, Workspace};
use crate::input;
use crate::scroll_pane::scroll_frame;
use crate::tasks;
use crate::theme;

mod footer;

use footer::answer_menu;

/// Said when an ingest is asked for while a turn or a group runs.
pub(crate) const BUSY: &str = session::BUSY;

/// The flash when several files are dropped on the view at once.
pub(crate) const ONE_SOURCE: &str =
    "Ask reads one source at a time, so it reads the first file only.";

/// The wiki read ended without an answer (its task was dropped).
const WIKI_READ_STOPPED: &str = "Kimün could not read the wiki declaration.";

/// Element ids, for tests.
pub(crate) const ASK_ID: &str = "ask";
pub(crate) const TURNS_ID: &str = "ask-turns";
pub(crate) const COMPOSER_ID: &str = "ask-composer";
pub(crate) const SEND_ID: &str = "ask-send";
pub(crate) const NEW_ID: &str = "ask-new";
/// The empty thread's block, and its two starter buttons.
pub(crate) const EMPTY_ID: &str = "ask-empty";
pub(crate) const EMPTY_INGEST_ID: &str = "ask-empty-ingest";
pub(crate) const EMPTY_LINT_ID: &str = "ask-empty-lint";
/// The part the sources toggle expands.
pub(crate) const SOURCES_PART_ID: &str = "ask-sources-part";

/// The element id of the turn `id`.
pub(crate) fn turn_element_id(id: u64) -> SharedString {
    format!("ask-turn:{id}").into()
}

/// The element id of the composer chip whose token id is `token`.
pub(crate) fn chip_element_id(token: &str) -> SharedString {
    format!("ask-chip-{token}").into()
}

/// The element id of the question line of the turn `id`.
pub(crate) fn turn_question_id(id: u64) -> SharedString {
    format!("ask-question-{id}").into()
}

/// The element id of the turn `id`'s footer `Copy` button.
pub(crate) fn footer_copy_id(id: u64) -> SharedString {
    format!("ask-copy-{id}").into()
}

/// The element id of the turn `id`'s footer `Save as note` button.
pub(crate) fn footer_save_id(id: u64) -> SharedString {
    format!("ask-save-{id}").into()
}

/// The element id of the turn `id`'s footer `Save to the wiki` button.
pub(crate) fn footer_save_wiki_id(id: u64) -> SharedString {
    format!("ask-save-wiki-{id}").into()
}

/// The element id of the turn `id`'s footer `Regenerate` button.
pub(crate) fn footer_regenerate_id(id: u64) -> SharedString {
    format!("ask-regenerate-{id}").into()
}

/// The element id of the turn `id`'s `N sources` button.
pub(crate) fn sources_toggle_id(id: u64) -> SharedString {
    format!("ask-sources-toggle-{id}").into()
}

/// The `N sources` button's label.
pub(crate) fn sources_label(n: usize) -> SharedString {
    if n == 1 {
        "1 source".into()
    } else {
        format!("{n} sources").into()
    }
}

/// The element id of the turn `id`'s Action group card.
pub(crate) fn card_id(id: u64) -> SharedString {
    format!("ask-card:{id}").into()
}

/// The element id of item `index` of the turn `id`'s card.
pub(crate) fn card_row_id(id: u64, index: usize) -> SharedString {
    format!("ask-card-row:{id}:{index}").into()
}

/// The element id of the open/closed mark of item `index` of the turn `id`'s
/// card: the click target that opens or closes the item's list.
pub(crate) fn card_mark_id(id: u64, index: usize) -> SharedString {
    format!("ask-card-mark:{id}:{index}").into()
}

/// The element id of detail line `line` of item `index` of the turn `id`'s card.
pub(crate) fn card_detail_id(id: u64, index: usize, line: usize) -> SharedString {
    format!("ask-card-detail:{id}:{index}:{line}").into()
}

/// The element id of line `line` of the diff under item `index` of the turn
/// `id`'s card. The note on lines left out has the line number after the last.
pub(crate) fn card_diff_id(id: u64, index: usize, line: usize) -> SharedString {
    format!("ask-card-diff:{id}:{index}:{line}").into()
}

/// The element id of the Switch control of item `index` of the turn `id`'s
/// card: it moves the item between the wiki and the user's notes.
pub(crate) fn card_switch_id(id: u64, index: usize) -> SharedString {
    format!("ask-card-switch:{id}:{index}").into()
}

/// The element id of the line that names the note made from the same
/// source as item `index` of turn `id`.
pub(crate) fn card_duplicate_id(id: u64, index: usize) -> SharedString {
    format!("ask-card-duplicate:{id}:{index}").into()
}

/// The element id of the Append instead action under item `index` of turn
/// `id`.
pub(crate) fn card_append_id(id: u64, index: usize) -> SharedString {
    format!("ask-card-append:{id}:{index}").into()
}

/// The element id of the turn `id`'s hidden-count line.
pub(crate) fn card_hidden_id(id: u64) -> SharedString {
    format!("ask-card-hidden:{id}").into()
}

/// The element id of the turn `id`'s note on an unticked delete.
pub(crate) fn card_delete_hint_id(id: u64) -> SharedString {
    format!("ask-card-delete-hint:{id}").into()
}

/// The element id of the key hint of item `index` of the turn `id`'s card.
pub(crate) fn card_key_id(id: u64, index: usize) -> SharedString {
    format!("ask-card-key:{id}:{index}").into()
}

/// The text of the card's apply button while the group runs.
pub(crate) const APPLYING: &str = "Applying…";

/// The apply button's label: how many ticked changes it applies.
pub(crate) fn apply_label(ticked: usize) -> SharedString {
    match ticked {
        1 => "Apply 1 change".into(),
        n => format!("Apply {n} changes").into(),
    }
}

/// The element id of the turn `id`'s apply button.
/// The estimate card of a task that waits for approval, and its buttons.
pub(crate) fn task_estimate_id(id: u64) -> SharedString {
    format!("ask-task-estimate-{id}").into()
}

pub(crate) fn task_approve_id(id: u64) -> SharedString {
    format!("ask-task-approve-{id}").into()
}

pub(crate) fn task_cancel_id(id: u64) -> SharedString {
    format!("ask-task-cancel-{id}").into()
}

pub(crate) fn card_confirm_id(id: u64) -> SharedString {
    format!("ask-card-confirm:{id}").into()
}

/// The element id of the turn `id`'s `Dismiss` button.
pub(crate) fn card_dismiss_id(id: u64) -> SharedString {
    format!("ask-card-dismiss:{id}").into()
}

/// The element id of the finished turn `id`'s `Undo` button.
pub(crate) fn card_undo_id(id: u64) -> SharedString {
    format!("ask-card-undo:{id}").into()
}

/// The element id of what the undo of turn `id`'s group did.
pub(crate) fn card_undo_note_id(id: u64) -> SharedString {
    format!("ask-card-undo-note:{id}").into()
}

/// The element id of the failed turn `id`'s Retry button.
pub(crate) fn retry_id(id: u64) -> SharedString {
    format!("ask-retry-{id}").into()
}

/// The element id of the usage line under the turn `id`'s agent answer,
/// named by its text.
pub(crate) fn turn_usage_id(id: u64) -> SharedString {
    format!("ask-turn-usage:{id}").into()
}

/// The element id of the coverage line under the turn `id`'s answer: how much
/// of a long ingest source the model read. Named by its text.
pub(crate) fn turn_coverage_id(id: u64) -> SharedString {
    format!("ask-turn-coverage:{id}").into()
}

/// The element id of the turn `id`'s status line (pending or failed),
/// named by its text.
pub(crate) fn turn_status_id(id: u64) -> SharedString {
    format!("ask-turn-status:{id}").into()
}

/// The element id of the turn `id`'s answer, named by the text it shows.
pub(crate) fn turn_answer_id(id: u64) -> SharedString {
    format!("ask-turn-answer:{id}").into()
}

/// The element id of line `line` (0-based) of the turn `id`'s answer.
pub(crate) fn answer_line_id(id: u64, line: usize) -> ElementId {
    ElementId::NamedInteger(format!("ask-answer-line:{id}").into(), line as u64)
}

/// The element id of the selectable wrapper of line `line` of the turn
/// `id`'s answer ([`SelectableLine`]).
pub(crate) fn answer_selection_id(id: u64, line: usize) -> ElementId {
    ElementId::NamedInteger(format!("ask-answer-text:{id}").into(), line as u64)
}

/// The element id of the text cell of list item `line` of the turn `id`'s
/// answer (right of its marker).
pub(crate) fn answer_item_id(id: u64, line: usize) -> ElementId {
    ElementId::NamedInteger(format!("ask-answer-item:{id}").into(), line as u64)
}

/// Where line `line` of the turn `id`'s answer comes among the selectable
/// lines of the window: turns in the order they were asked (ids grow), each
/// answer's lines top to bottom.
fn answer_line_order(id: u64, line: usize) -> u64 {
    (id << 24) | (line as u64 & 0xff_ffff)
}

/// The answer menu's items: the mouse selection, or the whole answer.
pub(crate) const COPY_SELECTION: &str = "Copy selection";
pub(crate) const COPY_ANSWER: &str = "Copy answer";

/// The composer's accessible name.
pub(crate) const COMPOSER_TITLE: &str = "Ask a question";
/// The most lines the composer grows to before it scrolls.
const COMPOSER_ROWS: usize = 6;
/// The composer's placeholder while the agent can answer. It names the
/// newline key (the TUI's hint row does too).
pub(crate) const COMPOSER_PLACEHOLDER: &str =
    "Ask a question, or type ingest and a URL, a note or a file path. Shift+Enter adds a line";
/// What the empty thread and the composer's placeholder say when nothing
/// can answer and no other reason is known: Ask needs an AI provider.
pub(crate) const NO_PROVIDER: &str = availability::ASK_NEEDS_PROVIDER;
/// What the empty thread says.
pub(crate) const EMPTY_INTRO: &str =
    "Ask a question about your notes. Answers cite the notes they come from.";
/// The toast New conversation shows.
pub(crate) const CLEARED: &str = "Conversation cleared";
/// The undo toast's button.
pub(crate) const UNDO: &str = "Undo";
/// The empty thread's starter buttons.
const EMPTY_INGEST_LABEL: &str = "Ingest a page or note";
const EMPTY_LINT_LABEL: &str = "Lint wiki";
/// A pending turn's status line.
pub(crate) const THINKING: &str = "Thinking…";
/// A failed turn's button, and its tooltip.
const RETRY_LABEL: &str = "Retry";
const RETRY_TIP: &str = "Retry (r)";
/// The drill-in header's button.
const BACK_LABEL: &str = "Back to answers";
/// The flash after a copy (the TUI's).
pub(crate) const COPIED: &str = "answer copied";

/// The turn list's accessible name (the TUI's hint word for it).
const TURNS_LABEL: &str = "Turns";
/// The sources pane's width beside the Thread (wide layout).
const SOURCES_PANE_REMS: f32 = 26.0;
/// The slot width from which the sources sit beside the Thread; under it
/// they take the whole view (drill-in).
pub(crate) const WIDE_REMS: f32 = 48.0;
/// The drill-in header's back button.
pub(crate) const BACK_ID: &str = "ask-sources-back";
/// The width of a list item's marker cell, in rems.
const LIST_MARKER_REMS: f32 = 1.5;
/// How far each nesting level indents a list item's row, in rems.
const LIST_STEP_REMS: f32 = 1.25;
/// How much of a page a PageUp/PageDown keeps in view, in rems (two lines).
const PAGE_OVERLAP_REMS: f32 = 2.75;

// ---- An answer's lines ---------------------------------------------------------

/// The block role of one line of an answer (the shared answer rules',
/// `kimun_notes::ask::markdown`, the TUI's too).
pub(crate) use kimun_notes::ask::markdown::BlockKind as LineKind;
/// The inline style of a run of an answer line's shown text (the shared
/// rules'; they combine).
pub(crate) use kimun_notes::ask::markdown::SpanStyle as RunStyle;

/// The marker of a list item, as written (the shared answer rules').
pub(crate) use kimun_notes::ask::markdown::ListMarker;

/// One line of an answer as the Thread draws it, from the shared
/// [`markdown::AnswerLine::shown`] with the text made shareable: the text shown (emphasis
/// sigils removed, a list item's prefix cut), its role, its styled runs (byte ranges into `text`, in
/// order, not overlapping; plain text has none), and each `[n]` citation's
/// range in `text` with its `n`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DrawnLine {
    pub(crate) text: SharedString,
    pub(crate) kind: LineKind,
    pub(crate) runs: Vec<(Range<usize>, RunStyle)>,
    pub(crate) citations: Vec<(Range<usize>, usize)>,
    /// The list marker cut from `text` and the item's depth (from 0), for a
    /// list item; the Thread draws it in its own cell, so a wrapped line
    /// hangs under the item text.
    pub(crate) list: Option<(ListMarker, usize)>,
    /// The cut prefix as written (indent, marker, space), `""` for a line
    /// that is no list item: the accessible name puts it back.
    pub(crate) prefix: SharedString,
}

/// `answer` split into the lines the Thread draws, by the shared answer
/// rules (`ask::markdown::parse_answer`: the editor's markdown model, one
/// buffer-aware pass, so fences, setext headings, lazy quotes and list
/// items resolve as in the editor): this only lays their spans end to end
/// and cuts a list item's prefix ([`markdown::ShownLine::without_list_marker`]).
/// Code, heading and quote lines are verbatim in their role; on ordinary
/// lines the hidden emphasis sigils are left out, inline code is verbatim
/// (backticks included, never a citation), and every `[n]` citation is
/// marked.
pub(crate) fn answer_lines(answer: &str) -> Vec<DrawnLine> {
    markdown::parse_answer(answer)
        .iter()
        .map(|line| {
            let shown = line.shown(answer);
            let prefix = shown.list_prefix().to_string().into();
            let cut = shown.without_list_marker();
            DrawnLine {
                text: cut.text.into(),
                kind: cut.kind,
                runs: cut.runs,
                citations: cut.citations,
                list: cut.list.map(|item| (item.marker, item.depth)),
                prefix,
            }
        })
        .collect()
}

/// The answer's accessible name: the lines joined, each list item's prefix
/// put back as written (the drawn text has none).
pub(crate) fn answer_label(lines: &[DrawnLine]) -> SharedString {
    lines
        .iter()
        .map(|line| format!("{}{}", line.prefix, line.text))
        .collect::<Vec<_>>()
        .join("\n")
        .into()
}

/// One line's links: each citation's range in the shown text and its `n`.
type Links = Rc<[(Range<usize>, usize)]>;

/// A done turn's answer as the Thread draws it, made once when the answer
/// landed (never in a frame): its lines, each line's citations that name
/// one of the turn's sources (the links), and the whole shown text, list
/// markers included (the answer's accessible name).
struct DrawnAnswer {
    lines: Vec<DrawnLine>,
    links: Vec<Links>,
    label: SharedString,
}

impl DrawnAnswer {
    fn of(turn: &Turn) -> Self {
        let lines = answer_lines(&turn.answer);
        let links = lines
            .iter()
            .map(|line| {
                line.citations
                    .iter()
                    .filter(|(_, n)| turn.source_for_citation(*n).is_some())
                    .cloned()
                    .collect()
            })
            .collect();
        let label = answer_label(&lines);
        Self {
            lines,
            links,
            label,
        }
    }
}

// ---- The view ------------------------------------------------------------------

/// Which view-wide actions can run now (the TUI's `sync_actions`, plus the
/// Ask engine for New). Regenerate is per turn: [`AskView::regenerate_check`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Actions {
    pub(crate) send: bool,
    pub(crate) new: bool,
    /// Why New is off: no Ask engine, or Ask is busy (a run that is
    /// still going needs its turn to send the reload of the notes it
    /// changes).
    pub(crate) new_tip: Option<&'static str>,
    /// Lint and Ingest: an Ask engine, and no turn or group running.
    pub(crate) run: bool,
    /// What the Lint and Ingest tooltip says: Ask is busy, else why
    /// nothing can answer.
    pub(crate) run_tip: Option<&'static str>,
}

/// What the Thread asks of the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AskEvent {
    /// Copy the selected turn's answer.
    Copy,
    /// Save the selected turn as a note (the create dialog).
    Save,
    /// Escape on the turn list: the composer gets the keyboard back
    /// (the workspace's one door for it, `focus_ask_composer`).
    Dismiss,
    /// The empty thread's Ingest button (the workspace's Ingest step).
    Ingest,
    /// The empty thread's Lint wiki button (the workspace's Lint step).
    Lint,
    /// The selection may have moved (a key, a click, a question sent, a
    /// regenerate), and a click on a citation names the source `[n]` of
    /// the selected turn: the Sources view follows.
    Input(Option<usize>),
    /// A plain message for the user (the flash): a Lint run in a vault
    /// that has no wiki.
    Notice(String),
    /// A turn started, so the kept thread is gone: the Undo toast goes too.
    UndoExpired,
}

/// Where the keyboard goes when the view gets it (the TUI's
/// `ThreadFocus`, plus the sources part).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Want {
    Composer,
    Turns,
    Sources,
}

/// The Ask view. See the module docs.
pub(crate) struct AskView {
    thread: Thread,
    /// The Ask engine while one can answer (the in-app agent); `None`
    /// disables the composer, never the thread.
    engine: Option<AskEngine>,
    /// The vault the questions are about. The ask job builds the vault
    /// context of the thread from it.
    vault: Arc<NoteVault>,
    /// Why nothing can answer now (the TUI's words), `None` when the agent
    /// can: the disabled Send and Regenerate say it.
    unavailable: Option<&'static str>,
    /// The question box: several lines, Enter sends and Shift+Enter adds a
    /// line. A long paste sits in it as a chip, an atomic inline token.
    pub(crate) composer: Entity<TextareaState>,
    /// The full text of each chip in the composer, by token id. An entry
    /// whose chip was deleted stays until the next send, so an undo that
    /// brings the chip back finds its text.
    pasted: HashMap<SharedString, String>,
    /// The number of the next chip's token id.
    next_paste: u64,
    /// Whether the composer held non-blank text at its last change: the one
    /// thing of its text the Thread draws (Send's state).
    composer_has_text: bool,
    /// The composer's placeholder now: the prompt, or why nothing can
    /// answer (set in `render`, which has the window the input state needs).
    placeholder: &'static str,
    turns_focus: FocusHandle,
    /// What takes the keyboard when the view gets it: the composer (while
    /// the agent can answer), the turn list, or the sources part (while it
    /// is drawn).
    want: Want,
    scroll: ScrollHandle,
    /// The selected turn's sources and reader (the workspace makes it over
    /// the vault), drawn in place under the selected turn while open.
    sources: Option<Entity<SourcesView>>,
    sources_open: bool,
    /// Whether the slot is wide enough for the sources beside the Thread
    /// (the workspace says, each time it draws the slot).
    wide: bool,
    /// Each done turn's answer as drawn, by turn id: made once when the
    /// answer landed, dropped when the turn is asked again or the thread
    /// cleared.
    answers: HashMap<u64, DrawnAnswer>,
    /// The thread New conversation cleared, kept for Undo until a turn starts.
    cleared: Option<(Thread, HashMap<u64, DrawnAnswer>)>,
    tx: AppTx,
    /// Whether the vault declares a wiki, as the last read found it: read
    /// when the view opens, and again on each Lint request.
    wiki: bool,
    /// The reads under way (each lands on its own: a refresh never drops
    /// a lint request's read). Emptied when the last one lands.
    _wiki_reads: Vec<Task<()>>,
    wiki_pending: usize,
    /// The files dragged from the system while they are over the view, so
    /// the release can ingest them (see [`Self::release_files`]).
    files_over: Option<Vec<std::path::PathBuf>>,
    _composer_events: Subscription,
}

impl EventEmitter<AskEvent> for AskView {}

impl AskView {
    pub(crate) fn new(
        tx: AppTx,
        vault: Arc<NoteVault>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(COMPOSER_PLACEHOLDER)
                .submit_on_enter(true)
                .auto_grow(1, COMPOSER_ROWS)
        });
        // Send's enabled state follows whether the text is blank, so only
        // that flipping redraws the Thread: a keystroke in a long
        // conversation must not rebuild every turn and answer line.
        let composer_events = cx.subscribe(&composer, |this, composer, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let has_text = !composer.read(cx).value().trim().is_empty();
            if std::mem::replace(&mut this.composer_has_text, has_text) != has_text {
                cx.notify();
            }
        });
        let mut view = Self {
            thread: Thread::default(),
            engine: None,
            vault,
            unavailable: availability::ask_unavailable_message(AgentState::Missing),
            composer,
            pasted: HashMap::new(),
            next_paste: 0,
            composer_has_text: false,
            placeholder: COMPOSER_PLACEHOLDER,
            turns_focus: cx.focus_handle(),
            want: Want::Composer,
            scroll: ScrollHandle::new(),
            sources: None,
            sources_open: false,
            wide: false,
            answers: HashMap::new(),
            cleared: None,
            tx,
            wiki: false,
            _wiki_reads: Vec::new(),
            wiki_pending: 0,
            files_over: None,
            _composer_events: composer_events,
        };
        view.read_wiki(false, cx);
        view
    }

    /// Read the wiki declaration off the UI thread and cache whether the
    /// vault has one. With `then_lint`, a vault with a wiki then starts a
    /// Lint run, and any other vault gets the plain message (a broken
    /// declaration, the vault's own words).
    fn read_wiki(&mut self, then_lint: bool, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let read = tokio::spawn(async move { read_declaration(&vault).await });
        self.wiki_pending += 1;
        self._wiki_reads.push(cx.spawn(async move |this, cx| {
            let read = read
                .await
                .unwrap_or_else(|_| Err(WIKI_READ_STOPPED.to_string()));
            this.update(cx, |view, cx| {
                view.wiki_pending -= 1;
                if view.wiki_pending == 0 {
                    view._wiki_reads.clear();
                }
                view.wiki_read(read, then_lint, cx)
            })
            .ok();
        }));
    }

    /// Read the declaration again, off the UI thread: the vault's wiki may
    /// have changed (applied in Preferences, or by other means).
    pub(crate) fn refresh_wiki(&mut self, cx: &mut Context<Self>) {
        self.read_wiki(false, cx);
    }

    /// Whether every wiki read has landed (tests).
    #[cfg(test)]
    pub(crate) fn wiki_settled(&self) -> bool {
        self.wiki_pending == 0
    }

    fn wiki_read(&mut self, read: Result<bool, String>, then_lint: bool, cx: &mut Context<Self>) {
        let declared = matches!(read, Ok(true));
        if std::mem::replace(&mut self.wiki, declared) != declared {
            cx.notify();
        }
        if !then_lint {
            return;
        }
        match read {
            Ok(true) => self.submit_lint(cx),
            Ok(false) => cx.emit(AskEvent::Notice(LintError::NoWiki.to_string())),
            Err(message) => cx.emit(AskEvent::Notice(message)),
        }
    }

    /// Lint the wiki (the button, leader `a l`): the declaration is read
    /// again first, so a wiki declared since the view opened is found.
    pub(crate) fn lint(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            cx.emit(AskEvent::Notice(BUSY.to_string()));
            return;
        }
        self.read_wiki(true, cx);
    }

    /// Start the Lint turn (the shared `session::submit_lint`).
    fn submit_lint(&mut self, cx: &mut Context<Self>) {
        if self.busy()
            || session::submit_lint(
                &mut self.thread,
                self.engine.as_ref(),
                Some(&self.vault),
                &self.tx,
            ) != session::LintStart::Started
        {
            return;
        }
        self.drop_cleared(cx);
        self.selection_moved(cx);
    }

    /// Start `ingest <arg>` (the chooser's pick, the shared
    /// `session::submit_ingest_start`): the turn shows at once, and the vault
    /// says how it begins (`AskData::IngestStart`). Busy or without an Ask engine
    /// it says so instead.
    pub(crate) fn ingest(&mut self, arg: IngestArg, cx: &mut Context<Self>) {
        if self.busy() {
            cx.emit(AskEvent::Notice(BUSY.to_string()));
            return;
        }
        if !session::submit_ingest_start(
            &mut self.thread,
            self.engine.as_ref(),
            Some(&self.vault),
            arg,
            &self.tx,
        ) {
            return;
        }
        self.drop_cleared(cx);
        self.selection_moved(cx);
    }

    /// Files dropped on the view: the first one starts the same ingest as a
    /// typed `ingest <path>` ([`Self::ingest`] with `IngestArg::File`, and
    /// the shared `plan_start` reads it). Ask reads one source at a time, so
    /// more files flash [`ONE_SOURCE`]. A file that is not text fails its
    /// start turn with core's plain message.
    pub(crate) fn drop_files(&mut self, paths: &[std::path::PathBuf], cx: &mut Context<Self>) {
        // The platform hands over absolute paths.
        let Some(file) = paths.first().and_then(|p| SystemPath::try_absolute(p).ok()) else {
            return;
        };
        if paths.len() > 1 && !self.busy() {
            cx.emit(AskEvent::Notice(ONE_SOURCE.to_string()));
        }
        self.ingest(IngestArg::File(file), cx);
    }

    /// Whether a system file drag's files are remembered (tests).
    #[cfg(test)]
    pub(crate) fn has_files_over(&self) -> bool {
        self.files_over.is_some()
    }

    /// A mouse release: when the system's file drag was last over the view
    /// and is still live, the files drop here. A drag that left the window
    /// is no longer live, so its stale files are forgotten.
    fn release_files(&mut self, cx: &mut Context<Self>) {
        let Some(paths) = self.files_over.take() else {
            return;
        };
        if cx.has_active_drag() {
            self.drop_files(&paths, cx);
        }
    }

    /// The vault answered the start turn `turn_id` (the shared
    /// `session::handle_ingest_start`): a card, or the follow-up at once.
    pub(crate) fn ingest_started(
        &mut self,
        turn_id: u64,
        start: Result<IngestStart, String>,
        cx: &mut Context<Self>,
    ) {
        session::handle_ingest_start(
            &mut self.thread,
            self.engine.as_ref(),
            Some(&self.vault),
            turn_id,
            start,
            &self.tx,
        );
        // A first card settles the turn with its text: draw it, as a landed
        // answer is drawn.
        if let Some(turn) = self.turn(turn_id)
            && matches!(turn.status, TurnStatus::Done)
        {
            let drawn = DrawnAnswer::of(turn);
            self.answers.insert(turn_id, drawn);
        }
        self.follow_selected();
        cx.notify();
    }

    /// Whether a turn waits for its answer or an action group runs.
    fn busy(&self) -> bool {
        self.thread.busy()
    }

    /// A Lint turn without a job (tests: the answer is sent by hand).
    #[cfg(test)]
    pub(crate) fn begin_lint_turn(&mut self) -> u64 {
        self.thread.ask_lint()
    }

    /// Fold `sources` (the workspace's, over the vault) in: drawn beside
    /// the Thread, or in place of it, while open.
    pub(crate) fn set_sources(&mut self, sources: Entity<SourcesView>, cx: &mut Context<Self>) {
        self.sources = Some(sources);
        cx.notify();
    }

    /// Whether the sources part is expanded (drawn when the selected turn
    /// has sources). Tests.
    #[cfg(test)]
    pub(crate) fn sources_open(&self) -> bool {
        self.sources_open
    }

    /// Whether the sources part is drawn: expanded, and the selected turn
    /// answered with sources.
    pub(crate) fn sources_drawn(&self) -> bool {
        self.sources_open
            && self.sources.is_some()
            && self.thread.selected().is_some_and(has_sources)
    }

    /// Expand the sources part, its list to get the keyboard when the view
    /// does (leader `a o`).
    pub(crate) fn open_sources(&mut self, cx: &mut Context<Self>) {
        self.sources_open = true;
        self.want = Want::Sources;
        cx.notify();
    }

    /// Expand the sources part without moving the keyboard (a citation).
    fn reveal_sources(&mut self, cx: &mut Context<Self>) {
        self.sources_open = true;
        cx.notify();
    }

    /// The toggle, `s` on the turn list: expand the part and give its list
    /// the keyboard, or shut it (the turn list keeps or gets the keyboard).
    pub(super) fn toggle_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sources_open {
            self.sources_open = false;
            self.focus_turns(window, cx);
        } else if self.thread.selected().is_some_and(has_sources) {
            self.open_sources(cx);
            let handle = self.focus_handle(cx);
            window.focus(&handle, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn thread(&self) -> &Thread {
        &self.thread
    }

    /// Whether the turn `id`'s answer is drawn (tests).
    #[cfg(test)]
    pub(crate) fn has_drawn_answer(&self, id: u64) -> bool {
        self.answers.contains_key(&id)
    }

    #[cfg(test)]
    pub(crate) fn has_engine(&self) -> bool {
        self.engine.is_some()
    }

    /// The Ask capability changed: `engine` answers from now on (`None`:
    /// nothing can be asked; the thread stays readable), and `unavailable`
    /// says why not.
    pub(crate) fn set_engine(
        &mut self,
        engine: Option<AskEngine>,
        unavailable: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        self.engine = engine;
        self.unavailable = unavailable;
        cx.notify();
    }

    /// Why nothing can answer, for the empty thread and the composer's
    /// placeholder: the reason set with the Ask engine (a broken `llm.toml`
    /// names the file), else [`NO_PROVIDER`].
    fn unavailable_text(&self) -> &'static str {
        self.unavailable.unwrap_or(NO_PROVIDER)
    }

    /// Whether the vault declares a wiki (Lint wiki is offered).
    pub(crate) fn wiki(&self) -> bool {
        self.wiki
    }

    /// The composer's text.
    pub(crate) fn composer_text(&self, cx: &App) -> String {
        self.composer.read(cx).value().to_string()
    }

    /// The chip of each pasted block in the composer, in order (tests).
    #[cfg(test)]
    pub(crate) fn composer_chips(&self, cx: &App) -> Vec<String> {
        self.composer
            .read(cx)
            .tokens()
            .iter()
            .map(|span| span.token().label().to_string())
            .collect()
    }

    /// The typed text of the composer and the full text of each chip, in
    /// order (the shared [`paste::typed_text`]).
    fn composer_question(&self, cx: &App) -> (String, Vec<String>) {
        let content = self.composer.read(cx).content();
        let ranges: Vec<_> = content.tokens().iter().map(|s| s.range()).collect();
        let pasted = content
            .tokens()
            .iter()
            .filter_map(|span| self.pasted.get(span.token().id()).cloned())
            .collect();
        (paste::typed_text(content.text(), &ranges), pasted)
    }

    /// Paste the clipboard's text into the composer: every line, the
    /// endings made LF; a long text as a chip. `false` for a clipboard
    /// with no text (an image, files), which the input handles itself.
    fn paste_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return false;
        };
        let text = paste::normalize(&text);
        if paste::is_block(&text) {
            self.next_paste += 1;
            let id = SharedString::from(format!("paste-{}", self.next_paste));
            let token = InlineToken::new(id.clone(), paste::chip_label(&text));
            let added = self.composer.update(cx, |composer, cx| {
                composer.replace_with_token(token, window, cx).is_ok()
            });
            if added {
                self.pasted.insert(id, text);
                return true;
            }
        }
        self.composer
            .update(cx, |composer, cx| composer.insert(text, window, cx));
        true
    }

    /// A click on a chip removes it, as a click on a picked facet does.
    fn remove_chip(
        &mut self,
        event: &InlineTokenClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The text stays in `pasted` until the next send, as after a
        // Backspace, so an undo that brings the chip back finds it.
        let range = event.range();
        self.composer.update(cx, |composer, cx| {
            let text = composer.value();
            let utf16 = |at: usize| text[..at].encode_utf16().count();
            composer.replace_text_in_range(
                Some(utf16(range.start)..utf16(range.end)),
                "",
                window,
                cx,
            );
        });
    }

    /// Empty the composer and forget its chips. `set_value` emits no
    /// `Change`, so the flag that gates Send's redraw is reset here.
    fn clear_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer_has_text = false;
        self.pasted.clear();
        self.composer.update(cx, |composer, cx| {
            composer.set_value(InputContent::new(""), window, cx)
        });
    }

    /// Which actions can run now.
    pub(crate) fn actions(&self, cx: &App) -> Actions {
        let selected = self.thread.selected();
        let has_turn = selected.is_some();
        let has_engine = self.engine.is_some();
        let busy = self.busy();
        Actions {
            send: has_engine && !self.composer_text(cx).trim().is_empty(),
            new: has_turn && self.unavailable.is_none() && !busy,
            new_tip: self.unavailable.or(busy.then_some(BUSY)),
            run: has_engine && !busy,
            run_tip: if busy { Some(BUSY) } else { self.unavailable },
        }
    }

    /// Whether Regenerate (and a failed turn's Retry) can run on the turn
    /// `id`, and if not, why (the disabled control's tooltip): an Ask engine,
    /// and the thread's rule for that turn. The one home of that rule for
    /// the footer, the answer menu and Retry.
    pub(crate) fn regenerate_check(&self, id: u64) -> Result<(), &'static str> {
        match (self.engine.is_some(), self.thread.can_regenerate(id)) {
            (true, Ok(())) => Ok(()),
            (_, again) => Err(self.unavailable.or(again.err()).unwrap_or(NO_PROVIDER)),
        }
    }

    /// The composer gets the keyboard when the view does (leader `a a`,
    /// F6, New, Escape on the turn list or the sources list).
    pub(crate) fn want_composer(&mut self, cx: &mut Context<Self>) {
        self.want = Want::Composer;
        cx.notify();
    }

    /// Escape up from the turn list or the sources list: the composer is
    /// wanted, and drilled into the sources (the composer behind them)
    /// going up is leaving them. Only this path closes them: focus cycling
    /// through [`Self::want_composer`] leaves the reader as it is.
    pub(crate) fn dismiss_to_composer(&mut self, cx: &mut Context<Self>) {
        if self.drilled() {
            self.sources_open = false;
        }
        self.want_composer(cx);
    }

    /// The selected turn's id.
    pub(crate) fn selected_id(&self) -> Option<u64> {
        self.thread.selected().map(|turn| turn.id)
    }

    /// The selected turn's id and sources.
    pub(crate) fn selected_sources(&self) -> Option<(u64, Vec<AskSource>)> {
        self.thread
            .selected()
            .map(|turn| (turn.id, turn.sources.clone()))
    }

    /// The turn `id`, if it is in the thread.
    fn turn(&self, id: u64) -> Option<&Turn> {
        self.thread.turns().iter().find(|turn| turn.id == id)
    }

    /// The sources of the turn `id`, if it is in the thread.
    pub(crate) fn turn_sources(&self, id: u64) -> Option<Vec<AskSource>> {
        self.turn(id).map(|turn| turn.sources.clone())
    }

    /// The selected turn's answer as Copy puts it on the clipboard.
    pub(crate) fn copy_text(&self) -> Option<String> {
        self.thread.selected().map(save::copy_text)
    }

    /// The selected turn as a note: the path offered and its content.
    pub(crate) fn save_payload(&self) -> Option<(VaultPath, String)> {
        let turn = self.thread.selected()?;
        Some((
            save::suggested_path(&turn.title()),
            save::note_content(turn),
        ))
    }

    /// Whether the save control offers Save to the wiki: the thread's vault
    /// has a wiki (spec Q25). Without one the footer is as before.
    pub(crate) fn offers_wiki_save(&self) -> bool {
        save::targets(self.thread.has_wiki()).contains(&SaveTarget::WikiPage)
    }

    /// Save the selected turn as a wiki page (Save to the wiki): core
    /// creates it on tokio as an Ask action, stamped by the thread's actor,
    /// and the app channel opens it with a flash. Nothing without a wiki.
    pub(crate) fn save_to_wiki(&self) {
        if !self.offers_wiki_save() {
            return;
        }
        let Some(turn) = self.thread.selected() else {
            return;
        };
        let actor = match &self.engine {
            Some(engine) => agent_actor(&engine.model),
            None => APP_ACTOR.to_string(),
        };
        save::save(
            turn,
            SaveTarget::WikiPage,
            Some(self.vault.clone()),
            actor,
            &self.tx,
        );
    }

    /// Send the composer's question (the TUI's `begin_turn`): nothing
    /// without an Ask engine or with a blank question; else a pending turn,
    /// selected and followed, and the ask job on tokio.
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(engine) = self.engine.clone() else {
            return;
        };
        let (question, pasted) = self.composer_question(cx);
        let question = question.trim().to_string();
        if question.is_empty() && pasted.is_empty() {
            return;
        }
        // The typed `lint` and `ingest <x>` start their runs (the shared
        // check of both apps). Busy, they say so and keep the typed text.
        // A chip never takes part: with one, the typed text is a question,
        // so "ingest this" reaches the model with the pasted text.
        let typed = if pasted.is_empty() {
            session::start_typed(
                &mut self.thread,
                Some(&engine),
                Some(&self.vault),
                &question,
                &self.tx,
            )
        } else {
            Typed::Question
        };
        if matches!(typed, Typed::Busy) {
            cx.emit(AskEvent::Notice(BUSY.to_string()));
            return;
        }
        if matches!(typed, Typed::TaskHint) {
            // The typed text stays in the box.
            cx.emit(AskEvent::Notice(task::TASK_HINT.to_string()));
            return;
        }
        if matches!(typed, Typed::Task(true)) {
            // The estimate waits for `a` or `x`: the turn list takes the
            // keys. Nothing was sent.
            self.clear_composer(window, cx);
            self.drop_cleared(cx);
            self.focus_turns(window, cx);
            self.selection_moved(cx);
            return;
        }
        if !matches!(typed, Typed::Question) {
            if matches!(typed, Typed::Lint(true) | Typed::Ingest(true)) {
                self.clear_composer(window, cx);
                self.drop_cleared(cx);
                self.selection_moved(cx);
            }
            return;
        }
        // The notify below redraws Send now.
        self.clear_composer(window, cx);
        session::submit_question(
            &mut self.thread,
            &engine,
            Some(&self.vault),
            &self.tx,
            question,
            pasted,
        );
        self.drop_cleared(cx);
        self.selection_moved(cx);
    }

    /// Rewind the selected turn and ask its question again (the TUI's
    /// `regenerate_selected`, the shared `session::regenerate`): refused,
    /// and the turn left as it is, without an Ask engine, while the turn is
    /// pending, and while its action group runs.
    pub(crate) fn regenerate(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.thread.selected().map(|t| t.id) else {
            return;
        };
        if let Err(why) = self.thread.can_regenerate(id) {
            cx.emit(AskEvent::Notice(why.to_string()));
            return;
        }
        if !session::regenerate(
            &mut self.thread,
            self.engine.as_ref(),
            Some(&self.vault),
            id,
            &self.tx,
        ) {
            return;
        }
        self.answers.remove(&id);
        self.selection_moved(cx);
    }

    /// Start over: no turns, the sources shut, the composer wanted. A thread
    /// with turns is kept for [`Self::restore`]; the result tells whether
    /// there was one (an empty thread keeps nothing, and an older kept
    /// thread stays).
    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) -> bool {
        let had_turns = !self.thread.turns().is_empty();
        if had_turns {
            // New must stay refused while Ask is busy: `take` gives a fresh
            // thread that restarts turn ids (unlike `Thread::clear`), so an
            // in-flight answer could land on the wrong turn.
            let thread = std::mem::take(&mut self.thread);
            let answers = std::mem::take(&mut self.answers);
            self.cleared = Some((thread, answers));
        }
        self.sources_open = false;
        self.want = Want::Composer;
        cx.notify();
        had_turns
    }

    /// A turn starts: the kept thread can no longer come back, and the
    /// workspace takes the Undo toast down (only when one was kept).
    fn drop_cleared(&mut self, cx: &mut Context<Self>) {
        if self.cleared.take().is_some() {
            cx.emit(AskEvent::UndoExpired);
        }
    }

    /// Bring the cleared thread back (Undo): the sources shut, the last turn
    /// selected. The result tells whether one came back.
    pub(crate) fn restore(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((thread, answers)) = self.cleared.take() else {
            return false;
        };
        self.thread = thread;
        self.answers = answers;
        self.sources_open = false;
        self.thread.select_last();
        self.selection_moved(cx);
        true
    }

    /// An answer landed for `turn_id` (the TUI's `handle_data`): the turn
    /// completes or fails; a stale id changes nothing. The selected turn's
    /// end comes into view.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn answer_ready(
        &mut self,
        turn_id: u64,
        result: Result<(String, Vec<AskSource>), String>,
        actions: Option<ActionGroup>,
        review: Vec<VaultPath>,
        usage: Option<Usage>,
        coverage: Option<Coverage>,
        cx: &mut Context<Self>,
    ) {
        let selected = self.thread.selected().map(|t| t.id) == Some(turn_id);
        let landed = match result {
            Ok((answer, sources)) => {
                let done = self
                    .thread
                    .complete_with_review(turn_id, answer, sources, actions, &review, usage);
                if done {
                    self.thread.set_coverage(turn_id, coverage);
                }
                // Accepted only: a stale id does no work.
                if done && let Some(turn) = self.turn(turn_id) {
                    let drawn = DrawnAnswer::of(turn);
                    self.answers.insert(turn_id, drawn);
                }
                done
            }
            Err(e) => self.thread.fail(turn_id, e),
        };
        if landed {
            if selected {
                self.follow_selected();
            }
            // A part of a long source with no card leaves nothing to
            // decide: the next part starts at once.
            self.continue_parts(turn_id);
            cx.notify();
        }
    }

    /// Start the next part of a long source once the part of turn
    /// `turn_id` is decided ([`session::continue_parts`]). The new part's
    /// turn comes into view.
    fn continue_parts(&mut self, turn_id: u64) {
        if session::continue_parts(
            &mut self.thread,
            self.engine.as_ref(),
            Some(&self.vault),
            turn_id,
            &self.tx,
        ) {
            self.follow_selected();
        }
    }

    /// The run of the turn `turn_id`'s group ended: the shared glue records
    /// the results, sends the notices of the changed notes, and starts an
    /// ingest follow-up. A follow-up turn comes into view.
    pub(crate) fn actions_done(
        &mut self,
        turn_id: u64,
        results: Vec<(usize, Result<kimun_notes::ask::actions::ItemDone, String>)>,
        record: Option<kimun_core::UndoRecord>,
        cx: &mut Context<Self>,
    ) {
        if session::actions_done(
            &mut self.thread,
            self.engine.as_ref(),
            Some(&self.vault),
            turn_id,
            results,
            record,
            &self.tx,
        ) {
            self.follow_selected();
        }
        cx.notify();
    }

    /// A key on the open group of turn `id`: a digit ticks its item, `c`
    /// confirms, `x` dismisses, `w` moves every item that can switch between
    /// the wiki and the user's notes (as in the terminal app). True when
    /// taken. `d` is in `details_key`, because it also works after a confirm.
    fn card_key(&mut self, key: Key, id: u64, cx: &mut Context<Self>) -> bool {
        match key {
            Key::Char(c @ '1'..='9') => self.toggle_card_item(id, c as usize - '1' as usize, cx),
            Key::Char('c') => self.confirm_card(id, cx),
            Key::Char('x') => self.dismiss_card(id, cx),
            Key::Char('w') => {
                let Some(group) = self
                    .thread
                    .group_mut(id)
                    .filter(|g| g.switch_hint().is_some())
                else {
                    return false;
                };
                group.switch_all();
                cx.notify();
            }
            _ => return false,
        }
        true
    }

    /// Move item `index` of the group of turn `id` between the wiki and the
    /// user's notes.
    fn switch_card_zone(&mut self, id: u64, index: usize, cx: &mut Context<Self>) {
        if let Some(group) = self.thread.group_mut(id) {
            group.switch_zone(index);
        }
        cx.notify();
    }

    /// Turn item `index` of the group of turn `id` into an append to the
    /// note made from the same source.
    fn append_card_instead(&mut self, id: u64, index: usize, cx: &mut Context<Self>) {
        if let Some(group) = self.thread.group_mut(id) {
            group.append_instead(index);
        }
        cx.notify();
    }

    /// `d` on the selected turn opens or closes every list of its group,
    /// while the card is on screen, open or confirmed. True when taken.
    fn details_key(&mut self, key: Key, cx: &mut Context<Self>) -> bool {
        if key != Key::Char('d') {
            return false;
        }
        let Some(id) = self
            .thread
            .selected()
            .filter(|t| t.actions.as_ref().is_some_and(|g| g.can_toggle_details()))
            .map(|t| t.id)
        else {
            return false;
        };
        self.toggle_card_all_details(id, cx);
        true
    }

    /// Tick or untick item `index` of the group of turn `id`.
    fn toggle_card_item(&mut self, id: u64, index: usize, cx: &mut Context<Self>) {
        session::toggle_item(&mut self.thread, id, index);
        cx.notify();
    }

    /// Open or close the list of item `index` of the group of turn `id`.
    fn toggle_card_details(&mut self, id: u64, index: usize, cx: &mut Context<Self>) {
        if let Some(group) = self.thread.group_mut(id) {
            group.toggle_details(index);
        }
        cx.notify();
    }

    /// Open every list of the group of turn `id`, or close them all.
    fn toggle_card_all_details(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(group) = self.thread.group_mut(id) {
            group.toggle_all_details();
        }
        cx.notify();
    }

    /// Gives item `index` of the group of turn `id` a diff (tests: the diff
    /// is built from the vault by a job the stub does not run).
    #[cfg(test)]
    pub(crate) fn set_card_diff(&mut self, id: u64, index: usize, diff: Vec<DiffLine>) {
        if let Some(group) = self.thread.group_mut(id) {
            group.items[index].diff = Some(diff);
        }
    }

    /// Gives item `index` of the group of turn `id` a zone and a way to
    /// switch (tests: the stub vault has no wiki).
    #[cfg(test)]
    pub(crate) fn set_card_zone(
        &mut self,
        id: u64,
        index: usize,
        zone: Option<kimun_core::Zone>,
        switch: Option<kimun_notes::ask::actions::ZoneSwitch>,
    ) {
        if let Some(group) = self.thread.group_mut(id) {
            group.items[index].zone = zone;
            group.items[index].switch = switch;
        }
    }

    /// Names a note made from the same source on item `index` of the group
    /// of turn `id`, as `prepare_duplicates` would.
    #[cfg(test)]
    pub(crate) fn set_card_duplicate(&mut self, id: u64, index: usize, note: VaultPath) {
        if let Some(group) = self.thread.group_mut(id) {
            group.items[index].duplicate = Some(note);
        }
    }

    /// Takes the diffs off every item of the group of turn `id` (tests: the
    /// list tests want items with nothing to open).
    #[cfg(test)]
    pub(crate) fn clear_card_diffs(&mut self, id: u64) {
        if let Some(group) = self.thread.group_mut(id) {
            group.items.iter_mut().for_each(|item| item.diff = None);
        }
    }

    /// Gives item `index` of the group of turn `id` a list (tests: a regroup
    /// item gets its list from a preview of the vault).
    #[cfg(test)]
    pub(crate) fn set_card_details(&mut self, id: u64, index: usize, lines: Vec<String>) {
        if let Some(group) = self.thread.group_mut(id) {
            group.items[index].details = lines;
        }
    }

    /// Run the ticked items of the group of turn `id`.
    /// Run task `id` with its higher limits: the user approved its
    /// estimate ([`session::approve_task`]).
    fn approve_task(&mut self, id: u64, cx: &mut Context<Self>) {
        if session::approve_task(
            &mut self.thread,
            self.engine.as_ref(),
            Some(&self.vault),
            id,
            &self.tx,
        ) {
            self.selection_moved(cx);
        }
        cx.notify();
    }

    /// Cancel task `id`: the estimate goes, one line stays.
    fn cancel_task(&mut self, id: u64, cx: &mut Context<Self>) {
        session::cancel_task(&mut self.thread, id);
        cx.notify();
    }

    /// `a` approves and `x` cancels the selected task while it waits for
    /// approval. True when taken.
    fn task_key(&mut self, key: Key, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.thread.selected_pending_task() else {
            return false;
        };
        match key {
            Key::Char('a') => self.approve_task(id, cx),
            Key::Char('x') => self.cancel_task(id, cx),
            _ => return false,
        }
        true
    }

    /// Put `task: ` in front of the typed draft (leader `a t`, "start a
    /// task"); a draft that starts with `task:` stays. With a pasted block
    /// the text is a question whatever it says, so the draft is left alone.
    /// Nothing is sent.
    pub(crate) fn task_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.composer_chips_empty(cx) {
            return;
        }
        let draft = self.composer_text(cx).trim_start().to_string();
        let text = if parse_task(&draft).is_some() {
            draft
        } else {
            format!("{TASK_DRAFT}{draft}")
        };
        self.composer_has_text = true;
        self.composer.update(cx, |composer, cx| {
            composer.set_value(InputContent::new(text), window, cx)
        });
        self.want = Want::Composer;
        cx.notify();
    }

    /// Whether the composer holds no chip.
    fn composer_chips_empty(&self, cx: &App) -> bool {
        self.composer.read(cx).tokens().is_empty()
    }

    fn confirm_card(&mut self, id: u64, cx: &mut Context<Self>) {
        session::confirm_group(&mut self.thread, Some(&self.vault), id, &self.tx);
        cx.notify();
    }

    /// Dismiss the group of turn `id`. A dismissed part of a long source
    /// is skipped, and the next part starts.
    fn dismiss_card(&mut self, id: u64, cx: &mut Context<Self>) {
        session::dismiss_group(&mut self.thread, id);
        self.continue_parts(id);
        cx.notify();
    }

    /// Undo the group of turn `id`, the last confirmed one.
    fn undo_card(&mut self, id: u64, cx: &mut Context<Self>) {
        session::undo_group(&mut self.thread, Some(&self.vault), id, &self.tx);
        cx.notify();
    }

    /// `u` on the selected turn undoes its group when the card offers
    /// `Undo`. True when taken.
    fn undo_key(&mut self, key: Key, cx: &mut Context<Self>) -> bool {
        if key != Key::Char('u') {
            return false;
        }
        let Some(id) = self
            .thread
            .selected()
            .map(|t| t.id)
            .filter(|id| self.thread.can_undo(*id))
        else {
            return false;
        };
        self.undo_card(id, cx);
        true
    }

    /// Record the outcome of the undo of turn `turn_id`'s group; the shared
    /// glue sends the reload and file notices.
    pub(crate) fn undo_done(
        &mut self,
        turn_id: u64,
        result: Result<kimun_core::UndoReport, String>,
        cx: &mut Context<Self>,
    ) {
        session::undo_done(&mut self.thread, turn_id, result, &self.tx);
        cx.notify();
    }

    /// Move the selection one turn older (`up`) or newer, keeping it in
    /// view; the Sources view follows.
    fn select_step(&mut self, up: bool, cx: &mut Context<Self>) {
        if up {
            self.thread.select_prev();
        } else {
            self.thread.select_next();
        }
        self.selection_moved(cx);
    }

    /// Select the turn `id` (a click on it); the Sources view follows.
    pub(super) fn select_turn(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(ix) = self.thread.turns().iter().position(|t| t.id == id) {
            self.thread.select_index(ix);
            cx.emit(AskEvent::Input(None));
            cx.notify();
        }
    }

    /// A click on the citation `[n]` in the turn `id`'s answer (the TUI's
    /// `click_turns`): that turn is selected, and when one of its sources
    /// answers to `n` (by ordinal), the sources part expands and the
    /// workspace opens the reader on it. An unknown `[n]` is no link.
    fn click_citation(&mut self, id: u64, n: usize, cx: &mut Context<Self>) {
        let Some(ix) = self.thread.turns().iter().position(|t| t.id == id) else {
            return;
        };
        self.thread.select_index(ix);
        let known = self
            .thread
            .selected()
            .is_some_and(|turn| turn.source_for_citation(n).is_some());
        if known {
            self.reveal_sources(cx);
        }
        cx.emit(AskEvent::Input(known.then_some(n)));
        cx.notify();
    }

    /// The turn list changed under the selection (a run started, a
    /// question sent, a step): bring the selection into view, tell the
    /// Sources view to follow, and redraw.
    fn selection_moved(&self, cx: &mut Context<Self>) {
        self.follow_selected();
        cx.emit(AskEvent::Input(None));
        cx.notify();
    }

    /// Bring the selected turn into view: the newest turn by its end (new
    /// content landed there), an older one by its start.
    fn follow_selected(&self) {
        let turns = self.thread.turns();
        let Some(selected) = self.thread.selected() else {
            return;
        };
        match turns.iter().position(|t| t.id == selected.id) {
            Some(ix) if ix + 1 == turns.len() => self.scroll.scroll_to_bottom(),
            Some(ix) => self.scroll.scroll_to_item(ix),
            None => {}
        }
    }

    /// PageUp/PageDown/Home/End over the turns (the TUI's content scroll).
    fn scroll_by_key(&self, key: Key, window: &Window) -> bool {
        let overlap = f32::from(window.rem_size()) * PAGE_OVERLAP_REMS;
        let page = (f32::from(self.scroll.bounds().size.height) - overlap).max(overlap);
        let max = f32::from(self.scroll.max_offset().y).max(0.0);
        let y = -f32::from(self.scroll.offset().y);
        let to = match key {
            Key::PageUp => y - page,
            Key::PageDown => y + page,
            Key::Home => 0.0,
            Key::End => max,
            _ => return false,
        };
        let x = self.scroll.offset().x;
        self.scroll.set_offset(point(x, px(-to.clamp(0.0, max))));
        true
    }

    fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.want = Want::Composer;
        let handle = self.focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Whether the composer has the keyboard.
    fn composer_focused(&self, window: &Window, cx: &App) -> bool {
        self.composer.read(cx).focus_handle(cx).is_focused(window)
    }

    fn focus_turns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.want = Want::Turns;
        window.focus(&self.turns_focus, cx);
        cx.notify();
    }

    /// A key on the turn list (the TUI's `handle_turns_key`). True when
    /// taken.
    fn turns_key(&mut self, key: KeyInput, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Only the turn list's own keys: the sources part sits inside the
        // turn column, and its filter and list must never fire Thread
        // commands (Ruling 21).
        if !self.turns_focus.is_focused(window) {
            return false;
        }
        if key.mods != Mods::NONE && !(matches!(key.key, Key::Char(_)) && key.mods == Mods::SHIFT) {
            return false;
        }
        // The card keys only exist while the selected turn has an open
        // group; otherwise they stay unhandled.
        if self.task_key(key.key, cx) {
            return true;
        }
        if let Some((id, _)) = self.thread.selected_open_group()
            && self.card_key(key.key, id, cx)
        {
            return true;
        }
        if self.details_key(key.key, cx) {
            return true;
        }
        if self.undo_key(key.key, cx) {
            return true;
        }
        match key.key {
            Key::Up | Key::Char('k') => self.select_step(true, cx),
            Key::Down | Key::Char('j') => self.select_step(false, cx),
            Key::PageUp | Key::PageDown | Key::Home | Key::End => {
                self.scroll_by_key(key.key, window);
                cx.notify();
            }
            Key::Char('i' | '/') => self.focus_composer(window, cx),
            Key::Char('s') => self.toggle_sources(window, cx),
            Key::Char('y') => cx.emit(AskEvent::Copy),
            Key::Char('e') => cx.emit(AskEvent::Save),
            // Only in a vault with a wiki (spec Q25).
            Key::Char('E') if self.offers_wiki_save() => self.save_to_wiki(),
            Key::Char('r') => self.regenerate(cx),
            Key::Esc => cx.emit(AskEvent::Dismiss),
            _ => return false,
        }
        true
    }

    fn render_turn(
        &self,
        turn: &Turn,
        selected: bool,
        keys_live: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = theme::current(cx);
        let t = &*theme;
        let id = turn.id;
        let body: AnyElement = match &turn.status {
            TurnStatus::Thinking => div()
                .id(turn_status_id(id))
                .test_support()
                .role(Role::Status)
                .aria_label(THINKING)
                .text_color(theme::muted(t))
                .child(THINKING)
                .into_any_element(),
            TurnStatus::Error(message) => {
                let failed: SharedString = message.clone().into();
                let again = self.regenerate_check(id);
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .id(turn_status_id(id))
                            .test_support()
                            .role(Role::Status)
                            .aria_label(failed.clone())
                            .text_color(theme::error(t))
                            .child(failed),
                    )
                    .child(
                        div().child(
                            Button::new(retry_id(id))
                                .ghost()
                                .small()
                                .label(RETRY_LABEL)
                                .disabled(again.is_err())
                                .tooltip(again.err().unwrap_or(RETRY_TIP))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.select_turn(id, cx);
                                    this.regenerate(cx);
                                })),
                        ),
                    )
                    .into_any_element()
            }
            TurnStatus::AwaitingApproval => self.render_estimate(turn, cx),
            TurnStatus::Done => self.render_answer(turn, cx),
        };
        // The tokens of an agent answer, one muted line under it.
        let usage = matches!(turn.status, TurnStatus::Done)
            .then(|| turn.usage_line())
            .flatten()
            .map(|line| {
                let line: SharedString = line.into();
                div()
                    .id(turn_usage_id(id))
                    .test_support()
                    .aria_label(line.clone())
                    .text_sm()
                    .text_color(theme::muted(t))
                    .child(line)
            });
        // The cut of a long ingest source, one muted line.
        let coverage = turn
            .coverage
            .clone()
            .filter(|_| matches!(turn.status, TurnStatus::Done))
            .map(|line| {
                let line: SharedString = line.into();
                div()
                    .id(turn_coverage_id(id))
                    .test_support()
                    .aria_label(line.clone())
                    .text_sm()
                    .text_color(theme::muted(t))
                    .child(line)
            });
        let card = (matches!(turn.status, TurnStatus::Done))
            .then(|| turn.actions.as_ref())
            .flatten()
            .and_then(|group| self.render_card(id, group, selected && keys_live, cx));
        let footer = matches!(turn.status, TurnStatus::Done).then(|| self.render_footer(turn, cx));
        div()
            .id(turn_element_id(id))
            .test_support()
            .role(Role::ListItem)
            .aria_label(SharedString::from(turn.title()))
            .aria_selected(selected)
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .px_3()
            .py_2()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.select_turn(id, cx);
                    this.focus_turns(window, cx);
                }),
            )
            .child(
                div()
                    .id(turn_question_id(id))
                    .test_support()
                    .px_1()
                    .mx_neg_1()
                    .rounded_md()
                    .when(selected, |row| row.bg(theme::selected_background(t)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::foreground(t))
                    .child(turn.title()),
            )
            .child(body)
            .children(usage)
            .children(coverage)
            .children(card)
            .children(footer)
            .into_any_element()
    }

    /// The estimate card of a task that waits for the user: a heading, the
    /// estimate lines ([`task::estimate_lines`]) and the `Approve` and
    /// `Cancel` buttons, drawn like the buttons of an action card.
    fn render_estimate(&self, turn: &Turn, cx: &mut Context<Self>) -> AnyElement {
        let theme = theme::current(cx);
        let t = &*theme;
        let id = turn.id;
        let lines = task::estimate_lines(&turn.mode.limits());
        let label: SharedString = lines.join(" ").into();
        div()
            .id(task_estimate_id(id))
            .test_support()
            .role(Role::Group)
            .aria_label(label)
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .mt_1()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::muted(t))
                    .child(task::ESTIMATE_TITLE),
            )
            .children(
                lines
                    .into_iter()
                    .map(|line| div().text_sm().text_color(theme::muted(t)).child(line)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(
                        Button::new(task_approve_id(id))
                            .small()
                            .primary()
                            .label(task::APPROVE_LABEL)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.select_turn(id, cx);
                                this.approve_task(id, cx)
                            })),
                    )
                    .child(
                        Button::new(task_cancel_id(id))
                            .small()
                            .label(task::CANCEL_LABEL)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.cancel_task(id, cx)
                            })),
                    ),
            )
            .into_any_element()
    }

    /// The Action group card under an answer: a heading, a checkbox row for
    /// each item (with its digit hint while the group is open and the turn
    /// list has the keyboard, its state word after a run), the hidden-count
    /// line, and the buttons (`Apply N changes`, which reads `Applying…`
    /// while the group runs). A dismissed group draws nothing. A group with
    /// no item shows only `Dismiss`: there is nothing to confirm.
    fn render_card(
        &self,
        id: u64,
        group: &ActionGroup,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if group.state == GroupState::Dismissed {
            return None;
        }
        let theme = theme::current(cx);
        let t = &*theme;
        let open = group.is_open();
        // When one row has a mark, a row without one keeps an empty slot of
        // the same width, so every row text starts in one column.
        let any_mark = group.items.iter().any(|item| item.has_fold());
        let rows = group.items.iter().enumerate().map(|(index, item)| {
            // `selected` here also means the turn list has the keyboard.
            let key: Option<SharedString> = match group.key_hint(index) {
                Some(n) if selected => Some(format!("{n}").into()),
                _ => None,
            };
            let text: SharedString = item.row_text().into();
            let body: AnyElement = if open {
                let this = cx.entity().downgrade();
                Checkbox::new(card_row_id(id, index))
                    .small()
                    .checked(item.ticked)
                    .tab_stop(false)
                    .label(text)
                    .on_click(move |_, _, cx| {
                        this.update(cx, |view, cx| view.toggle_card_item(id, index, cx))
                            .ok();
                    })
                    .into_any_element()
            } else {
                let failed = item.is_failed();
                div()
                    .id(card_row_id(id, index))
                    .test_support()
                    .role(Role::ListItem)
                    .aria_label(text.clone())
                    .text_color(if failed {
                        theme::error(t)
                    } else {
                        theme::muted(t)
                    })
                    .child(text)
                    .into_any_element()
            };
            // An item with a list shows `▸` (closed) or `▾` (open); a click on
            // the mark opens or closes the list, a click on the row ticks.
            let mark = item.has_fold().then(|| {
                let this = cx.entity().downgrade();
                let (glyph, hover) = (if item.expanded { "▾" } else { "▸" }, theme::foreground(t));
                div()
                    .id(card_mark_id(id, index))
                    .test_support()
                    .role(Role::Button)
                    .aria_label(if item.expanded {
                        "Close the list"
                    } else {
                        "Open the list"
                    })
                    .w_3()
                    .flex_none()
                    .cursor_pointer()
                    .text_color(theme::muted(t))
                    .hover(move |style| style.text_color(hover))
                    .child(glyph)
                    .on_click(move |_, _, cx| {
                        this.update(cx, |view, cx| view.toggle_card_details(id, index, cx))
                            .ok();
                    })
                    .into_any_element()
            });
            let mark =
                mark.or_else(|| any_mark.then(|| div().w_3().flex_none().into_any_element()));
            // An open create or append in a wiki vault can move between the
            // wiki and the user's notes: a small text action under the row.
            let switch = item
                .switch_text()
                .filter(|_| open && !item.is_failed())
                .map(|words| {
                    let this = cx.entity().downgrade();
                    let hover = theme::foreground(t);
                    div()
                        .id(card_switch_id(id, index))
                        .test_support()
                        .role(Role::Button)
                        .aria_label(words)
                        .pl_5()
                        .text_sm()
                        .cursor_pointer()
                        .text_color(theme::muted(t))
                        .hover(move |style| style.text_color(hover))
                        .child(words)
                        .on_click(move |_, _, cx| {
                            this.update(cx, |view, cx| view.switch_card_zone(id, index, cx))
                                .ok();
                        })
                });
            // An open create with a note from the same source names that
            // note and offers to append to it; left alone, the create runs.
            let duplicate = item
                .duplicate_text()
                .zip(item.append_instead_text())
                .filter(|_| open)
                .map(|(line, words)| {
                    let line: SharedString = line.into();
                    let this = cx.entity().downgrade();
                    let hover = theme::foreground(t);
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id(card_duplicate_id(id, index))
                                .test_support()
                                .role(Role::Status)
                                .aria_label(line.clone())
                                .pl_5()
                                .text_sm()
                                .text_color(theme::muted(t))
                                .child(line),
                        )
                        .child(
                            div()
                                .id(card_append_id(id, index))
                                .test_support()
                                .role(Role::Button)
                                .aria_label(words)
                                .pl_5()
                                .text_sm()
                                .cursor_pointer()
                                .text_color(theme::muted(t))
                                .hover(move |style| style.text_color(hover))
                                .child(words)
                                .on_click(move |_, _, cx| {
                                    this.update(cx, |view, cx| {
                                        view.append_card_instead(id, index, cx)
                                    })
                                    .ok();
                                }),
                        )
                });
            let lines = item.expanded.then(|| {
                item.details.iter().enumerate().map(|(line, text)| {
                    let text: SharedString = text.clone().into();
                    div()
                        .id(card_detail_id(id, index, line))
                        .test_support()
                        .role(Role::ListItem)
                        .aria_label(text.clone())
                        .pl_5()
                        .text_sm()
                        .text_color(theme::muted(t))
                        .child(text)
                })
            });
            // The diff: `+` lines in the added colour, `-` lines in the error
            // colour, the rest muted; long diffs end with a note.
            let diff_lines = item.expanded.then(|| {
                let diff = item.diff.as_deref().unwrap_or_default();
                let (shown, more) = card_lines(diff);
                let count = shown.len();
                let rows = shown.iter().enumerate().map(move |(line, row)| {
                    let color = match row {
                        DiffLine::Added(_) => theme::available(t),
                        DiffLine::Removed(_) => theme::error(t),
                        DiffLine::Same(_) => theme::muted(t),
                    };
                    (line, row.marked(), color)
                });
                let note = more.map(|note| (count, note, theme::muted(t)));
                rows.chain(note).map(|(line, text, color)| {
                    // The marker (`+`, `-`, blank) has a column of its own, so
                    // a long line wraps under its text, not under the marker.
                    let (marker, body) = match text.split_at_checked(2) {
                        Some((m, b)) if m.ends_with(' ') && !text.starts_with("..") => {
                            (m.trim().to_string(), b.to_string())
                        }
                        _ => (String::new(), text.clone()),
                    };
                    let text: SharedString = text.into();
                    div()
                        .id(card_diff_id(id, index, line))
                        .test_support()
                        .role(Role::ListItem)
                        .aria_label(text)
                        .pl_5()
                        .flex()
                        .flex_row()
                        .gap_1()
                        .text_sm()
                        .text_color(color)
                        .child(div().w_2().flex_none().child(marker))
                        .child(div().flex_1().min_w_0().child(body))
                })
            });
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child({
                    let slot = div().w_3().flex_none().text_color(theme::muted(t));
                    match key {
                        Some(key) => slot
                            .id(card_key_id(id, index))
                            .test_support()
                            .child(key)
                            .into_any_element(),
                        None => slot.into_any_element(),
                    }
                })
                .children(mark)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(body)
                        .children(switch)
                        .children(duplicate)
                        .children(lines.into_iter().flatten())
                        .children(diff_lines.into_iter().flatten()),
                )
        });
        let hidden = (group.dropped > 0).then(|| {
            let note: SharedString = hidden_note(group.dropped).into();
            div()
                .id(card_hidden_id(id))
                .test_support()
                .role(Role::Status)
                .aria_label(note.clone())
                .text_sm()
                .text_color(theme::muted(t))
                .child(note)
        });
        // A delete starts unticked: say why its row will not run.
        let delete_hint = group.delete_hint().map(|hint| {
            div()
                .id(card_delete_hint_id(id))
                .test_support()
                .role(Role::Status)
                .aria_label(hint)
                .text_sm()
                .text_color(theme::muted(t))
                .child(hint)
        });
        let ticked = group.items.iter().filter(|item| item.ticked).count();
        let running = group.state == GroupState::Running;
        let footer: Option<AnyElement> = match group.state {
            GroupState::Open | GroupState::Running => Some(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .when(!group.only_dismiss(), |row| {
                        row.child(
                            Button::new(card_confirm_id(id))
                                .small()
                                .primary()
                                .disabled(running || ticked == 0)
                                .label(if running {
                                    SharedString::from(APPLYING)
                                } else {
                                    apply_label(ticked)
                                })
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.confirm_card(id, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new(card_dismiss_id(id))
                            .small()
                            .disabled(running)
                            .label("Dismiss")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.dismiss_card(id, cx)
                            })),
                    )
                    .into_any_element(),
            ),
            GroupState::Finished if group.can_undo => Some(
                Button::new(card_undo_id(id))
                    .small()
                    .label("Undo")
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.undo_card(id, cx)),
                    )
                    .into_any_element(),
            ),
            GroupState::Undoing => Some(
                Button::new(card_undo_id(id))
                    .small()
                    .disabled(true)
                    .label("Undoing")
                    .into_any_element(),
            ),
            GroupState::Finished | GroupState::Undone | GroupState::Dismissed => None,
        };
        let undo_note = (!group.undo_note.is_empty()).then(|| {
            let label: SharedString = group.undo_note.join(" ").into();
            div()
                .id(card_undo_note_id(id))
                .test_support()
                .role(Role::Status)
                .aria_label(label)
                .flex()
                .flex_col()
                .text_sm()
                .text_color(theme::muted(t))
                .children(group.undo_note.iter().map(|line| div().child(line.clone())))
        });
        Some(
            div()
                .id(card_id(id))
                .test_support()
                .role(Role::Group)
                .aria_label("Proposed changes")
                .flex()
                .flex_col()
                .flex_none()
                .gap_1()
                .mt_1()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::muted(t))
                        .child("Proposed changes"),
                )
                .children(rows)
                .children(hidden)
                .children(delete_hint)
                .children(undo_note)
                .children(footer)
                .into_any_element(),
        )
    }

    /// The drill-in header: back to the Thread.
    fn render_back_header(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_none()
            .flex_row()
            .gap_2()
            .px_3()
            .py_1()
            .child(
                Button::new(BACK_ID)
                    .small()
                    .label(BACK_LABEL)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.sources_open = false;
                        this.focus_turns(window, cx);
                    })),
            )
            .into_any_element()
    }

    /// The sources part: the list and the reader, beside the Thread when
    /// the slot is wide, else in place of it (with a back header). A press in it is the part's (the list or
    /// the filter takes the keyboard), never the turn list's.
    fn render_sources_part(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.sources_drawn() {
            return None;
        }
        let sources = self.sources.clone()?;
        let theme = theme::current(cx);
        let t = &*theme;
        Some(
            div()
                .id(SOURCES_PART_ID)
                .test_support()
                .role(Role::Group)
                .aria_label("Sources")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .py_1()
                .when(self.wide, |part| {
                    part.flex_none().w(rems(SOURCES_PANE_REMS)).border_l_1()
                })
                .border_color(theme::divider(t))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.want = Want::Sources;
                        cx.stop_propagation();
                    }),
                )
                .child(sources)
                .into_any_element(),
        )
    }

    /// A done turn's answer, line by line, as [`DrawnAnswer`] made it when
    /// it landed (render only reads it). A line with citations naming one
    /// of the turn's sources is interactive text: a click on one is
    /// hit-tested on the shaped line ([`Self::click_citation`]) and shows
    /// the pointing hand. Every line is a [`SelectableLine`]: a drag
    /// selects text as shown, across lines and turns, and the copy chord
    /// copies it.
    fn render_answer(&self, turn: &Turn, cx: &mut Context<Self>) -> AnyElement {
        let theme = theme::current(cx);
        let t = &*theme;
        let id = turn.id;
        let answer = div()
            .id(turn_answer_id(id))
            .test_support()
            .role(Role::Document)
            .flex()
            .flex_col()
            .text_color(theme::foreground(t));
        // Every done turn's answer was drawn when it landed.
        let Some(drawn) = self.answers.get(&id) else {
            return answer.into_any_element();
        };
        let mono = cx.theme().mono_font_family.clone();
        let citation = HighlightStyle {
            color: Some(theme::accent(t).into()),
            ..Default::default()
        };
        let code_tint = theme::hover_background(t);
        let selection: gpui_kit::Hsla = theme::selection_background(t).into();
        let this = cx.entity().downgrade();
        answer
            .aria_label(drawn.label.clone())
            .children(drawn.lines.iter().zip(&drawn.links).enumerate().map(
                |(ix, (line, links))| {
                    if line.text.is_empty() {
                        return div().h_2().into_any_element();
                    }
                    let highlights = line.runs.iter().map(|(range, style)| {
                        let mut h = if style.citation {
                            citation
                        } else {
                            HighlightStyle::default()
                        };
                        if style.bold {
                            h.font_weight = Some(FontWeight::BOLD);
                        }
                        if style.italic {
                            h.font_style = Some(FontStyle::Italic);
                        }
                        if style.strike {
                            // A one-pixel line: a physical stroke, not zoomed.
                            h.strikethrough = Some(StrikethroughStyle {
                                thickness: px(1.),
                                color: None,
                            });
                        }
                        if style.code {
                            h.background_color = Some(code_tint.into());
                        }
                        (range.clone(), h)
                    });
                    let styled = StyledText::new(line.text.clone()).with_highlights(highlights);
                    let this = this.clone();
                    let links = links.clone();
                    let text = SelectableLine::new(
                        answer_selection_id(id, ix),
                        line.text.clone(),
                        styled,
                        answer_line_order(id, ix),
                        selection,
                        move |styled| {
                            if links.is_empty() {
                                return styled.into_any_element();
                            }
                            let ranges = links.iter().map(|(range, _)| range.clone()).collect();
                            InteractiveText::new(answer_line_id(id, ix), styled)
                                .on_click(ranges, move |at, _, cx| {
                                    let n = links[at].1;
                                    this.update(cx, |view, cx| view.click_citation(id, n, cx))
                                        .ok();
                                })
                                .into_any_element()
                        },
                    );
                    let body = match &line.list {
                        Some((marker, depth)) => {
                            let label = match marker {
                                ListMarker::Bullet(_) => SharedString::from("•"),
                                ListMarker::Number(n) => SharedString::from(n.clone()),
                            };
                            div()
                                .flex()
                                .flex_row()
                                .pl(rems(LIST_STEP_REMS * *depth as f32))
                                .child(
                                    div()
                                        .flex_none()
                                        .w(rems(LIST_MARKER_REMS))
                                        .text_color(theme::muted(t))
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .id(answer_item_id(id, ix))
                                        .test_support()
                                        .flex_1()
                                        .min_w_0()
                                        .child(text),
                                )
                                .into_any_element()
                        }
                        None => text.into_any_element(),
                    };
                    div()
                        .id(answer_line_id(id, ix))
                        .test_support()
                        .map(|row| match line.kind {
                            LineKind::Code => row.font_family(mono.clone()),
                            LineKind::Heading => row.font_weight(FontWeight::SEMIBOLD),
                            LineKind::Quote => row.pl_4().text_color(theme::muted(t)),
                            LineKind::Normal => row,
                        })
                        .child(body)
                        .into_any_element()
                },
            ))
            .context_menu(answer_menu(cx.weak_entity(), id))
            .into_any_element()
    }

    /// Whether the sources replace the Thread (drilled in): drawn, in a
    /// slot too narrow to hold both.
    fn drilled(&self) -> bool {
        self.sources_drawn() && !self.wide
    }

    /// Drilling in unmounts the Thread column (turn list and composer):
    /// a keyboard on either would be on a handle no longer in the tree and
    /// keys would stop arriving. It goes to the sources list instead.
    /// Keyboard elsewhere (the editor, say) is left alone.
    fn rehome_focus_when_drilled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.drilled() {
            return;
        }
        let in_thread = self.turns_focus.is_focused(window) || self.composer_focused(window, cx);
        if !in_thread {
            return;
        }
        self.want = Want::Sources;
        let handle = self.focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn render_composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = theme::current(cx);
        let t = &*theme;
        let enabled = self.engine.is_some();
        let send = self.actions(cx).send;
        div().flex().flex_col().gap_1().child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseDownEvent, _, _| {
                                this.want = Want::Composer;
                            }),
                        )
                        .child(
                            Textarea::new(&self.composer)
                                .accessibility_id(COMPOSER_ID)
                                .aria_label(COMPOSER_TITLE)
                                .disabled(!enabled)
                                .token(|token, _, _| {
                                    div()
                                        .id(chip_element_id(token.token().id()))
                                        .test_support()
                                        .child(InputToken::new(token))
                                })
                                .on_token_click({
                                    let view = cx.entity().downgrade();
                                    move |event, window, cx| {
                                        view.update(cx, |this, cx| {
                                            this.remove_chip(event, window, cx)
                                        })
                                        .ok();
                                    }
                                })
                                .bg(theme::background(t))
                                .border_color(theme::divider(t))
                                .text_color(theme::foreground(t)),
                        ),
                )
                .child(
                    Button::new(SEND_ID)
                        .primary()
                        .label("Send")
                        .disabled(!send)
                        .when_some(self.unavailable.filter(|_| !enabled), |b, why| {
                            b.tooltip(why)
                        })
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| this.send(window, cx)),
                        ),
                ),
        )
    }
}

/// Whether `turn` is answered with sources to list.
pub(super) fn has_sources(turn: &Turn) -> bool {
    matches!(turn.status, TurnStatus::Done) && !turn.sources.is_empty()
}

impl SlotAware for AskView {
    /// Wide enough for the sources beside the Thread ([`WIDE_REMS`]);
    /// redraws only on a change.
    fn set_slot(&mut self, slot: SlotContext, cx: &mut Context<Self>) {
        let wide = slot.width >= f64::from(WIDE_REMS) * slot.rem;
        if self.wide != wide {
            self.wide = wide;
            cx.notify();
        }
    }
}

impl Focusable for AskView {
    /// The sources list while it is wanted and drawn; the composer while it
    /// is wanted and the agent can answer; else the turn list.
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match (self.want, self.sources.as_ref()) {
            (Want::Sources, Some(sources)) if self.sources_drawn() => {
                sources.read(cx).focus_handle(cx)
            }
            (Want::Composer, _) if self.engine.is_some() => self.composer.read(cx).focus_handle(cx),
            _ => self.turns_focus.clone(),
        }
    }
}

impl AskView {
    /// The empty thread: what Ask does and the starter buttons, or, with no
    /// Ask engine, how to get one (and no buttons).
    fn render_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = theme::current(cx);
        let t = &*theme;
        let has_engine = self.engine.is_some();
        let text = if has_engine {
            EMPTY_INTRO
        } else {
            self.unavailable_text()
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .id(EMPTY_ID)
                    .test_support()
                    .role(Role::Label)
                    .aria_label(text)
                    .text_color(theme::muted(t))
                    .child(text),
            )
            .when(has_engine, |col| {
                col.child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            Button::new(EMPTY_INGEST_ID)
                                .ghost()
                                .small()
                                .label(EMPTY_INGEST_LABEL)
                                .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                                    cx.emit(AskEvent::Ingest);
                                })),
                        )
                        .when(self.wiki, |row| {
                            row.child(
                                Button::new(EMPTY_LINT_ID)
                                    .ghost()
                                    .small()
                                    .label(EMPTY_LINT_LABEL)
                                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                                        cx.emit(AskEvent::Lint);
                                    })),
                            )
                        }),
                )
            })
            .into_any_element()
    }

    /// The Thread column: the turn list, then the composer. Not drawn while
    /// the sources are drilled into, so not built then.
    fn render_thread(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let keys_live = self.turns_focus.is_focused(window);
        let theme = theme::current(cx);
        let t = &*theme;
        let selected = self.thread.selected().map(|turn| turn.id);
        let mut turns: Vec<AnyElement> = Vec::with_capacity(self.thread.turns().len() + 1);
        if self.thread.turns().is_empty() {
            turns.push(self.render_empty(cx));
        }
        for turn in self.thread.turns() {
            let is_selected = Some(turn.id) == selected;
            turns.push(self.render_turn(turn, is_selected, keys_live, cx));
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                scroll_frame(
                    div()
                        .id(TURNS_ID)
                        .test_support()
                        .track_focus(&self.turns_focus)
                        .role(Role::List)
                        .aria_label(TURNS_LABEL)
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .gap_4()
                        .px_3()
                        .py_3()
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                            if let Some(key) = input::key_down_input(event)
                                && this.turns_key(key, window, cx)
                            {
                                cx.stop_propagation();
                            }
                        }))
                        .children(turns),
                    &self.scroll,
                )
                .flex_1(),
            )
            .child(
                div()
                    .flex_none()
                    // A hairline: a physical boundary, not zoomed.
                    .h(px(1.))
                    .w_full()
                    .bg(theme::divider(t)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(self.render_composer(cx)),
            )
            .into_any_element()
    }
}

impl Render for AskView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rehome_focus_when_drilled(window, cx);
        let text = if self.engine.is_none() {
            self.unavailable_text()
        } else {
            COMPOSER_PLACEHOLDER
        };
        if std::mem::replace(&mut self.placeholder, text) != text {
            self.composer
                .update(cx, |input, cx| input.set_placeholder(text, window, cx));
        }
        let drilled = self.drilled();
        let wide_pane = self.sources_drawn() && self.wide;
        // Drawn only when drilled in or beside the Thread, never else.
        let part = self.render_sources_part(cx);
        let (drilled_part, pane_part) = if drilled { (part, None) } else { (None, part) };
        let thread = (!drilled).then(|| self.render_thread(window, cx));
        let root = if wide_pane {
            div().flex_row()
        } else {
            div().flex_col()
        };
        root.id(ASK_ID)
            .test_support()
            .role(Role::Group)
            .aria_label(view_registry::spec(DrawerView::Ask).name)
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            // A text or Markdown file dropped here is ingested. Not
            // `on_drop`: GPUI checks the hover there, and a file drag from
            // the system leaves the last input as it was, so after typing
            // the drop never landed. The drag's moves say where the files
            // are; either release listener (over the view or not, by GPUI's
            // hover) then takes them.
            .on_drag_move(
                cx.listener(|this, e: &DragMoveEvent<ExternalPaths>, _, cx| {
                    this.files_over = e
                        .bounds
                        .contains(&e.event.position)
                        .then(|| e.drag(cx).paths().to_vec());
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.release_files(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.release_files(cx)),
            )
            // A system file drag sends no press: a press starts another
            // gesture, so files from a drag that left the window go.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, _| this.files_over = None),
            )
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, _| {
                this.files_over = None;
            }))
            // The composer's keys that mean something else here (only the
            // composer's: the sources filter under a turn has its own).
            // Enter sends; Shift+Enter goes on to the composer, which adds a
            // line (the editor's two keys).
            .capture_action(cx.listener(|this, action: &Enter, window, cx| {
                if this.composer_focused(window, cx) && !action.shift {
                    this.send(window, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.composer_focused(window, cx) && this.paste_clipboard(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.composer_focused(window, cx) {
                    this.focus_turns(window, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if this.composer_focused(window, cx) && this.composer_text(cx).is_empty() {
                    this.select_step(true, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                if this.composer_focused(window, cx) && this.composer_text(cx).is_empty() {
                    this.select_step(false, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MovePageUp, window, cx| {
                if this.composer_focused(window, cx) {
                    this.scroll_by_key(Key::PageUp, window);
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MovePageDown, window, cx| {
                if this.composer_focused(window, cx) {
                    this.scroll_by_key(Key::PageDown, window);
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .when(drilled, |root| root.child(self.render_back_header(cx)))
            .when_some(drilled_part, |root, part| root.child(part))
            .children(thread)
            .when_some(pane_part, |root, part| root.child(part))
    }
}

// ---- The workspace's side ----------------------------------------------------

/// What showing the view goes on to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AskThen {
    /// Give the composer the keyboard (leader `a a`, F6).
    Composer,
    /// Start over, the composer then (leader `a n`, New).
    New,
    /// Regenerate the selected turn (leader `a r`).
    Regenerate,
    /// Read the selected turn's top source, the sources part expanded and
    /// its list given the keyboard (leader `a o`).
    Source,
    /// Put `task: ` in the composer and give it the keyboard (leader `a t`,
    /// "start a task"). Nothing is sent.
    Task,
}

impl Workspace {
    /// Build the Thread for the vault the window opened (empty, with the
    /// agent when `llm.toml` sets one up). The sources part follows the
    /// selected turn whether the view shows or not (`AskFlow` held showing:
    /// the part is the view's own, never a second surface to enter).
    pub(super) fn start_ask(
        &mut self,
        vault: Arc<NoteVault>,
        tx: AppTx,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.new(|cx| AskView::new(tx, vault, window, cx));
        self._ask_events = Some(cx.subscribe_in(&view, window, Self::on_ask_event));
        self.ask = Some(view);
        self.ask_flow.enter();
        // With `llm.toml` set up, ASK is there from the start.
        self.refresh_ask(cx);
    }

    /// This machine's `llm.toml`, found when the app started
    /// (`AppSettings::llm_path`); `None` without settings, as in a test.
    fn llm_path(&self) -> Option<SystemPath> {
        self.settings
            .as_ref()?
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .llm_path
            .clone()
    }

    /// Work out again who answers Ask from `llm.toml` as it is now: when the
    /// vault opens and on each route into Ask that does not find it shown,
    /// so an edited `llm.toml` takes effect then. A ready agent answers; a
    /// broken file keeps Ask off with its error; no file asks for an AI
    /// provider. Then the rail's ASK entry, the Thread's Ask engine and why
    /// nothing can answer follow. No vault: nothing to work out.
    pub(super) fn refresh_ask(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.vault() else {
            return;
        };
        let available = self.resolve_ask(&vault);
        self.ask_agent = available.agent;
        self.sync_rail_caps();
        if let Some(view) = self.ask.clone() {
            view.update(cx, |view, cx| {
                view.set_engine(available.engine, available.reason, cx);
            });
        }
        cx.notify();
    }

    /// Who answers Ask, from one read of `llm.toml` ([`availability::resolve`]).
    /// In a test, its Ask engine (`ask_test_engine`) answers in place of the
    /// one a valid file sets up.
    fn resolve_ask(&self, vault: &Arc<NoteVault>) -> AskAvailability {
        let available = availability::resolve(vault, &LlmFile::read(self.llm_path().as_ref()));
        #[cfg(test)]
        if let (Some(_), Some(engine)) = (&available.engine, self.ask_test_engine.clone()) {
            return AskAvailability {
                engine: Some(engine),
                ..available
            };
        }
        available
    }

    /// The rail's capabilities for what `llm.toml` said: a change rebuilds
    /// the rail, the rail cursor staying on its view when it can.
    pub(super) fn sync_rail_caps(&mut self) {
        let now = Caps::from_agent(self.ask_agent);
        if self.caps != now {
            let cursor = self.rail_cursor_view();
            self.caps = now;
            self.place_rail_cursor(cursor);
        }
    }

    /// Which gated views the rail offers now (tests).
    #[cfg(test)]
    pub(crate) fn caps(&self) -> Caps {
        self.caps
    }

    fn on_ask_event(
        &mut self,
        _: &Entity<AskView>,
        event: &AskEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            AskEvent::Copy => self.copy_answer(cx),
            AskEvent::Save => self.save_answer(cx),
            AskEvent::Dismiss => self.focus_ask_composer(window, cx),
            AskEvent::Ingest => self.ask_step(AskStep::Ingest, window, cx),
            AskEvent::Lint => self.ask_step(AskStep::Lint, window, cx),
            AskEvent::Input(citation) => self.after_ask_input(*citation, window, cx),
            AskEvent::Notice(text) => self.flash(text.clone(), cx),
            AskEvent::UndoExpired => self.remove_flash(CLEARED.into(), cx),
        }
    }

    /// Whether the view ASK is shown in a slot (with a vault to ask about).
    pub(crate) fn ask_shown(&self) -> bool {
        self.ask.is_some() && self.is_shown(DrawerView::Ask)
    }

    /// Why nothing can answer questions now.
    pub(crate) fn ask_unavailable(&self) -> Option<&'static str> {
        availability::ask_unavailable_message(self.ask_agent)
    }

    /// Why the leader's `+ask` `step` cannot run now, or `None` when it
    /// can. Copy and Save only read the thread; focusing the view or
    /// reading a source while it already shows needs nothing (the TUI's
    /// `open_ask_workspace`); New and Regenerate, and showing it, need an
    /// AI provider.
    pub(crate) fn ask_block(&self, step: AskStep) -> Option<&'static str> {
        if self.ask.is_none() {
            return Some(NO_WORKSPACE);
        }
        match step {
            AskStep::Copy | AskStep::Save => None,
            // A vault with no wiki is answered with the plain message, not
            // blocked here: the declaration is read when the step runs.
            AskStep::Lint => self.ask_unavailable(),
            AskStep::Ingest => self.ask_unavailable(),
            AskStep::Task => self.ask_unavailable(),
            AskStep::Focus | AskStep::Source if self.ask_shown() => None,
            AskStep::Focus | AskStep::Source | AskStep::New | AskStep::Regenerate => {
                self.ask_unavailable()
            }
        }
    }

    /// Why the leader's `drawer.ask` (a leader id shared with the TUI, hence
    /// "drawer") cannot show the view now: the rail's
    /// rule, an AI provider; a view already shown just takes the keyboard.
    pub(crate) fn ask_view_block(&self) -> Option<&'static str> {
        if self.ask.is_none() {
            return Some(NO_WORKSPACE);
        }
        if self.ask_shown() {
            return None;
        }
        self.ask_unavailable()
    }

    /// The leader's `drawer.ask`: the view shown where it is placed (its
    /// home, the right slot, when placed nowhere) with the keyboard, as any
    /// view the leader opens. Gated here too: a leaf sent on the channel
    /// skips the route block.
    pub(crate) fn open_ask_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ask_shown() {
            self.refresh_ask(cx);
        }
        if let Some(why) = self.ask_view_block() {
            self.flash(why, cx);
            return;
        }
        self.show_view(DrawerView::Ask, window, cx);
        cx.notify();
    }

    /// Run the leader's `+ask` `step` (also F6 = Focus, and the view's
    /// New): checked again here, since a leaf sent on the app channel skips
    /// the route block; a refused step flashes why.
    pub(crate) fn ask_step(&mut self, step: AskStep, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ask_shown() {
            self.refresh_ask(cx);
        }
        if let Some(why) = self.ask_block(step) {
            self.flash(why, cx);
            return;
        }
        match step {
            AskStep::Focus => self.enter_ask(AskThen::Composer, window, cx),
            AskStep::New => {
                // Refused while busy: the run's turn sends the reload of the
                // notes it changes.
                if self.ask.as_ref().is_some_and(|view| view.read(cx).busy()) {
                    self.flash(BUSY, cx);
                } else {
                    self.enter_ask(AskThen::New, window, cx);
                }
            }
            AskStep::Regenerate => self.enter_ask(AskThen::Regenerate, window, cx),
            AskStep::Copy => self.copy_answer(cx),
            AskStep::Save => self.save_answer(cx),
            AskStep::Source => self.enter_ask(AskThen::Source, window, cx),
            AskStep::Lint => {
                self.enter_ask(AskThen::Composer, window, cx);
                if let Some(view) = self.ask.clone() {
                    view.update(cx, |view, cx| view.lint(cx));
                }
            }
            AskStep::Task => self.enter_ask(AskThen::Task, window, cx),
            AskStep::Ingest => {
                // Refused up front, so nothing typed in the chooser is
                // thrown away; the confirm still checks (a turn can start
                // while the chooser is open).
                if self.ask.as_ref().is_some_and(|view| view.read(cx).busy()) {
                    self.flash(BUSY, cx);
                } else {
                    self.open_ingest_entry(window, cx);
                }
            }
        }
    }

    /// Show the view in its slot (where it is placed, else its home on the
    /// right) with the keyboard, then do `then`. The open note is not
    /// touched: Ask sits beside it.
    pub(crate) fn enter_ask(&mut self, then: AskThen, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.ask.clone() else {
            return;
        };
        if self.closing != Closing::Open {
            return;
        }
        // The vault's wiki may have changed since the last read: the
        // Lint button follows.
        view.update(cx, |view, cx| view.refresh_wiki(cx));
        match then {
            AskThen::Composer => view.update(cx, |view, cx| view.want_composer(cx)),
            AskThen::New => {
                if view.update(cx, |view, cx| view.clear(cx)) {
                    let action =
                        ToastAction::new(UNDO, |w, window, cx| w.undo_ask_clear(window, cx));
                    self.flash_with_action(CLEARED, action, cx);
                }
                if let Some(sources) = self.ask_sources.clone() {
                    sources.update(cx, |sources, cx| sources.reset(window, cx));
                }
            }
            AskThen::Regenerate => view.update(cx, |view, cx| view.regenerate(cx)),
            AskThen::Task => view.update(cx, |view, cx| view.task_draft(window, cx)),
            AskThen::Source => {
                // The TUI's `a o`: the part on the selected turn, its top
                // source in the reader, its list with the keyboard.
                self.sync_sources(window, cx);
                if let Some(sources) = self.ask_sources.clone() {
                    sources.update(cx, |sources, cx| sources.open_reader(0, window, cx));
                }
                view.update(cx, |view, cx| view.open_sources(cx));
            }
        }
        self.place_rail_cursor(Some(DrawerView::Ask));
        self.open_view_focused(DrawerView::Ask);
        self.tidy_layout(cx);
        self.apply_focus(window, cx);
        self.save_layout(cx);
        cx.notify();
    }

    /// Undo of New conversation (the toast's button): the cleared thread
    /// comes back, if no turn started since, and the toast goes.
    pub(crate) fn undo_ask_clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remove_flash(CLEARED.into(), cx);
        let Some(view) = self.ask.clone() else {
            return;
        };
        if view.update(cx, |view, cx| view.restore(cx)) {
            self.sync_sources(window, cx);
            cx.notify();
        }
    }

    /// Escape on the turn list or the sources list: the composer gets the
    /// keyboard. The one door for it: the keyboard stays in ASK's slot, so
    /// a zoom on it never ends (Esc never leaves zoom, ADR-0053), and with
    /// another leaf zoomed (ASK out of sight) nothing moves.
    pub(super) fn focus_ask_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.ask.clone() else {
            return;
        };
        let Some(slot) = self
            .layout
            .view_slot(&DrawerView::Ask)
            .filter(|slot| self.layout.shown(*slot) == Some(DrawerView::Ask))
        else {
            return;
        };
        if self
            .layout
            .zoomed()
            .is_some_and(|leaf| leaf != Leaf::Slot(slot))
        {
            return;
        }
        view.update(cx, |view, cx| view.dismiss_to_composer(cx));
        self.layout.focus(Focus::Leaf(Leaf::Slot(slot)));
        self.apply_focus(window, cx);
        cx.notify();
    }

    /// Copy the selected turn's answer, citations stripped (the TUI's
    /// `copy_selected`, its flash). Nothing selected: nothing.
    pub(crate) fn copy_answer(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.ask.as_ref().and_then(|v| v.read(cx).copy_text()) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.flash(COPIED, cx);
    }

    /// Save the selected turn as a note (the TUI's `save_selected`): the
    /// create dialog, offered on a free path under `ask/`, with the turn as
    /// the note's content. Nothing selected: nothing.
    pub(crate) fn save_answer(&mut self, cx: &mut Context<Self>) {
        let Some((path, content)) = self.ask.as_ref().and_then(|v| v.read(cx).save_payload())
        else {
            return;
        };
        self.offer_saved_answer(path, content, cx);
    }

    /// `FileOp::ShowCreateWithContent` (and Save as note): find the first
    /// free path from `path` on tokio — the dialog then names the note the
    /// create will really write — and offer to create it holding `content`.
    pub(crate) fn offer_saved_answer(
        &mut self,
        path: VaultPath,
        content: String,
        cx: &mut Context<Self>,
    ) {
        let Some(vault) = self.vault_or_flash(cx) else {
            return;
        };
        let free = tokio::spawn(async move { Ok::<_, String>(vault.free_note_path(&path).await) });
        self.ask_saving = Some(cx.spawn(async move |this, cx| {
            let free = tasks::joined(free).await;
            this.update(cx, |workspace, cx| {
                workspace.ask_saving = None;
                match free {
                    Ok(path) => workspace.offer_create_with(path, Some(content), cx),
                    Err(e) => workspace.flash_error(format!("Couldn't save the answer: {e}"), cx),
                }
            })
            .ok();
        }));
    }

    /// An Ask result from the app channel: an answer goes to the thread,
    /// shown or not; when it is the selected turn's, the sources part
    /// lists its new sources (`AskFlow::answer_ready`).
    pub(super) fn ask_data(&mut self, data: AskData, cx: &mut Context<Self>) {
        match data {
            AskData::AnswerReady {
                turn_id,
                result,
                actions,
                review,
                usage,
                coverage,
            } => {
                let Some(view) = self.ask.clone() else {
                    return;
                };
                view.update(cx, |view, cx| {
                    view.answer_ready(
                        turn_id,
                        result,
                        actions,
                        review,
                        usage,
                        coverage.map(|c| *c),
                        cx,
                    )
                });
                let selected = view.read(cx).selected_id();
                if self.ask_flow.answer_ready(turn_id, selected) {
                    self.with_window(cx, move |workspace, window, cx| {
                        workspace.refresh_sources(turn_id, window, cx)
                    });
                }
            }
            // The GUI's reader reads its note itself (the preview's task);
            // nothing sends this here.
            AskData::ReaderNote { .. } => {}
            // The run of a confirmed card: the shared glue settles it and
            // sends the reload and file notices itself.
            AskData::ActionsDone {
                turn_id,
                results,
                record,
            } => {
                if let Some(view) = self.ask.clone() {
                    view.update(cx, |view, cx| {
                        view.actions_done(turn_id, results, record, cx)
                    });
                }
            }
            // The undo of the last confirmed card: the shared glue settles
            // it and sends the notices.
            AskData::UndoDone { turn_id, result } => {
                if let Some(view) = self.ask.clone() {
                    view.update(cx, |view, cx| view.undo_done(turn_id, result, cx));
                }
            }
            // The vault's answer to an ingest start: the card, or the
            // follow-up at once.
            AskData::IngestStart { turn_id, start } => {
                if let Some(view) = self.ask.clone() {
                    view.update(cx, |view, cx| view.ingest_started(turn_id, start, cx));
                }
            }
        }
    }

    /// List `turn_id`'s sources in the sources part even when it lists
    /// that turn already (its answer landed), and record the sync.
    fn refresh_sources(&mut self, turn_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sources) = self
            .ask
            .as_ref()
            .and_then(|view| view.read(cx).turn_sources(turn_id))
        else {
            return;
        };
        if let Some(view) = self.ask_sources.clone() {
            view.update(cx, |view, cx| view.refresh(turn_id, sources, window, cx));
        }
        self.ask_flow.synced(turn_id);
    }
}
