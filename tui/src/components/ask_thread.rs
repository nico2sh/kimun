//! `ThreadPanel` — the editor area's Ask-workspace content (see CONTEXT.md:
//! **Ask workspace**, **Thread**). Owns the conversation `Thread`,
//! the docked question composer, and the live `AskEngine` (the in-app agent
//! when `llm.toml` sets up a model).
//!
//! The panel is a permanent resident of `PanelSet`, like the note editor:
//! its conversation survives the user switching the editor area to
//! another view because the panel itself is never dropped or moved. Losing the
//! Ask engine (no AI provider) disables the composer without evicting the thread —
//! the thread's answers are already local.
//!
//! Input runs through the inherent [`ThreadPanel::handle_input`], not the
//! `Component` trait method: the panel derives everything it needs (enabled
//! state, submission) from its own `engine`, so the trait `render` (and its
//! default no-op input) is all the generic `dyn Component` dispatch needs.

use std::ops::Range;
use std::sync::Arc;

use crate::agent::run::Limits;
use crate::ask::engine::AskEngine;
use crate::ask::task::{self, TASK_DRAFT, parse_task};
use kimun_core::NoteVault;
#[cfg(test)]
use kimun_core::nfs::VaultPath;
use ratatui::Frame;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[cfg(test)]
use crate::ask::AskSource;
use crate::ask::actions::{APP_ACTOR, agent_actor};
use crate::ask::actions::{ActionGroup, GroupState};
use crate::ask::diff::DiffLine;
use crate::ask::ingest::IngestStart;
use crate::ask::jobs::LintMode;
use crate::ask::save::SaveTarget;
use crate::ask::session::Typed;
use crate::ask::{Thread, Turn, TurnStatus, citations, save, session};
use crate::components::Component;
use crate::components::ask_composer::{AskComposer, ComposerOutcome};
use crate::components::event_state::EventState;
use crate::components::events::InputEvent;
use crate::components::hint_row::HintRow;
use crate::components::panel::panel_block;
use crate::logic::message::{AppMessage, AppTx, AskData};
use crate::settings::icons::Icons;
use crate::settings::themes::Theme;

/// Rows the docked composer box adds to its text lines: its borders.
const COMPOSER_BORDERS: u16 = 2;

/// Rows a PageUp/PageDown leaves visible from the previous view (shared
/// convention with `AttachmentView`).
const PAGE_OVERLAP: u16 = 2;

/// The synchronous half of a turn kickoff (see `ThreadPanel::begin_turn`):
/// the question, its pasted blocks, the history to send with it, and the new
/// turn's id.
type PendingTurn = (String, Vec<String>, Vec<(String, String)>, u64);

/// Which part of the Ask workspace has keyboard focus within the editor
/// area: the question composer, or the turn list above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadFocus {
    Composer,
    Turns,
}

/// What a single rendered row of the turn list belongs to — the last
/// `render_turns` call's row → data mapping, used for mouse hit-testing
/// (`handle_mouse`). `row_map[i]` describes the row at `turns_rect.y + i`.
enum RowSlot {
    /// A turn's question/status line — clicking anywhere on it selects the
    /// turn.
    Turn(u64),
    /// One word-wrapped line of a turn's answer body: the turn it belongs to,
    /// the line's byte range into `turn.answer`, and the line's column map
    /// (`rendered char index → byte offset within the sliced range`, from
    /// `markdown_lines::style_slice_mapped`). Because emphasis sigils are hidden
    /// in the rendered answer, a click's column no longer maps 1:1 to the source
    /// bytes — the map resolves it back so `citation_at_column` still lands on
    /// the right `[n]`.
    Answer {
        turn_id: u64,
        range: Range<usize>,
        col_map: Vec<usize>,
    },
    /// One line of an open action group's item list. A click toggles the item.
    CardItem { turn_id: u64, index: usize },
    /// The line holding the `Confirm` and `Dismiss` chips, with the columns
    /// (relative to the turn list) each chip covers.
    CardChips {
        turn_id: u64,
        confirm: Range<u16>,
        dismiss: Range<u16>,
    },
    /// The line holding the `Undo` chip of a finished group, at
    /// [`UNDO_COLS`].
    CardUndo { turn_id: u64 },
    /// The line holding the `Approve` and `Cancel` chips of a task's
    /// estimate, at [`APPROVE_COLS`] and [`CANCEL_COLS`].
    TaskChips { turn_id: u64 },
    /// The Switch control under item `index` of an open group: a click on
    /// `cols` moves the item between the wiki and the user's notes.
    CardSwitch {
        turn_id: u64,
        index: usize,
        cols: Range<u16>,
    },
    /// The Append instead control under item `index` of an open group: a
    /// click on `cols` turns the create into an append to the note made
    /// from the same source.
    CardAppend {
        turn_id: u64,
        index: usize,
        cols: Range<u16>,
    },
}

impl RowSlot {
    fn turn_id(&self) -> u64 {
        match self {
            RowSlot::Turn(id) => *id,
            RowSlot::Answer { turn_id, .. }
            | RowSlot::CardItem { turn_id, .. }
            | RowSlot::CardChips { turn_id, .. }
            | RowSlot::CardSwitch { turn_id, .. }
            | RowSlot::CardAppend { turn_id, .. }
            | RowSlot::CardUndo { turn_id }
            | RowSlot::TaskChips { turn_id } => *turn_id,
        }
    }
}

/// What a click on a row of the turn list landed on, beyond selecting the turn.
enum CardHit {
    Answer(Range<usize>, Vec<usize>),
    Item(usize),
    Switch(usize),
    AppendInstead(usize),
    Confirm,
    Dismiss,
    Undo,
    Approve,
    CancelTask,
}

/// A key press with no Ctrl or Alt held (Shift only changes the character).
fn plain(key: &KeyEvent) -> bool {
    !key.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

/// The Ask workspace's editor-area content: the conversation `Thread` plus
/// the docked question composer. See the module doc for lifetime notes.
pub struct ThreadPanel {
    thread: Thread,
    composer: AskComposer,
    /// The Ask engine that answers (the in-app agent), else `None`. Its presence is the single
    /// source of truth for whether the composer is enabled: losing the
    /// Ask engine disables submission without
    /// evicting the thread (the answers are already local — CONTEXT.md:
    /// **Ask workspace**).
    engine: Option<AskEngine>,
    /// Why Ask is unavailable while there is no Ask engine: the composer's
    /// title then. `None` falls back to [`ASK_NEEDS_PROVIDER`].
    ///
    /// [`ASK_NEEDS_PROVIDER`]: crate::ask::availability::ASK_NEEDS_PROVIDER
    unavailable: Option<&'static str>,
    /// The vault the questions are about. The ask job builds the vault
    /// context of the thread from it. `None` until the screen sets it, and a
    /// question without it goes without a context.
    vault: Option<Arc<NoteVault>>,
    focus: ThreadFocus,
    /// Topmost visible row of the flattened turn-lines list. While
    /// `follow_selection` is set the render keeps the selected turn in view;
    /// content-scroll keys (`PageUp`/`PageDown`/`Home`/`End`) and the wheel take
    /// it over.
    scroll: u16,
    /// True while the render owns `scroll` (keep the selected turn in view). A
    /// content-scroll key or wheel tick clears it; a selection move (`j`/`k`)
    /// re-arms it. Mirrors `PreviewPane`'s anchored/user-owned split.
    follow_selection: bool,
    /// One-shot: the next render scrolls so the selected turn's *end* is visible
    /// (bottom-follow), set when a turn is added or its answer completes so new
    /// content comes into view. Cleared by the render that honors it.
    bottom_follow_pending: bool,
    /// The turn list's viewport height from the last render — the page size for
    /// `PageUp`/`PageDown`.
    turns_height: u16,
    /// Citation `[n]` ordinal a click asked the Sources drawer to focus (NOT a
    /// vec position — the drawer resolves ordinal → row). Cleared on read via
    /// `take_citation_target`.
    citation_target: Option<usize>,
    /// The turn list's rect from the last render — mouse hit-testing base.
    turns_rect: Rect,
    /// The composer's rect from the last render — mouse hit-testing base.
    composer_rect: Rect,
    /// The action chips between the turns and the composer.
    actions: HintRow,
    /// Whether `actions` holds the `Save to the wiki` chip: the thread's
    /// vault has a wiki.
    actions_wiki: bool,
    /// Row → data mapping from the last render, scoped to `turns_rect`.
    row_map: Vec<RowSlot>,
    /// Glyph set (question-prompt chevron, …) resolved from `use_nerd_fonts`.
    /// Defaults to the ASCII set; `set_icons` swaps in the configured one.
    icons: Icons,
}

impl ThreadPanel {
    pub fn new() -> Self {
        Self {
            thread: Thread::default(),
            composer: AskComposer::new(),
            engine: None,
            unavailable: None,
            vault: None,
            focus: ThreadFocus::Composer,
            scroll: 0,
            follow_selection: true,
            bottom_follow_pending: false,
            turns_height: 0,
            citation_target: None,
            turns_rect: Rect::default(),
            composer_rect: Rect::default(),
            actions: action_chips(false),
            actions_wiki: false,
            row_map: Vec::new(),
            icons: Icons::new(false),
        }
    }

    /// Swap in the configured glyph set (nerd-font vs ASCII) — the Ask panel is
    /// resident, so `PanelSet` refreshes it here whenever icons are (re)built.
    pub fn set_icons(&mut self, icons: Icons) {
        self.icons = icons;
    }

    /// Set (or clear) the Ask engine — the single injection point
    /// `PanelSet::set_ask_engine` drives. A present Ask engine enables the
    /// composer; `None` disables it without touching the thread.
    pub fn set_engine(&mut self, engine: Option<AskEngine>) {
        self.engine = engine;
    }

    /// Set why Ask is unavailable (the composer's title while there is no
    /// Ask engine): an AI provider to set up, or the `llm.toml` error.
    /// `PanelSet::set_ask_unavailable` drives it.
    pub fn set_unavailable(&mut self, reason: Option<&'static str>) {
        self.unavailable = reason;
    }

    /// The composer's title: the prompt, or why nothing can answer.
    pub(crate) fn composer_title(&self) -> &'static str {
        if self.engine.is_some() {
            "Ask a question"
        } else {
            self.unavailable
                .unwrap_or(crate::ask::availability::ASK_NEEDS_PROVIDER)
        }
    }

    /// Set the vault the questions are about. `PanelSet::set_ask_vault`
    /// drives it.
    pub fn set_vault(&mut self, vault: Option<Arc<NoteVault>>) {
        self.vault = vault;
    }

    /// Whether the vault of the questions is set.
    #[cfg(test)]
    pub fn has_vault(&self) -> bool {
        self.vault.is_some()
    }

    /// Whether an Ask engine is set — i.e. the composer can submit.
    pub fn has_engine(&self) -> bool {
        self.engine.is_some()
    }

    /// Move keyboard focus to the question composer (leader `a a` / the Ask
    /// shortcut land here).
    pub fn focus_composer(&mut self) {
        self.focus = ThreadFocus::Composer;
    }

    /// Put `text` in the composer, focus it, and send nothing (tests: a
    /// typed draft).
    #[cfg(test)]
    pub(crate) fn prefill_composer(&mut self, text: &str) {
        self.composer.set_value(text);
        self.focus = ThreadFocus::Composer;
    }

    /// Put the word `ingest` in front of the draft and give the composer the
    /// keys (the leaf `a i`). An empty draft becomes `ingest `. A draft that
    /// already starts with the word stays as it is, and any other draft is
    /// kept after the word, so nothing typed is lost.
    pub(crate) fn ingest_draft(&mut self) {
        let draft = self.composer.value().trim_start().to_string();
        // The pasted blocks stay, after the typed text.
        let first = draft.split_whitespace().next().unwrap_or("");
        let text = if draft.is_empty() {
            "ingest ".to_string()
        } else if first.eq_ignore_ascii_case("ingest") {
            draft
        } else {
            format!("ingest {draft}")
        };
        self.composer.set_value(&text);
        self.focus = ThreadFocus::Composer;
    }

    /// Put `task: ` in front of the draft and give the composer the keys
    /// (the leaf `a t`, "start a task"). A draft that already starts with
    /// `task:` stays as it is; any other draft is kept after it. Nothing is
    /// sent.
    pub(crate) fn task_draft(&mut self) {
        let draft = self.composer.value().trim_start().to_string();
        let text = if parse_task(&draft).is_some() {
            draft
        } else {
            format!("{TASK_DRAFT}{draft}")
        };
        self.composer.set_value(&text);
        self.focus = ThreadFocus::Composer;
    }

    /// Whether the composer has the keys of the panel.
    #[cfg(test)]
    pub(crate) fn composer_focused(&self) -> bool {
        self.focus == ThreadFocus::Composer
    }

    /// The typed text in the composer, without its pasted blocks.
    #[cfg(test)]
    pub(crate) fn composer_value(&self) -> String {
        self.composer.value()
    }

    /// The chips of the composer's pasted blocks.
    #[cfg(test)]
    pub(crate) fn composer_chips(&self) -> Vec<String> {
        self.composer.chip_labels()
    }

    pub fn thread(&self) -> &Thread {
        &self.thread
    }

    pub fn thread_mut(&mut self) -> &mut Thread {
        &mut self.thread
    }

    /// The source row a citation click asked to be focused, if any — cleared
    /// on read.
    pub fn take_citation_target(&mut self) -> Option<usize> {
        self.citation_target.take()
    }

    // ── Input ────────────────────────────────────────────────────────────

    /// Handle an input event. Submission/regeneration derive from the panel's
    /// own `engine`: with no Ask engine the composer is disabled and nothing is
    /// ever spawned (no orphaned `Thinking` turn).
    pub fn handle_input(&mut self, event: &InputEvent, tx: &AppTx) -> EventState {
        match event {
            InputEvent::Key(key) => self.handle_key(key, tx),
            InputEvent::Mouse(mouse) => self.handle_mouse(mouse, tx),
            InputEvent::Paste(text) => self.handle_paste(text),
        }
    }

    /// A bracketed paste goes into the composer when it has focus, every
    /// line of it: a long one as a chip (see [`AskComposer::insert_paste`]).
    fn handle_paste(&mut self, text: &str) -> EventState {
        if self.focus != ThreadFocus::Composer {
            return EventState::NotConsumed;
        }
        self.composer.insert_paste(text);
        EventState::Consumed
    }

    pub fn handle_data(&mut self, data: AskData) {
        // `ActionsDone` is not handled here: it goes through
        // `session::actions_done`, which sends the notices first.
        if let AskData::AnswerReady {
            turn_id,
            result,
            actions,
            review,
            usage,
            coverage,
        } = data
        {
            // Bottom-follow only when the turn that just completed is the one
            // being read: regenerating an older turn while reading another must
            // not yank the scroll to the completed (unselected) turn's end.
            let completed_is_selected = self.thread.selected().map(|t| t.id) == Some(turn_id);
            match result {
                Ok((answer, sources)) => {
                    let done = self
                        .thread
                        .complete_with_review(turn_id, answer, sources, actions, &review, usage);
                    if done {
                        self.thread.set_coverage(turn_id, coverage.map(|c| *c));
                    }
                    if done && completed_is_selected {
                        // The answer landed: bring its (now full) content into
                        // view so a long answer doesn't complete off-screen.
                        self.follow_bottom();
                    }
                }
                Err(e) => {
                    if self.thread.fail(turn_id, e) && completed_is_selected {
                        self.follow_bottom();
                    }
                }
            }
        }
        // `ReaderNote` is addressed to the source reader, not here.
    }

    /// Arm bottom-follow: the next render scrolls the selected turn's end into
    /// view. Also re-arms selection-follow so a prior manual scroll doesn't
    /// suppress it.
    fn follow_bottom(&mut self) {
        self.follow_selection = true;
        self.bottom_follow_pending = true;
    }

    /// Scroll the content by `delta` rows, taking the offset over from the
    /// selection-follow anchor (mirrors `PreviewPane`'s user-owned scroll). The
    /// upper bound is clamped by the next render against the wrapped-row total.
    fn content_scroll_by(&mut self, delta: i32) {
        self.follow_selection = false;
        self.bottom_follow_pending = false;
        self.scroll = if delta < 0 {
            self.scroll.saturating_sub((-delta) as u16)
        } else {
            self.scroll.saturating_add(delta as u16)
        };
    }

    fn handle_key(&mut self, key: &KeyEvent, tx: &AppTx) -> EventState {
        match self.focus {
            ThreadFocus::Composer => self.handle_composer_key(key, tx),
            ThreadFocus::Turns => self.handle_turns_key(key, tx),
        }
    }

    fn handle_composer_key(&mut self, key: &KeyEvent, tx: &AppTx) -> EventState {
        if key.code == KeyCode::Esc {
            self.focus = ThreadFocus::Turns;
            return EventState::Consumed;
        }
        match self.composer.handle_key(key) {
            ComposerOutcome::Submit => {
                self.submit(tx);
                EventState::Consumed
            }
            ComposerOutcome::NotConsumed => EventState::NotConsumed,
            ComposerOutcome::Changed | ComposerOutcome::Consumed => EventState::Consumed,
        }
    }

    fn handle_turns_key(&mut self, key: &KeyEvent, tx: &AppTx) -> EventState {
        // Page size for content scrolling, leaving a little overlap (mirrors
        // AttachmentView / the note preview).
        let page = self.turns_height.saturating_sub(PAGE_OVERLAP).max(1) as i32;
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.thread.select_prev();
                // A selection move re-arms keep-in-view over any manual scroll.
                self.follow_selection = true;
                EventState::Consumed
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.thread.select_next();
                self.follow_selection = true;
                EventState::Consumed
            }
            // Content scrolling for reading within a long turn — plain,
            // selection-independent, like the preview/attachment surfaces.
            KeyCode::PageUp => {
                self.content_scroll_by(-page);
                EventState::Consumed
            }
            KeyCode::PageDown => {
                self.content_scroll_by(page);
                EventState::Consumed
            }
            KeyCode::Home => {
                self.content_scroll_by(-(u16::MAX as i32));
                EventState::Consumed
            }
            KeyCode::End => {
                self.content_scroll_by(u16::MAX as i32);
                EventState::Consumed
            }
            KeyCode::Char('i') | KeyCode::Char('/') => {
                self.focus = ThreadFocus::Composer;
                EventState::Consumed
            }
            KeyCode::Char('y') => {
                self.copy_selected(tx);
                EventState::Consumed
            }
            KeyCode::Char('e') => {
                self.save_selected(SaveTarget::Note, tx);
                EventState::Consumed
            }
            // `E` exists only in a vault with a wiki (spec Q25).
            KeyCode::Char('E') if self.thread.has_wiki() => {
                self.save_selected(SaveTarget::WikiPage, tx);
                EventState::Consumed
            }
            KeyCode::Char('r') => {
                self.regenerate_selected(tx);
                EventState::Consumed
            }
            // A task's estimate takes `a` (Approve) and `x` (Cancel) while it
            // waits; it has no card, so `x` is free.
            KeyCode::Char('a') if plain(key) && self.thread.selected_pending_task().is_some() => {
                self.approve_selected(tx);
                EventState::Consumed
            }
            KeyCode::Char('x') if plain(key) && self.thread.selected_pending_task().is_some() => {
                self.cancel_selected();
                EventState::Consumed
            }
            // The action group card keys only exist while the selected turn
            // has an open group; otherwise they stay unhandled.
            KeyCode::Char(c @ '1'..='9') if plain(key) && self.selected_group_open() => {
                self.toggle_item(c as usize - '1' as usize);
                EventState::Consumed
            }
            KeyCode::Char('c') if plain(key) && self.selected_group_open() => {
                self.confirm_selected(tx);
                EventState::Consumed
            }
            KeyCode::Char('x') if plain(key) && self.selected_group_open() => {
                self.dismiss_selected(tx);
                EventState::Consumed
            }
            // `w` moves every create and append that can switch between the
            // wiki and the user's notes, as `d` opens every list.
            KeyCode::Char('w') if plain(key) && self.selected_switch_hint().is_some() => {
                if let Some(id) = self.thread.selected().map(|t| t.id)
                    && let Some(group) = self.thread.group_mut(id)
                {
                    group.switch_all();
                }
                EventState::Consumed
            }
            KeyCode::Char('u') if plain(key) && self.selected_group_can_undo() => {
                self.undo_selected(tx);
                EventState::Consumed
            }
            // `d` opens or closes the list of every item that has one.
            // It also works after a confirm, when a long list may be open.
            KeyCode::Char('d') if plain(key) && self.selected_group_has_details() => {
                self.toggle_details_selected();
                EventState::Consumed
            }
            _ => EventState::NotConsumed,
        }
    }

    /// True when the selected turn holds an `Open` action group.
    fn selected_group_open(&self) -> bool {
        self.thread.selected_open_group().is_some()
    }

    /// The hint of `w` for the selected turn's open group, `None` when no
    /// item can move between the wiki and the user's notes.
    fn selected_switch_hint(&self) -> Option<&'static str> {
        self.thread
            .selected()
            .and_then(|t| t.actions.as_ref())
            .and_then(ActionGroup::switch_hint)
    }

    /// Whether the selected turn's action group has an item to confirm.
    fn selected_group_has_items(&self) -> bool {
        self.thread
            .selected()
            .and_then(|t| t.actions.as_ref())
            .is_some_and(|g| !g.items.is_empty())
    }

    /// Whether the selected turn's action group is on screen and has an item
    /// with a list.
    fn selected_group_has_details(&self) -> bool {
        self.thread
            .selected()
            .and_then(|t| t.actions.as_ref())
            .is_some_and(|g| g.can_toggle_details())
    }

    fn toggle_item(&mut self, index: usize) {
        let Some(id) = self.thread.selected().map(|t| t.id) else {
            return;
        };
        self.toggle_item_of(id, index);
    }

    /// Opens the list of every item with one in the selected turn's group, or
    /// closes them all when they are all open.
    fn toggle_details_selected(&mut self) {
        let Some(id) = self.thread.selected().map(|t| t.id) else {
            return;
        };
        if let Some(group) = self.thread.group_mut(id) {
            group.toggle_all_details();
        }
    }

    fn toggle_item_of(&mut self, id: u64, index: usize) {
        session::toggle_item(&mut self.thread, id, index);
    }

    fn dismiss_selected(&mut self, tx: &AppTx) {
        if let Some(id) = self.thread.selected().map(|t| t.id) {
            self.dismiss_group(id, tx);
        }
    }

    /// Dismiss the group of turn `id`. A dismissed part of a long source
    /// is skipped, and the next part starts.
    fn dismiss_group(&mut self, id: u64, tx: &AppTx) {
        session::dismiss_group(&mut self.thread, id);
        self.continue_parts(id, tx);
    }

    /// Start the next part of a long source once the part of turn
    /// `turn_id` is decided ([`session::continue_parts`]).
    pub(crate) fn continue_parts(&mut self, turn_id: u64, tx: &AppTx) {
        if session::continue_parts(
            &mut self.thread,
            self.engine.as_ref(),
            self.vault.as_ref(),
            turn_id,
            tx,
        ) {
            self.follow_bottom();
        }
    }

    fn confirm_selected(&mut self, tx: &AppTx) {
        if let Some(id) = self.thread.selected().map(|t| t.id) {
            self.confirm_group(id, tx);
        }
    }

    /// Start the job for the ticked items of turn `id`. Without a vault the
    /// group stays open; `begin` itself refuses a second start.
    fn confirm_group(&mut self, id: u64, tx: &AppTx) {
        session::confirm_group(&mut self.thread, self.vault.as_ref(), id, tx);
    }

    fn approve_selected(&mut self, tx: &AppTx) {
        if let Some(id) = self.thread.selected_pending_task() {
            self.approve_task(id, tx);
        }
    }

    /// Run task `id` with its higher limits: the user approved its
    /// estimate ([`session::approve_task`]).
    fn approve_task(&mut self, id: u64, tx: &AppTx) {
        if session::approve_task(
            &mut self.thread,
            self.engine.as_ref(),
            self.vault.as_ref(),
            id,
            tx,
        ) {
            self.follow_bottom();
        }
    }

    fn cancel_selected(&mut self) {
        if let Some(id) = self.thread.selected_pending_task() {
            session::cancel_task(&mut self.thread, id);
        }
    }

    /// True when the selected turn's group offers `Undo`.
    fn selected_group_can_undo(&self) -> bool {
        self.thread
            .selected()
            .is_some_and(|t| self.thread.can_undo(t.id))
    }

    fn undo_selected(&mut self, tx: &AppTx) {
        if let Some(id) = self.thread.selected().map(|t| t.id) {
            self.undo_group(id, tx);
        }
    }

    /// Undo the group of turn `id`, the last confirmed one.
    fn undo_group(&mut self, id: u64, tx: &AppTx) {
        session::undo_group(&mut self.thread, self.vault.as_ref(), id, tx);
    }

    fn handle_mouse(&mut self, mouse: &MouseEvent, tx: &AppTx) -> EventState {
        if let Some(key) = self.actions.hit(mouse) {
            self.run_action(key.code, tx);
            return EventState::Consumed;
        }
        let pos = Position {
            x: mouse.column,
            y: mouse.row,
        };
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if self.composer_rect.contains(pos) {
                    self.focus = ThreadFocus::Composer;
                    return EventState::Consumed;
                }
                if !self.turns_rect.contains(pos) {
                    return EventState::NotConsumed;
                }
                self.focus = ThreadFocus::Turns;
                self.click_turns(mouse, tx);
                EventState::Consumed
            }
            MouseEventKind::ScrollUp if self.turns_rect.contains(pos) => {
                self.content_scroll_by(-1);
                EventState::Consumed
            }
            MouseEventKind::ScrollDown if self.turns_rect.contains(pos) => {
                self.content_scroll_by(1);
                EventState::Consumed
            }
            _ => EventState::NotConsumed,
        }
    }

    /// Run an action chip. The chips act on the thread whatever holds the
    /// keyboard — unlike the keys, which belong to Turns (`y`/`e`/`r`) or the
    /// composer (Enter) — so each calls its action directly.
    fn run_action(&mut self, code: KeyCode, tx: &AppTx) {
        match code {
            KeyCode::Enter => self.submit(tx),
            KeyCode::Char('y') => self.copy_selected(tx),
            KeyCode::Char('e') => self.save_selected(SaveTarget::Note, tx),
            KeyCode::Char('E') if self.thread.has_wiki() => {
                self.save_selected(SaveTarget::WikiPage, tx)
            }
            KeyCode::Char('r') => self.regenerate_selected(tx),
            // Starting over also resets the Sources drawer, which this panel
            // does not own — the leader action does both.
            KeyCode::Char('n') => {
                tx.send(AppMessage::ExecuteLeaderAction(
                    crate::keys::leader::LeaderAction::AskNew,
                ))
                .ok();
            }
            _ => {}
        }
    }

    /// Enable the chips that can act right now: Send needs an Ask engine and a
    /// question; the turn actions and New need a turn.
    /// The `Save to the wiki` chip shows only in a vault with a wiki.
    fn sync_actions(&mut self) {
        let wiki = self.thread.has_wiki();
        if wiki != self.actions_wiki {
            self.actions = action_chips(wiki);
            self.actions_wiki = wiki;
        }
        let has_turn = self.thread.selected().is_some();
        self.actions
            .set_enabled(0, self.engine.is_some() && !self.composer.is_blank());
        // Copy, the save chips, Regenerate and New.
        for i in 1..save::targets(wiki).len() + 4 {
            self.actions.set_enabled(i, has_turn);
        }
    }

    /// Resolve a click inside `turns_rect` against the last render's
    /// `row_map`: selects the clicked turn, and — for a click landing on an
    /// answer line — resolves the column to a citation, marking
    /// `citation_target` when it's in range of the turn's sources.
    fn click_turns(&mut self, mouse: &MouseEvent, tx: &AppTx) {
        let idx = (mouse.row - self.turns_rect.y) as usize;
        let col = mouse.column.saturating_sub(self.turns_rect.x);
        let hit = self.row_map.get(idx).map(|slot| match slot {
            RowSlot::Turn(id) => (*id, None),
            RowSlot::Answer {
                turn_id,
                range,
                col_map,
            } => (
                *turn_id,
                Some(CardHit::Answer(range.clone(), col_map.clone())),
            ),
            RowSlot::CardItem { turn_id, index } => (*turn_id, Some(CardHit::Item(*index))),
            RowSlot::CardChips {
                turn_id,
                confirm,
                dismiss,
            } => {
                let chip = if confirm.contains(&col) {
                    Some(CardHit::Confirm)
                } else if dismiss.contains(&col) {
                    Some(CardHit::Dismiss)
                } else {
                    None
                };
                (*turn_id, chip)
            }
            RowSlot::CardUndo { turn_id } => {
                (*turn_id, UNDO_COLS.contains(&col).then_some(CardHit::Undo))
            }
            RowSlot::TaskChips { turn_id } => {
                let chip = if APPROVE_COLS.contains(&col) {
                    Some(CardHit::Approve)
                } else if CANCEL_COLS.contains(&col) {
                    Some(CardHit::CancelTask)
                } else {
                    None
                };
                (*turn_id, chip)
            }
            RowSlot::CardSwitch {
                turn_id,
                index,
                cols,
            } => (
                *turn_id,
                cols.contains(&col).then_some(CardHit::Switch(*index)),
            ),
            RowSlot::CardAppend {
                turn_id,
                index,
                cols,
            } => (
                *turn_id,
                cols.contains(&col)
                    .then_some(CardHit::AppendInstead(*index)),
            ),
        });
        let Some((turn_id, card_hit)) = hit else {
            return;
        };
        self.select_turn(turn_id);
        match card_hit {
            Some(CardHit::Item(index)) => self.toggle_item_of(turn_id, index),
            Some(CardHit::Switch(index)) => {
                if let Some(group) = self.thread.group_mut(turn_id) {
                    group.switch_zone(index);
                }
            }
            Some(CardHit::AppendInstead(index)) => {
                if let Some(group) = self.thread.group_mut(turn_id) {
                    group.append_instead(index);
                }
            }
            Some(CardHit::Confirm) => self.confirm_group(turn_id, tx),
            Some(CardHit::Dismiss) => self.dismiss_group(turn_id, tx),
            Some(CardHit::Undo) => self.undo_group(turn_id, tx),
            Some(CardHit::Approve) => self.approve_task(turn_id, tx),
            Some(CardHit::CancelTask) => {
                session::cancel_task(&mut self.thread, turn_id);
            }
            Some(CardHit::Answer(range, col_map)) => self.click_answer(range, col_map, col),
            None => {}
        }
    }

    /// Resolve a click on an answer line to a citation, marking
    /// `citation_target` when it is in range of the turn's sources.
    fn click_answer(&mut self, range: Range<usize>, col_map: Vec<usize>, col: u16) {
        let Some(turn) = self.thread.selected() else {
            return;
        };
        let Some(citation_idx) = citation_at_column(&turn.answer[range], &col_map, col) else {
            return;
        };
        // Resolve `[n]` through the pairing seam (by ordinal, not vec position);
        // store the ordinal itself — the Sources panel translates it to a row.
        if turn.source_for_citation(citation_idx).is_some() {
            self.citation_target = Some(citation_idx);
        }
    }

    /// Move the thread's selection to turn `id`. No-op when `id` is already
    /// selected or unknown.
    fn select_turn(&mut self, id: u64) {
        if self.thread.selected().map(|t| t.id) == Some(id) {
            return;
        }
        let Some(target_idx) = self.thread.turns().iter().position(|t| t.id == id) else {
            return;
        };
        self.thread.select_index(target_idx);
    }

    // ── Turn actions ─────────────────────────────────────────────────────

    /// Pre-spawn half of `submit`, factored out for testability: validates
    /// that an Ask engine is present and the composer text is non-empty, pushes a
    /// `Thinking` turn, and returns what the spawn needs. `None` — and no
    /// thread mutation — when there is no Ask engine or the composer is
    /// (effectively) empty. Checking the Ask engine here (not just in `submit`) is
    /// what keeps a clientless submit from orphaning a forever-`Thinking` turn.
    fn begin_turn(&mut self) -> Option<PendingTurn> {
        self.engine.as_ref()?;
        let (question, pasted) = self.composer.take();
        let question = question.trim().to_string();
        if question.is_empty() && pasted.is_empty() {
            return None;
        }
        // Read history before `ask()` pushes the new turn — `Thread::history`
        // already excludes the in-flight turn either way, so this ordering
        // isn't load-bearing, but it matches the eventual spawn's intent.
        let (history, turn_id) =
            session::begin_question(&mut self.thread, &question, pasted.clone());
        // The new turn is selected; bring it (and its incoming answer) into view.
        self.follow_bottom();
        Some((question, pasted, history, turn_id))
    }

    /// Submit the composer's question. `begin_turn` already guarantees an
    /// Ask engine is present (else it pushes no turn), so this spawns the ask job,
    /// delivering `AppMessage::Ask(AskData::AnswerReady)` on completion.
    fn submit(&mut self, tx: &AppTx) {
        // A pasted block never takes part in command parsing: with one, the
        // typed text is a question, so "ingest this" reaches the model.
        let typed = if self.composer.has_chips() {
            Typed::Question
        } else {
            session::start_typed(
                &mut self.thread,
                self.engine.as_ref(),
                self.vault.as_ref(),
                &self.composer.value(),
                tx,
            )
        };
        match typed {
            Typed::Ingest(started) | Typed::Lint(started) => {
                if started {
                    self.composer.clear();
                    self.follow_bottom();
                }
                return;
            }
            Typed::Busy => {
                // The typed text stays in the box.
                tx.send(AppMessage::FlashMessage(session::BUSY.to_string()))
                    .ok();
                return;
            }
            Typed::Task(started) => {
                // The estimate waits for `a` or `x`: the turn list takes
                // the keys.
                if started {
                    self.composer.clear();
                    self.focus = ThreadFocus::Turns;
                    self.follow_bottom();
                }
                return;
            }
            Typed::TaskHint => {
                // The typed text stays in the box.
                tx.send(AppMessage::FlashMessage(task::TASK_HINT.to_string()))
                    .ok();
                return;
            }
            Typed::Question => {}
        }
        let Some((question, pasted, history, turn_id)) = self.begin_turn() else {
            return;
        };
        let Some(engine) = self.engine.clone() else {
            return;
        };
        self.spawn_ask(
            tx,
            &engine,
            session::TurnRequest {
                question,
                pasted,
                history,
                turn_id,
                lint: LintMode::Off,
                results: None,
                limits: Limits::CHAT,
            },
        );
    }

    /// Start the lint turn of the leader menu: the turn shows `Lint wiki` and
    /// the job runs the wiki check. Does nothing without an Ask engine, so no
    /// orphaned `Thinking` turn. While Ask is busy it flashes the busy message.
    pub(crate) fn submit_lint(&mut self, tx: &AppTx) {
        match session::submit_lint(
            &mut self.thread,
            self.engine.as_ref(),
            self.vault.as_ref(),
            tx,
        ) {
            session::LintStart::Started => self.follow_bottom(),
            session::LintStart::Busy => {
                tx.send(AppMessage::FlashMessage(session::BUSY.to_string()))
                    .ok();
            }
            session::LintStart::NoEngine => {}
        }
    }

    /// Settle the start turn `turn_id` with what the vault found: the first
    /// card, the follow-up at once, or the error as the turn's message.
    pub(crate) fn handle_ingest_start(
        &mut self,
        turn_id: u64,
        start: Result<IngestStart, String>,
        tx: &AppTx,
    ) {
        // Bottom-follow only when the turn is the one being read, as for an
        // answer: a start for another turn (or one that is gone) must not
        // move the scroll.
        let start_is_selected = self.thread.selected().map(|t| t.id) == Some(turn_id);
        session::handle_ingest_start(
            &mut self.thread,
            self.engine.as_ref(),
            self.vault.as_ref(),
            turn_id,
            start,
            tx,
        );
        if start_is_selected {
            self.follow_bottom();
        }
    }

    /// After the first card ran: when it finished well, start the follow-up
    /// with the note it saved. A failed or dismissed card starts nothing.
    #[cfg(test)]
    pub(crate) fn continue_ingest(&mut self, turn_id: u64, tx: &AppTx) {
        if session::continue_ingest(
            &mut self.thread,
            self.engine.as_ref(),
            self.vault.as_ref(),
            turn_id,
            tx,
        ) {
            self.follow_bottom();
        }
    }

    /// Record the results of the action run of turn `turn_id`, send the
    /// notices of the changed notes, and start the ingest follow-up when the
    /// first card finished well.
    pub(crate) fn actions_done(
        &mut self,
        turn_id: u64,
        results: Vec<(usize, Result<crate::ask::actions::ItemDone, String>)>,
        record: Option<kimun_core::UndoRecord>,
        tx: &AppTx,
    ) {
        if session::actions_done(
            &mut self.thread,
            self.engine.as_ref(),
            self.vault.as_ref(),
            turn_id,
            results,
            record,
            tx,
        ) {
            self.follow_bottom();
        }
    }

    /// Record the outcome of the undo of turn `turn_id`'s group and send the
    /// notices of the notes it put back or removed.
    pub(crate) fn undo_done(
        &mut self,
        turn_id: u64,
        result: Result<kimun_core::UndoReport, String>,
        tx: &AppTx,
    ) {
        session::undo_done(&mut self.thread, turn_id, result, tx);
    }

    /// Rewind the selected turn back to `Thinking` and re-ask its question.
    /// The agent always re-retrieves context, so the completion carries fresh
    /// sources — the `[n]` markers in the new answer are numbered against that
    /// fresh context, and replacing the turn's sources keeps citations, reader
    /// targets, and saved-note wikilinks aligned. (`Thread::regenerate` leaves
    /// the old sources in place while the turn is `Thinking`, so the previous
    /// evidence stays visible during regeneration; only completion swaps them.)
    /// No-op without an Ask engine, when the selected turn is currently in
    /// flight, or while its action group runs (`Thread::regenerate` rejects
    /// both cases). The Ask engine is checked
    /// first, before any rewind, so a clientless regenerate leaves the turn
    /// `Done` rather than orphaning it as `Thinking`. A turn that cannot run
    /// again ([`crate::ask::Thread::can_regenerate`]) flashes why not.
    /// Leader `a r`.
    pub(crate) fn regenerate_selected(&mut self, tx: &AppTx) {
        let Some(id) = self.thread.selected().map(|t| t.id) else {
            return;
        };
        if let Err(why) = self.thread.can_regenerate(id) {
            tx.send(AppMessage::FlashMessage(why.to_string())).ok();
            return;
        }
        session::regenerate(
            &mut self.thread,
            self.engine.as_ref(),
            self.vault.as_ref(),
            id,
            tx,
        );
    }

    /// Spawn the ask job ([`crate::ask::jobs::ask`]) for `turn_id`: it calls
    /// the Ask engine with the question and history and delivers an
    /// `AskData::AnswerReady` on completion. Shared verbatim by `submit` and
    /// `regenerate_selected` — both re-retrieve, so both take the fresh
    /// sources from the response. The job gets the vault and the context slot
    /// of the thread, so the thread sends the same vault context each time.
    fn spawn_ask(&self, tx: &AppTx, engine: &AskEngine, request: session::TurnRequest) {
        session::spawn_ask(&self.thread, engine, self.vault.as_ref(), tx, request);
    }

    /// Copy the selected turn's answer (citation markers stripped) to the OS
    /// clipboard, reusing the shared [`crate::logic::clipboard::yank`] seam.
    /// Leader `a y`.
    pub(crate) fn copy_selected(&self, tx: &AppTx) {
        let Some(turn) = self.thread.selected() else {
            return;
        };
        crate::logic::clipboard::yank(save::copy_text(turn), "answer copied", tx);
    }

    /// The save keys of the hint: `e`, and `E` in a vault with a wiki.
    fn save_hints(&self) -> Vec<(String, String)> {
        save::targets(self.thread.has_wiki())
            .iter()
            .map(|target| {
                let (key, label) = save_chip(*target);
                (key.to_string(), label.to_string())
            })
            .collect()
    }

    /// Save the selected turn (**Saved answer**) to `target`: the note
    /// target opens the create-note dialog pre-filled (the dialog owns
    /// validation and the create; leader `a s`), the wiki target creates a
    /// wiki page at once and opens it (`E`, in a vault with a wiki). The
    /// page is stamped by the actor of the thread's Ask actions.
    pub(crate) fn save_selected(&self, target: SaveTarget, tx: &AppTx) {
        let Some(turn) = self.thread.selected() else {
            return;
        };
        let actor = match &self.engine {
            Some(engine) => agent_actor(&engine.model),
            None => APP_ACTOR.to_string(),
        };
        save::save(turn, target, self.vault.clone(), actor, tx);
    }

    // ── Render ───────────────────────────────────────────────────────────

    fn render_turns(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, focused: bool) {
        self.turns_rect = rect;

        // The question line gets a strong identity (accent + bold + a chevron
        // prompt glyph); turns are parted by a theme-dimmed horizontal rule.
        let md = crate::components::markdown_lines::MdStyles::from_theme(theme);
        let styles = TurnStyles {
            question: Style::default()
                .fg(theme.accent.to_ratatui())
                .add_modifier(Modifier::BOLD),
            separator: Style::default()
                .fg(theme.gray.to_ratatui())
                .add_modifier(Modifier::DIM),
            dim: Style::default().fg(theme.gray.to_ratatui()),
            err: Style::default().fg(theme.red.to_ratatui()),
            action: theme.action(),
            added: Style::default().fg(theme.green.to_ratatui()),
            md: &md,
        };
        let prompt = self.icons.question_prompt;

        let mut rows: Vec<(RowSlot, Line<'static>)> = Vec::new();
        let mut turn_start_row: Vec<(u64, u16)> = Vec::new();
        for (i, turn) in self.thread.turns().iter().enumerate() {
            turn_start_row.push((turn.id, rows.len() as u16));
            render_turn(turn, rect.width, i == 0, prompt, &styles, &mut rows);
        }
        let total = rows.len() as u16;
        let height = rect.height;
        self.turns_height = height;

        // Auto-scroll (while following): bottom-follow pins the selected turn's
        // end to view (new content just landed); otherwise keep its start in
        // view. A manual scroll clears `follow_selection`, leaving the offset
        // alone but for the clamp below.
        if let Some(sel) = self.thread.selected()
            && let Some(&(_, start)) = turn_start_row.iter().find(|(id, _)| *id == sel.id)
        {
            // End row of the selected turn: one before the next turn's start,
            // or the last row for the final turn.
            let end = turn_start_row
                .iter()
                .map(|(_, s)| *s)
                .filter(|s| *s > start)
                .min()
                .unwrap_or(total)
                .saturating_sub(1);
            if self.bottom_follow_pending {
                if height > 0 {
                    self.scroll = end.saturating_sub(height - 1);
                }
            } else if self.follow_selection {
                if start < self.scroll {
                    self.scroll = start;
                } else if height > 0 && start >= self.scroll + height {
                    self.scroll = start.saturating_sub(height - 1);
                }
            }
        }
        self.bottom_follow_pending = false;
        self.scroll = self.scroll.min(total.saturating_sub(height));

        let selected_id = self.thread.selected().map(|t| t.id);
        self.row_map.clear();
        let mut lines: Vec<Line<'static>> = Vec::new();
        for (slot, line) in rows
            .into_iter()
            .skip(self.scroll as usize)
            .take(height as usize)
        {
            let row_turn_id = slot.turn_id();
            // Hover: the clickable chips and item lines register their rects.
            let row_rect = Rect::new(rect.x, rect.y + lines.len() as u16, rect.width, 1);
            match &slot {
                RowSlot::CardItem { .. } => crate::components::clickable::register(row_rect),
                RowSlot::CardUndo { .. } => crate::components::clickable::register(Rect::new(
                    rect.x + UNDO_COLS.start,
                    row_rect.y,
                    UNDO_COLS.end - UNDO_COLS.start,
                    1,
                )),
                RowSlot::CardSwitch { cols, .. } | RowSlot::CardAppend { cols, .. } => {
                    crate::components::clickable::register(Rect::new(
                        rect.x + cols.start,
                        row_rect.y,
                        cols.end - cols.start,
                        1,
                    ))
                }
                RowSlot::TaskChips { .. } => {
                    for c in [APPROVE_COLS, CANCEL_COLS] {
                        crate::components::clickable::register(Rect::new(
                            rect.x + c.start,
                            row_rect.y,
                            c.end - c.start,
                            1,
                        ));
                    }
                }
                RowSlot::CardChips {
                    confirm, dismiss, ..
                } => {
                    for c in [confirm, dismiss].into_iter().filter(|c| !c.is_empty()) {
                        crate::components::clickable::register(Rect::new(
                            rect.x + c.start,
                            row_rect.y,
                            c.end - c.start,
                            1,
                        ));
                    }
                }
                _ => {}
            }
            let line = if focused && Some(row_turn_id) == selected_id {
                line.style(Style::default().bg(theme.selection_bg.to_ratatui()))
            } else {
                line
            };
            self.row_map.push(slot);
            lines.push(line);
        }
        f.render_widget(Paragraph::new(lines), rect);
    }

    fn render_composer(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, focused: bool) {
        self.composer_rect = rect;

        let enabled = self.engine.is_some();
        let block = panel_block(self.composer_title(), theme, focused);
        let inner = block.inner(rect);
        f.render_widget(block, rect);

        let style = if enabled {
            Style::default().fg(theme.fg.to_ratatui())
        } else {
            Style::default()
                .fg(theme.gray.to_ratatui())
                .add_modifier(Modifier::DIM)
        };
        let chip = Style::default().fg(theme.accent.to_ratatui());
        self.composer
            .render(f, inner, style, chip, focused && enabled);
    }
}

impl Default for ThreadPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl Component for ThreadPanel {
    fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, focused: bool) {
        // The composer grows with its text, up to `MAX_ROWS` lines.
        let composer_height = self
            .composer
            .rows(rect.width.saturating_sub(COMPOSER_BORDERS))
            + COMPOSER_BORDERS;
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(0),
                Constraint::Length(1),
                Constraint::Length(composer_height),
            ])
            .split(rect);
        self.render_turns(
            f,
            chunks[0],
            theme,
            focused && self.focus == ThreadFocus::Turns,
        );
        self.sync_actions();
        self.actions.render(
            f,
            chunks[1],
            Style::default().fg(theme.gray.to_ratatui()),
            theme,
        );
        self.render_composer(
            f,
            chunks[2],
            theme,
            focused && self.focus == ThreadFocus::Composer,
        );
    }

    fn hint_shortcuts(&self) -> Vec<(String, String)> {
        match self.focus {
            ThreadFocus::Composer => vec![
                ("Enter".into(), "Ask".into()),
                ("Shift/Alt+Enter".into(), "New line".into()),
                ("Esc".into(), "Turns".into()),
            ],
            ThreadFocus::Turns if self.thread.selected_pending_task().is_some() => vec![
                ("j/k".into(), "Select".into()),
                ("a".into(), task::APPROVE_LABEL.into()),
                ("x".into(), task::CANCEL_LABEL.into()),
                ("i//".into(), "Compose".into()),
            ],
            ThreadFocus::Turns
                if self.selected_group_open() && !self.selected_group_has_items() =>
            {
                vec![
                    ("j/k".into(), "Select".into()),
                    ("x".into(), "Dismiss".into()),
                    ("y".into(), "Copy".into()),
                ]
                .into_iter()
                .chain(self.save_hints())
                .chain([("r".into(), "Regenerate".into())])
                .collect()
            }
            ThreadFocus::Turns if self.selected_group_open() => {
                let mut hints = vec![
                    ("j/k".into(), "Select".into()),
                    ("1-9".into(), "Toggle".into()),
                    ("c".into(), "Confirm".into()),
                ];
                // `d` only does something when an item has a list or a diff.
                if self.selected_group_has_details() {
                    hints.push(("d".into(), "Details".into()));
                }
                // `w` only shows when a create or an append can switch.
                if let Some(hint) = self.selected_switch_hint() {
                    hints.push(("w".into(), hint.into()));
                }
                hints.extend([("x".into(), "Dismiss".into()), ("y".into(), "Copy".into())]);
                hints.extend(self.save_hints());
                hints.push(("r".into(), "Regenerate".into()));
                hints
            }
            ThreadFocus::Turns => {
                let mut hints = vec![
                    ("j/k".into(), "Select".into()),
                    ("PgUp/PgDn".into(), "Scroll".into()),
                    ("i//".into(), "Compose".into()),
                ];
                // A list stays on screen after a confirm.
                if self.selected_group_has_details() {
                    hints.push(("d".into(), "Details".into()));
                }
                if self.selected_group_can_undo() {
                    hints.push(("u".into(), "Undo".into()));
                }
                hints.push(("y".into(), "Copy".into()));
                hints.extend(self.save_hints());
                hints.push(("r".into(), "Regenerate".into()));
                hints
            }
        }
    }

    // `handle_input` keeps the `Component` default (no-op): the real input
    // path is the inherent `ThreadPanel::handle_input` above, which needs a
    // `engine` the trait signature has no room for. See the module doc.
}

/// The key and the label of the save control for `target`.
fn save_chip(target: SaveTarget) -> (&'static str, &'static str) {
    match target {
        SaveTarget::Note => ("e", "Save as note"),
        SaveTarget::WikiPage => ("E", "Save to the wiki"),
    }
}

/// The action chips between the turns and the composer: Send, Copy, a
/// save chip for each target ([`save::targets`]), Regenerate and New.
fn action_chips(wiki: bool) -> HintRow {
    let mut chips = vec![
        (KeyCode::Enter, "⏎", "Send"),
        (KeyCode::Char('y'), "y", "Copy"),
    ];
    for target in save::targets(wiki) {
        let (key, label) = save_chip(*target);
        let code = KeyCode::Char(key.chars().next().unwrap_or('e'));
        chips.push((code, key, label));
    }
    chips.extend([
        (KeyCode::Char('r'), "r", "Regenerate"),
        (KeyCode::Char('n'), "n", "New"),
    ]);
    HintRow::new(&chips).with_indent(1)
}

/// The styles one turn's rows are drawn with.
#[derive(Clone, Copy)]
struct TurnStyles<'a> {
    question: Style,
    separator: Style,
    dim: Style,
    err: Style,
    action: Style,
    added: Style,
    md: &'a crate::components::markdown_lines::MdStyles,
}

/// Render one turn's rows (question + status/body), appending to `out`.
/// Free function (no `&self` needed) — the "one method per concern" split
/// `render_turns` delegates to.
fn render_turn(
    turn: &Turn,
    width: u16,
    is_first: bool,
    prompt: &str,
    styles: &TurnStyles,
    out: &mut Vec<(RowSlot, Line<'static>)>,
) {
    let TurnStyles {
        question: question_style,
        separator: sep_style,
        dim,
        err,
        action,
        added,
        md,
    } = *styles;
    // A theme-dimmed rule parts each turn from the one above (never before the
    // first turn). It belongs to this turn — clicking it selects the turn.
    if !is_first {
        out.push((RowSlot::Turn(turn.id), separator_line(width, sep_style)));
    }
    let question = format!("{prompt} {}", turn.title());
    for qline in wrap_text(&question, width) {
        out.push((
            RowSlot::Turn(turn.id),
            Line::from(Span::styled(question[qline].to_string(), question_style)),
        ));
    }
    match &turn.status {
        TurnStatus::Thinking => {
            out.push((
                RowSlot::Turn(turn.id),
                Line::from(Span::styled("… thinking", dim)),
            ));
        }
        TurnStatus::Error(msg) => {
            let text = format!("✗ {msg}");
            for eline in wrap_text(&text, width) {
                out.push((
                    RowSlot::Turn(turn.id),
                    Line::from(Span::styled(text[eline].to_string(), err)),
                ));
            }
            out.push((
                RowSlot::Turn(turn.id),
                Line::from(Span::styled("  [r] retry", dim)),
            ));
        }
        TurnStatus::AwaitingApproval => {
            render_estimate(turn.id, &turn.mode.limits(), width, [dim, action], out);
        }
        TurnStatus::Done => {
            render_answer(turn, width, md, out);
            if let Some(line) = turn.usage_line() {
                out.push((RowSlot::Turn(turn.id), Line::from(Span::styled(line, dim))));
            }
            if let Some(line) = &turn.coverage {
                out.push((
                    RowSlot::Turn(turn.id),
                    Line::from(Span::styled(line.clone(), dim)),
                ));
            }
            if let Some(group) = &turn.actions {
                render_card(turn.id, group, width, [dim, err, action, added], out);
            }
        }
    }
    out.push((RowSlot::Turn(turn.id), Line::default()));
}

/// Columns of the two chips on a task estimate's last line:
/// `  Approve  Cancel`.
const APPROVE_COLS: Range<u16> = 2..9;
const CANCEL_COLS: Range<u16> = 11..17;

/// Render the estimate of a task that waits for the user: a heading, the
/// estimate lines ([`task::estimate_lines`]) and the `Approve` and `Cancel`
/// chips, drawn like the chips of an action card.
fn render_estimate(
    turn_id: u64,
    limits: &Limits,
    width: u16,
    [dim, action]: [Style; 2],
    out: &mut Vec<(RowSlot, Line<'static>)>,
) {
    out.push((RowSlot::Turn(turn_id), Line::default()));
    out.push((
        RowSlot::Turn(turn_id),
        Line::from(Span::styled(
            task::ESTIMATE_TITLE,
            dim.add_modifier(Modifier::BOLD),
        )),
    ));
    for line in task::estimate_lines(limits) {
        for r in wrap_text(&line, width) {
            out.push((
                RowSlot::Turn(turn_id),
                Line::from(Span::styled(line[r].to_string(), dim)),
            ));
        }
    }
    out.push((
        RowSlot::TaskChips { turn_id },
        Line::from(vec![
            Span::raw("  "),
            Span::styled(task::APPROVE_LABEL, action),
            Span::raw("  "),
            Span::styled(task::CANCEL_LABEL, action),
        ]),
    ));
}

/// Columns of the two chips on the card's last line: `  Confirm  Dismiss`.
const CONFIRM_COLS: Range<u16> = 2..9;
const DISMISS_COLS: Range<u16> = 11..18;
/// Columns of the `Undo` chip on a finished card's last line: `  Undo`.
const UNDO_COLS: Range<u16> = 2..6;

/// Render the action group card under a turn's answer: a heading, one line per
/// item, a note for hidden proposals, and the chips (or `Running`). A
/// dismissed group draws nothing.
fn render_card(
    turn_id: u64,
    group: &ActionGroup,
    width: u16,
    [dim, err, action, added]: [Style; 4],
    out: &mut Vec<(RowSlot, Line<'static>)>,
) {
    if group.state == GroupState::Dismissed {
        return;
    }
    let open = group.is_open();
    out.push((RowSlot::Turn(turn_id), Line::default()));
    out.push((
        RowSlot::Turn(turn_id),
        Line::from(Span::styled(
            "Proposed changes",
            dim.add_modifier(Modifier::BOLD),
        )),
    ));
    for (index, item) in group.items.iter().enumerate() {
        let key = match group.key_hint(index) {
            Some(n) => format!("{n} "),
            None => "  ".to_string(),
        };
        let mark = if item.ticked { "[x]" } else { "[ ]" };
        let style = if item.is_failed() { err } else { dim };
        // An item with a list shows `▸` (closed) or `▾` (open) before its box.
        let fold = match (item.has_fold(), item.expanded) {
            (false, _) => "",
            (true, false) => "▸ ",
            (true, true) => "▾ ",
        };
        let text = format!("{key}{fold}{mark} {}", item.row_text());
        let slot = |_: &()| {
            if open {
                RowSlot::CardItem { turn_id, index }
            } else {
                RowSlot::Turn(turn_id)
            }
        };
        for r in wrap_text(&text, width) {
            let style = if open { Style::default() } else { style };
            out.push((
                slot(&()),
                Line::from(Span::styled(text[r].to_string(), style)),
            ));
        }
        // An open create or append in a wiki vault can move between the
        // wiki and the user's notes: the control sits under the row text.
        if open
            && !item.is_failed()
            && let Some(words) = item.switch_text()
        {
            let indent = key.chars().count() + fold.chars().count() + "[x] ".len();
            let start = indent as u16;
            let end = start + words.chars().count() as u16;
            out.push((
                RowSlot::CardSwitch {
                    turn_id,
                    index,
                    cols: start..end,
                },
                Line::from(vec![
                    Span::raw(" ".repeat(indent)),
                    Span::styled(words, action),
                ]),
            ));
        }
        // An open create with a note from the same source names that note
        // and offers to append to it; left alone, the create runs.
        if open
            && let (Some(line), Some(words)) = (item.duplicate_text(), item.append_instead_text())
        {
            let indent = key.chars().count() + fold.chars().count() + "[x] ".len();
            let room = width.saturating_sub(indent as u16);
            for r in wrap_text(&line, room) {
                out.push((
                    RowSlot::Turn(turn_id),
                    Line::from(Span::styled(
                        format!("{}{}", " ".repeat(indent), &line[r]),
                        dim,
                    )),
                ));
            }
            let start = indent as u16;
            let end = start + words.chars().count() as u16;
            out.push((
                RowSlot::CardAppend {
                    turn_id,
                    index,
                    cols: start..end,
                },
                Line::from(vec![
                    Span::raw(" ".repeat(indent)),
                    Span::styled(words, action),
                ]),
            ));
        }
        if item.expanded {
            // Two cells deeper than the row text, which starts after the box.
            let pad = " ".repeat(key.chars().count() + fold.chars().count() + "[x] ".len() + 2);
            for detail in &item.details {
                let room = width.saturating_sub(pad.len() as u16);
                for r in wrap_text(detail, room) {
                    // A list line is not a toggle: a click on it only selects the turn.
                    out.push((
                        RowSlot::Turn(turn_id),
                        Line::from(Span::styled(format!("{pad}{}", &detail[r]), dim)),
                    ));
                }
            }
            if let Some(diff) = &item.diff {
                let (shown, more) = crate::ask::diff::card_lines(diff);
                let room = width.saturating_sub(pad.len() as u16);
                for line in shown {
                    let style = match line {
                        DiffLine::Added(_) => added,
                        DiffLine::Removed(_) => err,
                        DiffLine::Same(_) => dim,
                    };
                    let text = line.marked();
                    for r in wrap_text(&text, room) {
                        out.push((
                            RowSlot::Turn(turn_id),
                            Line::from(Span::styled(format!("{pad}{}", &text[r]), style)),
                        ));
                    }
                }
                if let Some(note) = more {
                    out.push((
                        RowSlot::Turn(turn_id),
                        Line::from(Span::styled(format!("{pad}{note}"), dim)),
                    ));
                }
            }
        }
    }
    if group.dropped > 0 {
        let note = crate::ask::actions::hidden_note(group.dropped);
        for r in wrap_text(&note, width) {
            out.push((
                RowSlot::Turn(turn_id),
                Line::from(Span::styled(note[r].to_string(), dim)),
            ));
        }
    }
    // A delete starts unticked: say why its row will not run.
    if let Some(hint) = group.delete_hint() {
        for r in wrap_text(hint, width) {
            out.push((
                RowSlot::Turn(turn_id),
                Line::from(Span::styled(hint[r].to_string(), dim)),
            ));
        }
    }
    match group.state {
        // With no item (all were hidden) there is nothing to confirm: only
        // `Dismiss`, in the place of `Confirm`.
        GroupState::Open if group.only_dismiss() => out.push((
            RowSlot::CardChips {
                turn_id,
                confirm: 0..0,
                dismiss: CONFIRM_COLS,
            },
            Line::from(vec![Span::raw("  "), Span::styled("Dismiss", action)]),
        )),
        GroupState::Open => out.push((
            RowSlot::CardChips {
                turn_id,
                confirm: CONFIRM_COLS,
                dismiss: DISMISS_COLS,
            },
            Line::from(vec![
                Span::raw("  "),
                Span::styled("Confirm", action),
                Span::raw("  "),
                Span::styled("Dismiss", action),
            ]),
        )),
        GroupState::Running => out.push((
            RowSlot::Turn(turn_id),
            Line::from(Span::styled("  Running", dim)),
        )),
        GroupState::Undoing => out.push((
            RowSlot::Turn(turn_id),
            Line::from(Span::styled("  Undoing", dim)),
        )),
        GroupState::Finished | GroupState::Undone | GroupState::Dismissed => {}
    }
    for note in &group.undo_note {
        for r in wrap_text(note, width) {
            out.push((
                RowSlot::Turn(turn_id),
                Line::from(Span::styled(note[r].to_string(), dim)),
            ));
        }
    }
    if group.can_undo {
        out.push((
            RowSlot::CardUndo { turn_id },
            Line::from(vec![Span::raw("  "), Span::styled("Undo", action)]),
        ));
    }
}

/// A full-width theme-dimmed horizontal rule (`─`) parting two turns.
fn separator_line(width: u16, style: Style) -> Line<'static> {
    Line::from(Span::styled("─".repeat(width as usize), style))
}

/// Render a `Done` turn's answer as styled markdown rows. The whole answer is
/// parsed once by the shared answer rules (`ask::markdown::parse_answer`:
/// the editor's buffer-aware model for block kinds, its inline emphasis,
/// citations), then each logical line is word-wrapped and each wrapped slice
/// keeps its byte range into `turn.answer` (so `RowSlot::Answer` hit-testing
/// stays aligned) and is styled by `markdown_lines::style_slice_mapped`. That
/// styler hides balanced emphasis sigils, so the rendered columns no longer map
/// 1:1 to the source — the slice's `col_map` (stored on the `RowSlot`) carries
/// `rendered col → source byte` for the citation hit-test to walk.
fn render_answer(
    turn: &Turn,
    width: u16,
    md: &crate::components::markdown_lines::MdStyles,
    out: &mut Vec<(RowSlot, Line<'static>)>,
) {
    use crate::components::markdown_lines;
    // The parser splits on every `\n` (a final newline ends in one more,
    // empty line); the `split_inclusive` walk visits the same lines in the
    // same order and has no such tail, so the zip drops it.
    let parsed = crate::ask::markdown::parse_answer(&turn.answer);
    for (logical, line) in turn.answer.split_inclusive('\n').zip(parsed.iter()) {
        let stripped = logical.strip_suffix('\n').unwrap_or(logical);
        let line_start = line.range.start;
        for rel in wrap_text(stripped, width) {
            let abs = (line_start + rel.start)..(line_start + rel.end);
            let (styled, col_map) = markdown_lines::style_slice_mapped(stripped, line, rel, md);
            out.push((
                RowSlot::Answer {
                    turn_id: turn.id,
                    range: abs,
                    col_map,
                },
                styled,
            ));
        }
    }
}

/// Map a mouse click's column (relative to the wrapped line's own left edge) to
/// the citation it landed on, if any. `slice` is the wrapped line's source
/// text and `map` its `rendered char index → byte offset in slice` column map
/// (from `style_slice_mapped`): walking `map` by rendered display width steps
/// past any hidden emphasis sigils, so a click on or after them still resolves
/// to the right source byte — and thence the right `[n]`.
fn citation_at_column(slice: &str, map: &[usize], col: u16) -> Option<usize> {
    let mut w: u16 = 0;
    for &raw in map {
        let ch = slice[raw..].chars().next()?;
        let cw = (ch.width().unwrap_or(0) as u16).max(1);
        if col < w + cw {
            return citations::scan(slice)
                .into_iter()
                .find(|c| c.range.contains(&raw))
                .map(|c| c.index);
        }
        w += cw;
    }
    None
}

/// Greedy word-wrap: break `text` into lines no wider than `width` display
/// columns, wrapping at spaces (a single word wider than `width` overflows
/// its own line rather than being split). Existing newlines force a break.
/// Returns byte ranges into `text`, trimmed of the separating whitespace, so
/// both rendering (`render_turn`) and mouse hit-testing
/// (`citation_at_column`) stay in lock-step by construction — there's no
/// second wrapping pass (e.g. `Paragraph::wrap`) to disagree with this one.
fn wrap_text(text: &str, width: u16) -> Vec<Range<usize>> {
    let width = width.max(1) as usize;
    let mut lines = Vec::new();
    let mut para_start = 0;
    for (i, ch) in text.char_indices() {
        if ch == '\n' {
            wrap_paragraph(text, para_start..i, width, &mut lines);
            para_start = i + 1;
        }
    }
    wrap_paragraph(text, para_start..text.len(), width, &mut lines);
    lines
}

/// Word-wrap a single (newline-free) paragraph range, appending to `out`.
fn wrap_paragraph(text: &str, para: Range<usize>, width: usize, out: &mut Vec<Range<usize>>) {
    let words = word_ranges(text, para.clone());
    let Some(first) = words.first() else {
        out.push(para.start..para.start);
        return;
    };
    let mut line_start = first.start;
    let mut line_end = first.end;
    let mut line_w = text[first.clone()].width();
    for w in &words[1..] {
        let word_w = text[w.clone()].width();
        if line_w + 1 + word_w > width {
            out.push(line_start..line_end);
            line_start = w.start;
            line_end = w.end;
            line_w = word_w;
        } else {
            line_end = w.end;
            line_w += 1 + word_w;
        }
    }
    out.push(line_start..line_end);
}

/// Byte ranges of each space-separated word within `range`. Splits on ASCII
/// space only (`b' '` never appears as a UTF-8 continuation byte, so this is
/// always a safe char-boundary split).
fn word_ranges(text: &str, range: Range<usize>) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut words = Vec::new();
    let mut i = range.start;
    while i < range.end {
        while i < range.end && bytes[i] == b' ' {
            i += 1;
        }
        if i >= range.end {
            break;
        }
        let start = i;
        while i < range.end && bytes[i] != b' ' {
            i += 1;
        }
        words.push(start..i);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;

    /// A throwaway Ask engine, just present so the composer is enabled.
    fn test_engine() -> AskEngine {
        crate::test_support::placeholder_ask_engine()
    }

    /// An offline panel (no Ask engine) with pending composer text.
    fn test_panel() -> ThreadPanel {
        let mut p = ThreadPanel::new();
        p.composer.set_value("q");
        p
    }

    fn test_panel_online() -> ThreadPanel {
        let mut p = ThreadPanel::new();
        p.set_engine(Some(test_engine()));
        p
    }

    fn p_handle_enter(p: &mut ThreadPanel) -> EventState {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        p.handle_input(&InputEvent::Key(key), &tx)
    }

    #[test]
    fn new_thread_panel_starts_empty_without_engine_and_composer_focus() {
        let panel = ThreadPanel::new();
        assert!(panel.thread().is_empty());
        assert!(!panel.has_engine());
        assert_eq!(panel.focus, ThreadFocus::Composer);
    }

    #[test]
    fn set_engine_toggles_the_composer_enable_signal() {
        let mut panel = ThreadPanel::new();
        assert!(!panel.has_engine());
        panel.set_engine(Some(test_engine()));
        assert!(panel.has_engine());
        panel.set_engine(None);
        assert!(!panel.has_engine());
    }

    #[test]
    fn the_composer_title_says_why_ask_is_unavailable() {
        use crate::ask::availability::ASK_NEEDS_PROVIDER;
        let mut panel = ThreadPanel::new();
        assert_eq!(panel.composer_title(), ASK_NEEDS_PROVIDER);
        assert!(!panel.composer_title().contains("server"));
        panel.set_unavailable(Some("invalid llm.toml: no API key"));
        assert_eq!(panel.composer_title(), "invalid llm.toml: no API key");
        panel.set_engine(Some(test_engine()));
        assert_eq!(panel.composer_title(), "Ask a question");
    }

    #[test]
    fn thread_mut_allows_mutating_the_conversation() {
        let mut panel = ThreadPanel::new();
        panel.thread_mut().ask("q?".to_string());
        assert_eq!(panel.thread().turns().len(), 1);
    }

    #[tokio::test]
    async fn enter_submits_only_with_an_engine() {
        let mut p = test_panel(); // "q" pending, no Ask engine
        let _ = p_handle_enter(&mut p);
        assert!(p.thread().is_empty(), "no engine → no turn");

        // An Ask engine enables submission; the composer text (untouched by the
        // clientless attempt) now pushes a Thinking turn. The spawned job runs
        // in the background — we only assert the synchronous half here.
        p.set_engine(Some(test_engine()));
        let _ = p_handle_enter(&mut p);
        assert_eq!(p.thread().turns().len(), 1);
        assert!(matches!(
            p.thread().selected().unwrap().status,
            TurnStatus::Thinking
        ));
    }

    fn panel_with_running_group() -> (ThreadPanel, u64) {
        let mut p = test_panel_online();
        let id = p.thread_mut().ask("q".into());
        let mut group = crate::ask::actions::ActionGroup::from_proposals(
            vec![crate::agent::proposal::Proposal::CreateNote {
                path: "idea".into(),
                text: "t".into(),
                zone: None,
                source: None,
                checked_for_duplicates: false,
            }],
            0,
        )
        .unwrap();
        group.begin();
        p.handle_data(AskData::AnswerReady {
            turn_id: id,
            result: Ok(("a".into(), vec![])),
            actions: Some(group),
            review: Vec::new(),
            usage: None,
            coverage: None,
        });
        (p, id)
    }

    #[test]
    fn actions_done_updates_the_group_on_the_right_turn() {
        use crate::ask::actions::{GroupState, ItemState};
        let (mut p, id) = panel_with_running_group();
        p.thread_mut()
            .finish_actions(id, vec![(0, Ok(crate::ask::actions::ItemDone::default()))]);
        let group = p.thread().turns()[0].actions.as_ref().unwrap();
        assert_eq!(group.state, GroupState::Finished);
        assert_eq!(group.items[0].state, ItemState::Done);
    }

    #[test]
    fn actions_done_for_a_removed_turn_is_ignored() {
        use crate::ask::actions::GroupState;
        let (mut p, id) = panel_with_running_group();
        p.thread_mut().finish_actions(
            id + 100,
            vec![(0, Ok(crate::ask::actions::ItemDone::default()))],
        );
        let group = p.thread().turns()[0].actions.as_ref().unwrap();
        assert_eq!(group.state, GroupState::Running);
    }

    #[test]
    fn answer_ready_completes_matching_turn_only() {
        let mut p = test_panel_online();
        let id = p.thread_mut().ask("q".into());
        p.handle_data(AskData::AnswerReady {
            turn_id: 999,
            result: Ok(("x".into(), vec![])),
            actions: None,
            review: Vec::new(),
            usage: None,
            coverage: None,
        });
        assert!(matches!(
            p.thread().selected().unwrap().status,
            TurnStatus::Thinking
        ));
        p.handle_data(AskData::AnswerReady {
            turn_id: id,
            result: Ok(("a".into(), vec![])),
            actions: None,
            review: Vec::new(),
            usage: None,
            coverage: None,
        });
        assert!(matches!(
            p.thread().selected().unwrap().status,
            TurnStatus::Done
        ));
    }

    #[test]
    fn begin_turn_is_none_without_an_engine() {
        let mut p = ThreadPanel::new(); // no Ask engine
        p.composer.set_value("hello");
        assert!(p.begin_turn().is_none());
        assert!(
            p.thread().is_empty(),
            "no engine → no orphaned Thinking turn"
        );
    }

    #[test]
    fn begin_turn_is_none_when_composer_empty() {
        let mut p = ThreadPanel::new();
        p.set_engine(Some(test_engine()));
        p.composer.set_value("   ");
        assert!(p.begin_turn().is_none());
        assert!(p.thread().is_empty());
    }

    #[test]
    fn begin_turn_pushes_a_thinking_turn_and_selects_it() {
        let mut p = ThreadPanel::new();
        p.set_engine(Some(test_engine()));
        p.composer.set_value("hello");
        let (question, pasted, history, turn_id) = p.begin_turn().expect("engine + non-empty");
        assert!(pasted.is_empty());
        assert_eq!(question, "hello");
        assert!(history.is_empty());
        assert_eq!(p.thread().turns().len(), 1);
        assert_eq!(p.thread().selected().unwrap().id, turn_id);
    }

    #[tokio::test]
    async fn typing_the_word_lint_starts_a_typed_lint_turn() {
        let mut p = ThreadPanel::new();
        p.set_engine(Some(test_engine()));
        p.composer.set_value(" Lint ");
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        p.submit(&tx);
        let turn = p.thread().selected().unwrap();
        assert_eq!(turn.question, "Lint");
        assert_eq!(turn.lint, LintMode::Typed);
    }

    #[tokio::test]
    async fn a_typed_run_while_busy_flashes_and_keeps_the_text() {
        let mut p = ThreadPanel::new();
        p.set_engine(Some(test_engine()));
        p.thread_mut().ask("pending".into());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        for text in ["lint", "ingest https://a.example/x"] {
            p.composer.set_value(text);
            p.submit(&tx);
            assert!(matches!(
                rx.try_recv(),
                Ok(AppMessage::FlashMessage(m)) if m == session::BUSY
            ));
            assert_eq!(p.composer.value(), text, "the typed text stays");
            assert_eq!(p.thread().turns().len(), 1);
        }
    }

    #[tokio::test]
    async fn typing_a_longer_sentence_with_lint_is_a_normal_question() {
        let mut p = ThreadPanel::new();
        p.set_engine(Some(test_engine()));
        p.composer.set_value("lint the wiki");
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        p.submit(&tx);
        assert_eq!(p.thread().selected().unwrap().lint, LintMode::Off);
    }

    #[tokio::test]
    async fn submit_lint_starts_a_command_turn_and_does_nothing_without_an_engine() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut p = ThreadPanel::new();
        p.submit_lint(&tx);
        assert!(p.thread().is_empty());
        p.set_engine(Some(test_engine()));
        p.submit_lint(&tx);
        let turn = p.thread().selected().unwrap();
        assert_eq!(turn.question, "Lint wiki");
        assert_eq!(turn.lint, LintMode::Command);
    }

    #[tokio::test]
    async fn the_lint_chord_while_busy_flashes_and_starts_nothing() {
        let mut p = ThreadPanel::new();
        p.set_engine(Some(test_engine()));
        p.thread_mut().ask("pending".into());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        p.submit_lint(&tx);
        assert!(matches!(
            rx.try_recv(),
            Ok(AppMessage::FlashMessage(m)) if m == session::BUSY
        ));
        assert_eq!(p.thread().turns().len(), 1);
    }

    #[test]
    fn esc_in_composer_moves_focus_to_turns() {
        let mut p = ThreadPanel::new();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let key = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        let state = p.handle_input(&InputEvent::Key(key), &tx);
        assert_eq!(state, EventState::Consumed);
        assert_eq!(p.focus, ThreadFocus::Turns);
    }

    #[test]
    fn jk_in_turns_moves_selection() {
        let mut p = ThreadPanel::new();
        let first = p.thread_mut().ask("a".into());
        p.thread_mut().complete(first, "a!".into(), vec![], None);
        let second = p.thread_mut().ask("b".into());
        p.thread_mut().complete(second, "b!".into(), vec![], None);
        p.focus = ThreadFocus::Turns;

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let key = KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE);
        p.handle_input(&InputEvent::Key(key), &tx);
        assert_eq!(p.thread().selected().unwrap().id, first);
    }

    #[test]
    fn regenerate_without_an_engine_does_nothing() {
        // Without an Ask engine, regenerate must not even rewind the turn — the
        // Ask engine check comes before the rewind, so no orphaned Thinking turn.
        let mut p = ThreadPanel::new();
        let id = p.thread_mut().ask("q".into());
        p.thread_mut().complete(id, "a".into(), vec![], None);
        p.focus = ThreadFocus::Turns;

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let key = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE);
        p.handle_input(&InputEvent::Key(key), &tx);
        assert!(
            matches!(p.thread().selected().unwrap().status, TurnStatus::Done),
            "no engine → the completed turn stays Done"
        );
        assert_eq!(p.thread().selected().unwrap().id, id);
    }

    fn paste(p: &mut ThreadPanel, text: &str) -> EventState {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        p.handle_input(&InputEvent::Paste(text.into()), &tx)
    }

    #[test]
    fn a_paste_into_the_focused_composer_inserts_the_text() {
        let mut p = ThreadPanel::new();
        p.composer.set_value("ingest ");
        let state = paste(&mut p, "https://example.com/page");
        assert_eq!(state, EventState::Consumed);
        assert_eq!(p.composer_value(), "ingest https://example.com/page");
    }

    #[test]
    fn a_paste_with_the_turns_focused_inserts_nothing() {
        let mut p = ThreadPanel::new();
        p.focus = ThreadFocus::Turns;
        let state = paste(&mut p, "https://example.com/page");
        assert_eq!(state, EventState::NotConsumed);
        assert_eq!(p.composer_value(), "");
    }

    #[test]
    fn i_and_slash_move_focus_to_composer() {
        for ch in ['i', '/'] {
            let mut p = ThreadPanel::new();
            p.focus = ThreadFocus::Turns;
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let key = KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE);
            p.handle_input(&InputEvent::Key(key), &tx);
            assert_eq!(p.focus, ThreadFocus::Composer);
        }
    }

    #[test]
    fn wrap_text_breaks_on_spaces_within_width() {
        let lines = wrap_text("one two three", 7);
        let text = "one two three";
        let rendered: Vec<&str> = lines.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(rendered, vec!["one two", "three"]);
    }

    #[test]
    fn wrap_text_keeps_an_overlong_word_on_its_own_line() {
        let lines = wrap_text("a superlongword b", 5);
        let text = "a superlongword b";
        let rendered: Vec<&str> = lines.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(rendered, vec!["a", "superlongword", "b"]);
    }

    #[test]
    fn wrap_text_forces_a_break_on_newline() {
        let lines = wrap_text("a\nb", 10);
        let text = "a\nb";
        let rendered: Vec<&str> = lines.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(rendered, vec!["a", "b"]);
    }

    /// Identity column map (rendered col == byte offset) for a slice with no
    /// hidden sigils — the common test fixture.
    fn identity_map(slice: &str) -> Vec<usize> {
        slice.char_indices().map(|(i, _)| i).collect()
    }

    #[test]
    fn citation_at_column_finds_the_marker_under_the_click() {
        let text = "Fact [1] more";
        let map = identity_map(text);
        let idx = citation_at_column(text, &map, 5);
        assert_eq!(idx, Some(1));
        let idx = citation_at_column(text, &map, 0);
        assert_eq!(idx, None);
    }

    /// With emphasis sigils hidden, a click on `[1]`'s *rendered* column must
    /// still resolve to citation 1 — the col_map steps past the dropped `**`.
    /// Exercises a line with an emphasis run before the citation.
    #[test]
    fn citation_hit_test_resolves_through_hidden_emphasis() {
        use crate::components::markdown_lines::{self, MdStyles};
        let md = MdStyles::from_theme(&Theme::default());
        let raw = "**bold** then [1] tail";
        let parsed = crate::ask::markdown::parse_answer(raw);
        let (line, col_map) =
            markdown_lines::style_slice_mapped(raw, &parsed[0], 0..raw.len(), &md);
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "bold then [1] tail");
        // The rendered `[1]` starts at column 10 ("bold then " = 10 cols).
        let col = text.find("[1]").unwrap() as u16 + 1; // inside the marker
        assert_eq!(citation_at_column(raw, &col_map, col), Some(1));
    }

    #[test]
    fn click_turns_selects_turn_and_resolves_citation_target() {
        let mut p = ThreadPanel::new();
        let first = p.thread_mut().ask("a".into());
        p.thread_mut().complete(
            first,
            "See [1] for it".into(),
            vec![AskSource {
                path: kimun_core::nfs::VaultPath::new("a.md"),
                heading: "h".into(),
                text: String::new(),
                ordinal: 1,
                role: None,
                review: false,
            }],
            None,
        );
        let second = p.thread_mut().ask("b".into());
        p.thread_mut().complete(second, "b!".into(), vec![], None);
        // Currently selected: `second`. Simulate a render so row_map/turns_rect exist.
        p.turns_rect = Rect::new(0, 0, 40, 20);
        let answer_slice = "See [1] for it";
        p.row_map = vec![
            RowSlot::Turn(first),
            RowSlot::Answer {
                turn_id: first,
                range: 0..answer_slice.len(),
                col_map: identity_map(answer_slice),
            },
            RowSlot::Turn(first),
            RowSlot::Turn(second),
        ];
        let mouse = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 4, // inside "[1]"
            row: 1,
            modifiers: ratatui::crossterm::event::KeyModifiers::NONE,
        };
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        p.click_turns(&mouse, &tx);
        assert_eq!(p.thread().selected().unwrap().id, first);
        // Stores the citation ordinal (`[1]`), resolved through the pairing seam.
        assert_eq!(p.take_citation_target(), Some(1));
    }

    #[test]
    fn clicking_a_review_number_focuses_its_source_row() {
        let mut p = ThreadPanel::new();
        let id = p.thread_mut().ask_lint();
        p.handle_data(AskData::AnswerReady {
            turn_id: id,
            result: Ok(("Stale.".into(), vec![])),
            actions: None,
            review: vec![kimun_core::nfs::VaultPath::new("/wiki/a.md")],
            usage: None,
            coverage: None,
        });
        let turn = p.thread().selected().unwrap();
        let answer = turn.answer.clone();
        assert_eq!(answer, "Stale.\n\nPages to review: /wiki/a.md [1]");
        assert_eq!(turn.sources.len(), 1);
        // The marker is a real citation: scan finds it and it resolves.
        let spans = crate::ask::citations::scan(&answer);
        assert_eq!(spans.len(), 1);
        assert_eq!(
            turn.source_for_citation(spans[0].index).unwrap().path,
            kimun_core::nfs::VaultPath::new("/wiki/a.md")
        );
        let line_start = answer.rfind("Pages").unwrap();
        let slice = &answer[line_start..];
        let map = identity_map(slice);
        let col = slice.find("[1]").unwrap() as u16 + 1;
        assert_eq!(citation_at_column(slice, &map, col), Some(1));
    }

    /// A theme-dimmed rule parts turns (never before the first, never trailing
    /// the last), and the question line stands out — accent+bold with the
    /// prompt glyph.
    #[test]
    fn separators_part_turns_and_question_line_stands_out() {
        use crate::components::markdown_lines::MdStyles;
        let theme = Theme::default();
        let md = MdStyles::from_theme(&theme);
        let styles = TurnStyles {
            question: Style::default()
                .fg(theme.accent.to_ratatui())
                .add_modifier(Modifier::BOLD),
            separator: Style::default()
                .fg(theme.gray.to_ratatui())
                .add_modifier(Modifier::DIM),
            dim: Style::default(),
            err: Style::default(),
            action: Style::default(),
            added: Style::default(),
            md: &md,
        };

        let mut thread = Thread::default();
        let a = thread.ask("first".into());
        thread.complete(a, "ans a".into(), vec![], None);
        let b = thread.ask("second".into());
        thread.complete(b, "ans b".into(), vec![], None);

        let mut rows: Vec<(RowSlot, Line<'static>)> = Vec::new();
        for (i, turn) in thread.turns().iter().enumerate() {
            render_turn(turn, 40, i == 0, ">", &styles, &mut rows);
        }

        let is_sep = |l: &Line<'static>| l.spans.iter().any(|s| s.content.contains('─'));
        // Two turns → exactly one divider, opening the second turn, never last.
        assert_eq!(rows.iter().filter(|(_, l)| is_sep(l)).count(), 1);
        assert!(!is_sep(&rows[0].1), "no rule before the first turn");
        let sep_idx = rows.iter().position(|(_, l)| is_sep(l)).unwrap();
        assert!(matches!(rows[sep_idx].0, RowSlot::Turn(id) if id == b));
        assert_ne!(sep_idx, rows.len() - 1, "no rule after the last turn");

        // The question row: prompt glyph + accent-bold styling.
        let (_, qline) = rows
            .iter()
            .find(|(_, l)| l.spans.iter().any(|s| s.content.contains("first")))
            .unwrap();
        assert!(
            qline.spans[0].content.starts_with('>'),
            "carries the prompt"
        );
        assert_eq!(qline.spans[0].style, styles.question, "accent + bold");
    }

    mod rendering {
        use super::*;
        use crate::settings::themes::Theme;
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        fn draw(p: &mut ThreadPanel, theme: &Theme, width: u16, height: u16, focused: bool) {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|f| {
                    let area = f.area();
                    p.render(f, area, theme, focused);
                })
                .unwrap();
        }

        fn draw_buffer(p: &mut ThreadPanel, theme: &Theme) -> ratatui::buffer::Buffer {
            let mut terminal = Terminal::new(TestBackend::new(60, 12)).unwrap();
            terminal
                .draw(|f| {
                    let area = f.area();
                    p.render(f, area, theme, false);
                })
                .unwrap();
            terminal.backend().buffer().clone()
        }

        /// An answer with usage shows one muted usage line under it; an
        /// answer with no usage shows none.
        #[test]
        fn an_answer_shows_its_usage_line_and_one_without_usage_none() {
            let theme = Theme::default();
            let mut p = ThreadPanel::new();
            let id = p.thread_mut().ask("why?".into());
            p.handle_data(AskData::AnswerReady {
                turn_id: id,
                result: Ok(("Because.".into(), vec![])),
                actions: None,
                review: Vec::new(),
                usage: Some(crate::agent::llm::Usage {
                    input: 1000,
                    cached_input: 200,
                    output: 50,
                }),
                coverage: None,
            });
            let buf = draw_buffer(&mut p, &theme);
            let (ax, ay) = crate::test_support::find_text(&buf, "Because.").expect("the answer");
            let (x, y) =
                crate::test_support::find_text(&buf, "1200 in · 50 out tokens").expect("usage");
            assert_eq!((x, y), (ax, ay + 1), "right under the answer");
            assert_eq!(buf[(x, y)].fg, theme.gray.to_ratatui(), "muted");

            let mut p = ThreadPanel::new();
            let id = p.thread_mut().ask("why?".into());
            p.handle_data(AskData::AnswerReady {
                turn_id: id,
                result: Ok(("Because.".into(), vec![])),
                actions: None,
                review: Vec::new(),
                usage: None,
                coverage: None,
            });
            let buf = draw_buffer(&mut p, &theme);
            assert!(crate::test_support::find_text(&buf, "Because.").is_some());
            assert!(crate::test_support::find_text(&buf, "tokens").is_none());
        }

        /// A cut source shows one muted coverage line under the answer.
        #[test]
        fn an_answer_shows_the_coverage_line_of_a_cut_source() {
            let theme = Theme::default();
            let mut p = ThreadPanel::new();
            let id = p.thread_mut().ask("ingest".into());
            p.handle_data(AskData::AnswerReady {
                turn_id: id,
                result: Ok(("Done.".into(), vec![])),
                actions: None,
                review: Vec::new(),
                usage: None,
                coverage: Some(Box::new(
                    "Read the first 30,000 of 82,000 characters".into(),
                )),
            });
            let buf = draw_buffer(&mut p, &theme);
            let (ax, ay) = crate::test_support::find_text(&buf, "Done.").expect("the answer");
            let (x, y) =
                crate::test_support::find_text(&buf, "Read the first 30,000 of 82,000 characters")
                    .expect("coverage");
            assert_eq!((x, y), (ax, ay + 1), "right under the answer");
            assert_eq!(buf[(x, y)].fg, theme.gray.to_ratatui(), "muted");
        }

        /// A regenerate forgets the usage of the answer it replaces.
        #[test]
        fn a_regenerate_clears_the_usage() {
            let mut p = ThreadPanel::new();
            let id = p.thread_mut().ask("why?".into());
            p.handle_data(AskData::AnswerReady {
                turn_id: id,
                result: Ok(("Because.".into(), vec![])),
                actions: None,
                review: Vec::new(),
                usage: Some(crate::agent::llm::Usage::default()),
                coverage: None,
            });
            assert!(p.thread().turns()[0].usage_line().is_some());
            assert!(p.thread_mut().regenerate(id).is_some());
            assert!(p.thread().turns()[0].usage_line().is_none());
        }

        /// Clicking the separator row that opens a turn selects that turn — the
        /// rule joins `row_map` as a `Turn(id)` slot.
        #[test]
        fn clicking_a_separator_row_selects_its_turn() {
            let theme = Theme::default();
            let mut p = ThreadPanel::new();
            let a = p.thread_mut().ask("first".into());
            p.thread_mut().complete(a, "aaa".into(), vec![], None);
            let b = p.thread_mut().ask("second".into());
            p.thread_mut().complete(b, "bbb".into(), vec![], None);
            p.focus = ThreadFocus::Turns;
            // Select the first turn so a separator click can move selection.
            p.thread_mut().select_index(0);
            draw(&mut p, &theme, 40, 12, true);

            // The first visible row mapped to `b` is its opening separator.
            let sep_row = p
                .row_map
                .iter()
                .position(|s| matches!(s, RowSlot::Turn(id) if *id == b))
                .expect("turn b has rows on screen");
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let mouse = MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 0,
                row: p.turns_rect.y + sep_row as u16,
                modifiers: KeyModifiers::NONE,
            };
            p.handle_input(&InputEvent::Mouse(mouse), &tx);
            assert_eq!(p.thread().selected().unwrap().id, b);
        }

        #[test]
        fn render_does_not_panic_across_states_and_sizes() {
            let theme = Theme::default();
            let mut p = ThreadPanel::new();
            p.set_engine(Some(test_engine())); // enabled composer render path
            draw(&mut p, &theme, 40, 10, true); // empty thread

            let id = p
                .thread_mut()
                .ask("A fairly long question that should wrap across more than one line".into());
            draw(&mut p, &theme, 40, 10, true); // Thinking

            p.thread_mut().complete(
                id,
                "An answer citing [1] a source and [2] another, spanning multiple \
                 wrapped lines to exercise citation styling."
                    .into(),
                vec![],
                None,
            );
            draw(&mut p, &theme, 40, 10, true); // Done, focused on Turns
            p.focus = ThreadFocus::Turns;
            draw(&mut p, &theme, 40, 10, true);

            let id2 = p.thread_mut().ask("another".into());
            p.thread_mut().fail(id2, "boom".into());
            draw(&mut p, &theme, 40, 10, true); // Error

            p.set_engine(None);
            draw(&mut p, &theme, 40, 10, false); // disabled, unfocused

            draw(&mut p, &theme, 3, 3, true); // degenerate tiny rect
            draw(&mut p, &theme, 0, 0, true); // zero rect
        }

        fn turns_key(p: &mut ThreadPanel, code: KeyCode) {
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            p.handle_input(
                &InputEvent::Key(KeyEvent::new(code, KeyModifiers::NONE)),
                &tx,
            );
        }

        /// A markdown answer (heading + prose citation + fenced code block)
        /// renders through the row map, and the prose citation stays clickable:
        /// the rendered answer slices still map 1:1 to the source, so
        /// `citation_at_column` resolves the marker. (Per-block styling is
        /// unit-tested in `markdown_lines`.) Covers I2's hit-testing constraint.
        #[test]
        fn markdown_answer_keeps_prose_citations_clickable() {
            let theme = Theme::default();
            let mut p = ThreadPanel::new();
            let id = p.thread_mut().ask("q".into());
            let answer = "# Title\nSee [1] here.\n```\nlet x = arr[9];\n```".to_string();
            p.thread_mut().complete(
                id,
                answer.clone(),
                vec![AskSource {
                    path: kimun_core::nfs::VaultPath::new("a.md"),
                    heading: "h".into(),
                    text: String::new(),
                    ordinal: 1,
                    role: None,
                    review: false,
                }],
                None,
            );
            p.focus = ThreadFocus::Turns;
            draw(&mut p, &theme, 60, 12, true);

            // Find the rendered answer row carrying the prose `[1]` and hit-test
            // the marker's column through its stored col_map.
            let hit = p.row_map.iter().find_map(|slot| match slot {
                RowSlot::Answer { range, col_map, .. } if answer[range.clone()].contains("[1]") => {
                    let slice = &answer[range.clone()];
                    let col = slice.find("[1]").unwrap() as u16 + 1;
                    Some(citation_at_column(slice, col_map, col))
                }
                _ => None,
            });
            assert_eq!(
                hit,
                Some(Some(1)),
                "the prose citation resolves through the rendered slice"
            );
        }

        /// Render `p` and click the first cell of `text`; returns the events.
        fn click_text(p: &mut ThreadPanel, text: &str) -> Vec<AppMessage> {
            use ratatui::{Terminal, backend::TestBackend};
            let theme = Theme::default();
            let mut t = Terminal::new(TestBackend::new(80, 12)).unwrap();
            t.draw(|f| p.render(f, f.area(), &theme, true)).unwrap();
            let (x, y) = crate::test_support::find_text(t.backend().buffer(), text)
                .unwrap_or_else(|| panic!("{text:?} not drawn"));
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            p.handle_input(&crate::test_support::mouse_down_at(x, y), &tx);
            crate::test_support::drain(&mut rx).into_iter().collect()
        }

        /// The chips act on the selected turn whatever holds the keyboard —
        /// here the composer, where the `y`/`e` keys would be text.
        #[test]
        fn action_chips_act_from_any_focus() {
            let mut p = ThreadPanel::new();
            p.set_engine(Some(test_engine()));
            let id = p.thread_mut().ask("q".into());
            p.thread_mut().complete(id, "answer".into(), vec![], None);
            p.focus = ThreadFocus::Composer;
            let ev = click_text(&mut p, "[e] Save as note");
            assert!(
                ev.iter().any(|e| matches!(e, AppMessage::FileOp(_))),
                "save as note opens the create dialog: {ev:?}"
            );
            let ev = click_text(&mut p, "[n] New");
            assert!(ev.iter().any(|e| matches!(
                e,
                AppMessage::ExecuteLeaderAction(crate::keys::leader::LeaderAction::AskNew)
            )));
        }

        /// With no turn yet, only Send can act — and only with a question.
        #[test]
        fn turn_chips_are_inert_without_a_turn() {
            let mut p = ThreadPanel::new();
            p.set_engine(Some(test_engine()));
            assert!(click_text(&mut p, "[n] New").is_empty());
            assert!(click_text(&mut p, "[⏎] Send").is_empty(), "empty question");
        }

        /// A completed answer taller than the viewport scrolls so its end is
        /// visible (bottom-follow), not stuck showing the question.
        #[test]
        fn completion_bottom_follows_to_show_the_answer_end() {
            let theme = Theme::default();
            let mut p = ThreadPanel::new();
            p.set_engine(Some(test_engine()));
            let id = p.thread_mut().ask("q".into());
            p.focus = ThreadFocus::Turns;
            // 10 answer lines. Rows: question(1) + 10 + trailing blank(1) = 12.
            let answer = (0..10)
                .map(|i| format!("line{i}"))
                .collect::<Vec<_>>()
                .join("\n");
            p.handle_data(AskData::AnswerReady {
                turn_id: id,
                result: Ok((answer, vec![])),
                actions: None,
                review: Vec::new(),
                usage: None,
                coverage: None,
            });
            // Terminal height 8 − actions(1) − composer(3) = 4 turn rows. Rows
            // total 12 (question 1 + 10 answer + trailing blank 1) → end pins
            // at 12 − 4 = 8.
            draw(&mut p, &theme, 60, 8, true);
            assert_eq!(p.scroll, 8, "bottom-follow shows the answer's end");
        }

        /// Completing an UNSELECTED turn (e.g. regenerating an old turn while
        /// reading another) must not arm bottom-follow — the reader's scroll
        /// and follow flags stay exactly where they were.
        #[test]
        fn completion_of_an_unselected_turn_leaves_scroll_untouched() {
            let mut p = ThreadPanel::new();
            p.set_engine(Some(test_engine()));
            let old = p.thread_mut().ask("old".into());
            p.thread_mut()
                .complete(old, "old answer".into(), vec![], None);
            let new = p.thread_mut().ask("new".into());
            p.thread_mut()
                .complete(new, "new answer".into(), vec![], None);
            // Read the newer turn; take a manual scroll position so we can prove
            // it survives.
            p.thread_mut().select_last();
            p.scroll = 4;
            p.follow_selection = false;
            p.bottom_follow_pending = false;

            // The OLDER (unselected) turn completes a regeneration.
            p.handle_data(AskData::AnswerReady {
                turn_id: old,
                result: Ok(("regenerated".into(), vec![])),
                actions: None,
                review: Vec::new(),
                usage: None,
                coverage: None,
            });
            assert_eq!(p.scroll, 4, "unselected completion must not move scroll");
            assert!(!p.follow_selection, "follow flags untouched");
            assert!(!p.bottom_follow_pending, "bottom-follow not armed");

            // Completing the SELECTED turn does arm bottom-follow, as before.
            let newer = p.thread_mut().ask("newer".into());
            p.handle_data(AskData::AnswerReady {
                turn_id: newer,
                result: Ok(("visible".into(), vec![])),
                actions: None,
                review: Vec::new(),
                usage: None,
                coverage: None,
            });
            assert!(
                p.bottom_follow_pending,
                "selected completion follows bottom"
            );
        }

        /// Selecting an off-screen turn brings it into view; content-scroll keys
        /// clamp to the wrapped-row total.
        #[test]
        fn selection_scrolls_into_view_and_content_scroll_clamps() {
            let theme = Theme::default();
            let mut p = ThreadPanel::new();
            for i in 0..8 {
                let id = p.thread_mut().ask(format!("q{i}"));
                p.thread_mut().complete(id, format!("a{i}"), vec![], None);
            }
            p.focus = ThreadFocus::Turns;
            // First turn: question(1)+answer(1)+blank(1) = 3 rows. Each later
            // turn adds a leading separator: separator(1)+question(1)+answer(1)+
            // blank(1) = 4 rows. 8 turns → 3 + 7×4 = 31 rows.
            // Terminal height 9 − actions(1) − composer(3) = 5 turn rows.
            draw(&mut p, &theme, 60, 9, true); // selection at the last turn

            // Jump the selection to the first turn: it scrolls to the top.
            for _ in 0..8 {
                turns_key(&mut p, KeyCode::Char('k'));
            }
            draw(&mut p, &theme, 60, 9, true);
            assert_eq!(
                p.scroll, 0,
                "selecting the first turn scrolled it into view"
            );

            // End scrolls to the bottom, clamped to total − height (31 − 5 = 26).
            turns_key(&mut p, KeyCode::End);
            draw(&mut p, &theme, 60, 9, true);
            assert_eq!(p.scroll, 26, "content scroll clamps to the last page");
        }

        // ── Action group card ────────────────────────────────────────────

        fn create(path: &str) -> crate::agent::proposal::Proposal {
            crate::agent::proposal::Proposal::CreateNote {
                path: path.into(),
                text: "t".into(),
                zone: None,
                source: None,
                checked_for_duplicates: false,
            }
        }

        /// A panel on Turns focus whose one answered turn holds an open group
        /// of `n` create items (plus `dropped` hidden ones).
        fn card_panel(n: usize, dropped: usize) -> (ThreadPanel, u64) {
            let mut p = ThreadPanel::new();
            p.set_engine(Some(test_engine()));
            let id = p.thread_mut().ask("q".into());
            let items = (0..n).map(|i| create(&format!("note{i}"))).collect();
            let group = crate::ask::actions::ActionGroup::from_proposals(items, dropped);
            p.thread_mut().complete(id, "answer".into(), vec![], group);
            p.focus = ThreadFocus::Turns;
            (p, id)
        }

        fn screen(p: &mut ThreadPanel) -> ratatui::buffer::Buffer {
            use ratatui::{Terminal, backend::TestBackend};
            let theme = Theme::default();
            let mut t = Terminal::new(TestBackend::new(80, 14)).unwrap();
            t.draw(|f| p.render(f, f.area(), &theme, true)).unwrap();
            t.backend().buffer().clone()
        }

        fn has(p: &mut ThreadPanel, text: &str) -> bool {
            crate::test_support::find_text(&screen(p), text).is_some()
        }

        fn press(p: &mut ThreadPanel, c: char, tx: &AppTx) -> EventState {
            let key = KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
            p.handle_input(&InputEvent::Key(key), tx)
        }

        fn group_of(p: &ThreadPanel) -> &crate::ask::actions::ActionGroup {
            p.thread().turns()[0].actions.as_ref().unwrap()
        }

        #[test]
        fn card_renders_items_and_both_chips_for_an_open_group() {
            let (mut p, _) = card_panel(2, 0);
            assert!(has(&mut p, "Proposed changes"));
            assert!(has(&mut p, "[x] Create note0"));
            assert!(has(&mut p, "[x] Create note1"));
            assert!(has(&mut p, "Confirm"));
            assert!(has(&mut p, "Dismiss"));
        }

        #[test]
        fn an_expanded_item_shows_its_diff_and_a_collapsed_one_only_its_label() {
            let (mut p, id) = card_panel(1, 0);
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            p.thread_mut().group_mut(id).unwrap().items[0].diff = Some(vec![
                DiffLine::Same("keep".into()),
                DiffLine::Removed("old line".into()),
                DiffLine::Added("new line".into()),
            ]);
            assert!(has(&mut p, "[x] Create note0"));
            assert!(!has(&mut p, "new line"));
            press(&mut p, 'd', &tx);
            assert!(has(&mut p, "[x] Create note0"));
            assert!(has(&mut p, "- old line"));
            assert!(has(&mut p, "+ new line"));
            assert!(has(&mut p, "  keep"));
            press(&mut p, 'd', &tx);
            assert!(has(&mut p, "[x] Create note0"));
            assert!(!has(&mut p, "new line"));
        }

        #[test]
        fn a_long_diff_draws_forty_lines_and_a_note() {
            let (p, id) = card_panel(1, 0);
            let mut group = p.thread().turns()[0].actions.clone().unwrap();
            let _ = id;
            let plain = Style::default();
            group.items[0].expanded = true;
            group.items[0].diff = Some(
                (0..47)
                    .map(|i| DiffLine::Added(format!("row{i}")))
                    .collect(),
            );
            let mut out = Vec::new();
            render_card(1, &group, 80, [plain; 4], &mut out);
            let text: Vec<String> = out.iter().map(|(_, l)| l.to_string()).collect();
            assert_eq!(text.iter().filter(|l| l.contains("+ row")).count(), 40);
            assert!(text.iter().any(|l| l.contains("... 7 more lines")));
            assert!(!text.iter().any(|l| l.contains("row40")));
        }

        #[test]
        fn a_regroup_row_opens_its_list_with_the_detail_key() {
            let (mut p, id) = card_panel(2, 0);
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            {
                let g = p.thread_mut().group_mut(id).unwrap();
                g.items[0].details = vec!["/wiki/hive to /wiki/bees".into()];
            }
            assert!(has(&mut p, "▸ [x] Create note0"));
            assert!(has(&mut p, "[x] Create note1"));
            assert!(!has(&mut p, "/wiki/hive to /wiki/bees"));
            press(&mut p, 'd', &tx);
            assert!(has(&mut p, "▾ [x] Create note0"));
            assert!(has(&mut p, "/wiki/hive to /wiki/bees"));
            let buf = screen(&mut p);
            let (c0, _) = crate::test_support::find_text(&buf, "Create note0").unwrap();
            let (c1, _) = crate::test_support::find_text(&buf, "/wiki/hive").unwrap();
            assert_eq!(c1, c0 + 2, "two cells deeper than the row text");
            press(&mut p, 'd', &tx);
            assert!(has(&mut p, "▸ [x] Create note0"));
            assert!(!has(&mut p, "/wiki/hive to /wiki/bees"));
        }

        #[test]
        fn the_detail_key_works_after_a_confirm_and_only_for_a_list() {
            use crate::ask::actions::GroupState;
            let (mut p, id) = card_panel(2, 0);
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let has_d = |p: &ThreadPanel| p.hint_shortcuts().iter().any(|(k, _)| k == "d");
            // A card with no list: `d` does nothing and has no hint.
            assert_eq!(press(&mut p, 'd', &tx), EventState::NotConsumed);
            p.thread_mut().group_mut(id).unwrap().items[0].details = vec!["a to b".into()];
            p.thread_mut().group_mut(id).unwrap().state = GroupState::Running;
            assert!(has_d(&p), "the hint stays after the confirm");
            press(&mut p, 'd', &tx);
            assert!(
                has(&mut p, "a to b"),
                "d opens the list of a confirmed card"
            );
            press(&mut p, 'd', &tx);
            assert!(!has(&mut p, "a to b"));
            p.thread_mut().group_mut(id).unwrap().state = GroupState::Dismissed;
            assert!(!has_d(&p));
            assert_eq!(press(&mut p, 'd', &tx), EventState::NotConsumed);
        }

        #[test]
        fn a_click_on_a_list_line_does_not_tick_the_item() {
            let (mut p, id) = card_panel(2, 0);
            p.thread_mut().group_mut(id).unwrap().items[0].details =
                vec!["/wiki/hive to /wiki/bees".into()];
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            press(&mut p, 'd', &tx);
            click_text(&mut p, "/wiki/hive to /wiki/bees");
            assert!(group_of(&p).items[0].ticked, "a list line is not a toggle");
            click_text(&mut p, "Create note0");
            assert!(!group_of(&p).items[0].ticked, "the row still ticks");
        }

        /// Gives item 0 the wiki zone with a way to the inbox, and item 1
        /// the user's notes with no way to switch, as `prepare_zones` would
        /// in a wiki vault for a create and a revise.
        fn zoned_card_panel() -> (ThreadPanel, u64) {
            use crate::ask::actions::ZoneSwitch;
            use kimun_core::Zone;
            let (mut p, id) = card_panel(2, 0);
            let g = p.thread_mut().group_mut(id).unwrap();
            g.items[0].zone = Some(Zone::Wiki);
            g.items[0].switch = Some(ZoneSwitch {
                path: VaultPath::note_path_from("/inbox/note0"),
                zone: Zone::General,
            });
            g.items[1].zone = Some(Zone::General);
            (p, id)
        }

        #[test]
        fn each_item_names_its_zone_and_a_switch_control_moves_it() {
            let (mut p, _) = zoned_card_panel();
            assert!(has(&mut p, "[x] Create note0: \"t\"  in the wiki"));
            assert!(has(&mut p, "[x] Create note1: \"t\"  in your notes"));
            assert!(has(&mut p, "Move to your notes"));
            assert!(!has(&mut p, "Move to the wiki"), "item 1 cannot switch");
            click_text(&mut p, "Move to your notes");
            assert!(has(&mut p, "[x] Create /inbox/note0: \"t\"  in your notes"));
            assert!(has(&mut p, "Move to the wiki"));
            assert!(group_of(&p).items[0].ticked, "a switch does not tick");
        }

        /// A create with a note from the same source names it, and the
        /// Append instead control turns the create into an append to it.
        #[test]
        fn a_note_from_the_same_source_is_named_and_append_instead_turns_the_create() {
            use kimun_core::Zone;
            let (mut p, id) = card_panel(1, 0);
            let g = p.thread_mut().group_mut(id).unwrap();
            g.items[0].zone = Some(Zone::General);
            g.items[0].duplicate = Some(VaultPath::note_path_from("notes/bees-old"));
            assert!(has(
                &mut p,
                "A note from this source exists: notes/bees-old"
            ));
            assert!(has(&mut p, "Append instead"));
            click_text(&mut p, "Append instead");
            assert!(has(
                &mut p,
                "[x] Append to notes/bees-old: \"t\"  in your notes"
            ));
            assert!(!has(&mut p, "Append instead"));
            assert!(!has(&mut p, "A note from this source exists"));
        }

        #[test]
        fn the_w_key_switches_and_shows_in_the_hint_only_when_an_item_can() {
            let (mut p, id) = zoned_card_panel();
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let w_hint = |p: &ThreadPanel| {
                p.hint_shortcuts()
                    .into_iter()
                    .find(|(k, _)| k == "w")
                    .map(|(_, label)| label)
            };
            assert_eq!(w_hint(&p).as_deref(), Some("Move to your notes"));
            assert_eq!(press(&mut p, 'w', &tx), EventState::Consumed);
            assert!(has(&mut p, "Create /inbox/note0: \"t\"  in your notes"));
            assert_eq!(w_hint(&p).as_deref(), Some("Move to the wiki"));
            press(&mut p, 'w', &tx);
            assert!(has(&mut p, "Create note0: \"t\"  in the wiki"));
            // A card where nothing can switch: no hint, and `w` is not used.
            p.thread_mut().group_mut(id).unwrap().items[0].switch = None;
            assert_eq!(w_hint(&p), None);
            assert_eq!(press(&mut p, 'w', &tx), EventState::NotConsumed);
        }

        /// A panel on `vault` with one answered turn, its thread context built
        /// from the vault as the first question builds it.
        async fn answered_panel_on(vault: Arc<NoteVault>) -> ThreadPanel {
            let mut p = ThreadPanel::new();
            p.set_engine(Some(test_engine()));
            p.thread_mut().context_slot().get_or_build(&vault).await;
            p.set_vault(Some(vault));
            let id = p.thread_mut().ask("How do bees talk?".into());
            p.thread_mut()
                .complete(id, "Bees dance. See [[garden]].".into(), vec![], None);
            p.focus = ThreadFocus::Turns;
            p
        }

        fn save_keys(p: &ThreadPanel) -> Vec<(String, String)> {
            p.hint_shortcuts()
                .into_iter()
                .filter(|(_, label)| label.starts_with("Save"))
                .collect()
        }

        #[tokio::test]
        async fn save_to_the_wiki_shows_only_in_a_wiki_vault_and_creates_the_page() {
            let vault = crate::test_support::temp_vault("thread_save_wiki").await;
            vault.validate_and_init().await.unwrap();
            vault
                .wiki_init(kimun_core::WikiInitOptions::default())
                .await
                .unwrap();
            let mut p = answered_panel_on(vault.clone()).await;
            assert!(has(&mut p, "[e] Save as note"));
            assert!(has(&mut p, "[E] Save to the wiki"));
            assert_eq!(
                save_keys(&p),
                vec![
                    ("e".to_string(), "Save as note".to_string()),
                    ("E".to_string(), "Save to the wiki".to_string()),
                ]
            );
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            assert_eq!(press(&mut p, 'E', &tx), EventState::Consumed);
            let mut opened = None;
            while let Some(msg) = rx.recv().await {
                if let AppMessage::OpenPath { path, .. } = msg {
                    opened = Some(path);
                    break;
                }
            }
            let page = opened.expect("the page opens");
            assert_eq!(page, VaultPath::new("/wiki/how-do-bees-talk.md"));
            let text = vault.get_note_text(&page).await.unwrap();
            assert!(!text.contains("[["), "{text}");
            assert!(text.contains("type: Answer"), "{text}");
        }

        #[tokio::test]
        async fn without_a_wiki_the_save_control_is_unchanged() {
            let vault = crate::test_support::temp_vault("thread_save_plain").await;
            vault.validate_and_init().await.unwrap();
            let mut p = answered_panel_on(vault).await;
            assert!(has(&mut p, "[e] Save as note"));
            assert!(!has(&mut p, "Save to the wiki"));
            assert_eq!(
                save_keys(&p),
                vec![("e".to_string(), "Save as note".to_string())]
            );
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            assert_eq!(press(&mut p, 'E', &tx), EventState::NotConsumed);
        }

        #[test]
        fn the_hint_row_offers_details_only_for_a_group_with_a_list() {
            let (mut p, id) = card_panel(2, 0);
            let has_d = |p: &ThreadPanel| {
                p.hint_shortcuts()
                    .iter()
                    .any(|(k, label)| k == "d" && label == "Details")
            };
            assert!(!has_d(&p));
            p.thread_mut().group_mut(id).unwrap().items[1].details = vec!["a to b".into()];
            assert!(has_d(&p));
        }

        #[test]
        fn card_shows_the_hidden_count_when_items_were_dropped() {
            let (mut p, _) = card_panel(1, 1);
            assert!(has(&mut p, "1 proposed item is hidden"));
            assert!(has(&mut p, "(over the limit of 15, or not valid)"));
            let (mut p, _) = card_panel(1, 3);
            assert!(has(&mut p, "3 proposed items are hidden"));
        }

        #[test]
        fn a_card_with_no_item_shows_only_the_hidden_count_and_dismiss() {
            use crate::ask::actions::GroupState;
            let (mut p, _) = card_panel(0, 2);
            assert!(has(&mut p, "2 proposed items are hidden"));
            assert!(has(&mut p, "Dismiss"));
            assert!(!has(&mut p, "Confirm"));
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            click_text(&mut p, "Dismiss");
            assert_eq!(group_of(&p).state, GroupState::Dismissed);
            let (mut p, _) = card_panel(0, 2);
            press(&mut p, 'c', &tx);
            assert_eq!(group_of(&p).state, GroupState::Open, "nothing to confirm");
        }

        #[tokio::test]
        async fn pressing_a_digit_toggles_that_item_and_c_confirms_only_ticked_items() {
            use crate::ask::actions::GroupState;
            let (mut p, _) = card_panel(2, 0);
            p.set_vault(Some(crate::test_support::temp_vault("card_c").await));
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            press(&mut p, '1', &tx);
            assert!(!group_of(&p).items[0].ticked);
            assert!(has(&mut p, "[ ] Create note0"));
            assert!(has(&mut p, "[x] Create note1"));
            press(&mut p, 'c', &tx);
            assert_eq!(group_of(&p).state, GroupState::Running);
            assert!(has(&mut p, "Running"));
            assert!(!has(&mut p, "Confirm"));
        }

        #[tokio::test]
        async fn confirm_runs_only_the_ticked_items() {
            use crate::ask::actions::ItemState;
            let (mut p, id) = card_panel(2, 0);
            p.set_vault(Some(crate::test_support::temp_vault("card_only").await));
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            press(&mut p, '1', &tx);
            press(&mut p, 'c', &tx);
            let msg = tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
                .await
                .expect("the job reports back")
                .expect("channel open");
            let AppMessage::Ask(AskData::ActionsDone {
                turn_id, results, ..
            }) = msg
            else {
                panic!("expected ActionsDone");
            };
            assert_eq!(turn_id, id);
            assert_eq!(results.len(), 1);
            assert_eq!(results[0].0, 1, "only item 1 ran");
            p.thread_mut().finish_actions(turn_id, results);
            assert_eq!(group_of(&p).items[0].state, ItemState::NotRun);
            assert_eq!(group_of(&p).items[1].state, ItemState::Done);
        }

        #[tokio::test]
        async fn a_finished_card_offers_undo_and_u_undoes_it() {
            use crate::ask::actions::GroupState;
            let (mut p, id) = card_panel(1, 0);
            let vault = crate::test_support::temp_vault("card_undo").await;
            p.set_vault(Some(vault.clone()));
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            press(&mut p, 'c', &tx);
            async fn recv(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>) -> AppMessage {
                tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
                    .await
                    .expect("the job reports back")
                    .expect("channel open")
            }
            let AppMessage::Ask(AskData::ActionsDone {
                turn_id,
                results,
                record,
            }) = recv(&mut rx).await
            else {
                panic!("expected ActionsDone");
            };
            assert!(record.is_some(), "the create is recorded");
            p.actions_done(turn_id, results, record, &tx);
            assert_eq!(group_of(&p).state, GroupState::Finished);
            assert!(has(&mut p, "Undo"), "the finished card offers Undo");
            assert!(
                p.row_map
                    .iter()
                    .any(|slot| matches!(slot, RowSlot::CardUndo { turn_id } if *turn_id == id)),
                "the Undo chip is a card row"
            );

            // The continuation turn that follows the confirm is selected:
            // go back to the card to undo it.
            assert_eq!(p.thread().turns().len(), 2);
            p.thread_mut().select_index(0);
            press(&mut p, 'u', &tx);
            assert_eq!(group_of(&p).state, GroupState::Undoing);
            assert!(has(&mut p, "Undoing"));
            let undone = loop {
                if let AppMessage::Ask(AskData::UndoDone { turn_id, result }) = recv(&mut rx).await
                {
                    break (turn_id, result);
                }
            };
            assert_eq!(undone.0, id);
            p.undo_done(undone.0, undone.1, &tx);
            assert_eq!(group_of(&p).state, GroupState::Undone);
            assert!(has(&mut p, "Undone: 0 notes restored, 1 removed"));
            assert!(!vault.exists(&VaultPath::note_path_from("note0")).await);
        }

        /// After a confirm, Ask asks the model again with the results: the
        /// continuation shows right after the card's turn, under its own
        /// title, with the model's text.
        #[tokio::test]
        async fn a_confirmed_card_is_followed_by_its_continuation() {
            use crate::ask::actions::GroupState;
            let (mut p, id) = card_panel(1, 0);
            let vault = crate::test_support::temp_vault("card_continuation").await;
            let llm = Arc::new(crate::agent::testing::ScriptedLlm::always(
                "The note is there now.",
                Default::default(),
            ));
            p.set_engine(Some(AskEngine::with_llm(vault.clone(), llm.clone())));
            p.set_vault(Some(vault.clone()));
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            press(&mut p, 'c', &tx);
            async fn recv(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>) -> AppMessage {
                tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
                    .await
                    .expect("the job reports back")
                    .expect("channel open")
            }
            let AppMessage::Ask(AskData::ActionsDone {
                turn_id,
                results,
                record,
            }) = recv(&mut rx).await
            else {
                panic!("expected ActionsDone");
            };
            p.actions_done(turn_id, results, record, &tx);
            assert_eq!(group_of(&p).state, GroupState::Finished);
            let turns = p.thread().turns();
            assert_eq!(turns.len(), 2);
            assert_eq!(turns[0].id, id);
            assert_eq!(turns[1].question, session::CONTINUATION_TITLE);
            loop {
                if let AppMessage::Ask(data @ AskData::AnswerReady { .. }) = recv(&mut rx).await {
                    p.handle_data(data);
                    break;
                }
            }
            assert!(has(&mut p, session::CONTINUATION_TITLE));
            assert!(has(&mut p, "The note is there now."));
            let asked = llm.prompts().last().cloned().unwrap();
            assert!(asked.contains("Done: Create note0"), "{asked}");
        }

        #[test]
        fn x_dismisses_and_the_chips_disappear() {
            use crate::ask::actions::GroupState;
            let (mut p, _) = card_panel(1, 0);
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            press(&mut p, 'x', &tx);
            assert_eq!(group_of(&p).state, GroupState::Dismissed);
            assert!(!has(&mut p, "Confirm"));
            assert!(!has(&mut p, "Dismiss"));
        }

        /// A panel whose composer sent `task: build an overview`.
        fn task_panel() -> ThreadPanel {
            let mut p = ThreadPanel::new();
            p.set_engine(Some(test_engine()));
            p.prefill_composer("task: build an overview");
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
            p.handle_input(&InputEvent::Key(enter), &tx);
            p
        }

        /// A typed task draws its estimate card with the Approve and Cancel
        /// chips, gives the turn list the keys, and sends nothing.
        #[test]
        fn a_task_shows_its_estimate_card() {
            let mut p = task_panel();
            assert_eq!(p.composer_value(), "", "the composer is cleared");
            assert!(!p.composer_focused(), "the turn list takes a and x");
            // The first draw follows the new turn to its end, the chips.
            assert!(has(&mut p, "Approve  Cancel"));
            assert_eq!(p.thread().turns()[0].question, "build an overview");
            assert!(has(&mut p, crate::ask::task::ESTIMATE_TITLE));
            assert!(
                p.hint_shortcuts()
                    .contains(&("a".to_string(), "Approve".to_string()))
            );
            let mut out = Vec::new();
            render_estimate(1, &Limits::TASK, 400, [Style::default(); 2], &mut out);
            let text: Vec<String> = out.iter().map(|(_, l)| l.to_string()).collect();
            assert!(
                text.iter()
                    .any(|l| l.contains("up to about 4,500,000 tokens")),
                "{text:?}"
            );
            for line in crate::ask::task::estimate_lines(&Limits::TASK) {
                assert!(text.contains(&line), "{line} in {text:?}");
            }
            assert!(matches!(out.last(), Some((RowSlot::TaskChips { .. }, _))));
        }

        /// `x` cancels the estimate and leaves one line; a click on Cancel
        /// does the same.
        #[test]
        fn x_and_a_click_on_cancel_cancel_the_task() {
            let mut p = task_panel();
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            press(&mut p, 'x', &tx);
            assert!(has(&mut p, crate::ask::task::TASK_CANCELLED));
            assert!(!has(&mut p, crate::ask::task::ESTIMATE_TITLE));
            assert!(!has(&mut p, "Approve"));

            let mut p = task_panel();
            click_text(&mut p, "Cancel");
            assert_eq!(
                p.thread().turns()[0].answer,
                crate::ask::task::TASK_CANCELLED
            );
        }

        /// `a` approves: the turn thinks, and the estimate goes.
        #[tokio::test]
        async fn a_approves_the_task() {
            let mut p = task_panel();
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            assert_eq!(press(&mut p, 'a', &tx), EventState::Consumed);
            assert!(matches!(p.thread().turns()[0].status, TurnStatus::Thinking));
            assert!(!has(&mut p, crate::ask::task::ESTIMATE_TITLE));
            assert!(has(&mut p, "thinking"));
        }

        /// The leaf `a t` puts `task: ` in front of the draft, once.
        #[test]
        fn the_task_draft_fills_the_composer() {
            let mut p = ThreadPanel::new();
            p.task_draft();
            assert_eq!(p.composer_value(), "task: ");
            assert!(p.composer_focused());
            p.prefill_composer("tidy my inbox");
            p.task_draft();
            assert_eq!(p.composer_value(), "task: tidy my inbox");
            p.task_draft();
            assert_eq!(p.composer_value(), "task: tidy my inbox");
        }

        #[test]
        fn card_keys_do_nothing_without_an_open_group() {
            let mut p = ThreadPanel::new();
            let id = p.thread_mut().ask("q".into());
            p.thread_mut().complete(id, "a".into(), vec![], None);
            p.focus = ThreadFocus::Turns;
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            for c in ['1', 'c', 'x'] {
                assert_eq!(press(&mut p, c, &tx), EventState::NotConsumed);
            }
        }

        #[test]
        fn confirm_without_a_vault_leaves_the_group_open() {
            use crate::ask::actions::GroupState;
            let (mut p, _) = card_panel(1, 0);
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            press(&mut p, 'c', &tx);
            assert_eq!(group_of(&p).state, GroupState::Open);
        }

        #[tokio::test]
        async fn a_second_c_after_confirm_sends_no_second_job() {
            let (mut p, _) = card_panel(1, 0);
            p.set_vault(Some(crate::test_support::temp_vault("card_cc").await));
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            press(&mut p, 'c', &tx);
            press(&mut p, 'c', &tx);
            let first = tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
                .await
                .expect("the job reports back")
                .expect("channel open");
            assert!(matches!(
                first,
                AppMessage::Ask(AskData::ActionsDone { .. })
            ));
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            assert!(rx.try_recv().is_err(), "no second job");
        }

        #[tokio::test]
        async fn clicking_an_item_toggles_it_and_clicking_confirm_sends_the_job() {
            use crate::ask::actions::GroupState;
            let (mut p, _) = card_panel(2, 0);
            p.set_vault(Some(crate::test_support::temp_vault("card_click").await));
            click_text(&mut p, "Create note0");
            assert!(!group_of(&p).items[0].ticked);
            assert!(group_of(&p).items[1].ticked);
            click_text(&mut p, "Dismiss");
            assert_eq!(group_of(&p).state, GroupState::Dismissed);

            let (mut p, _) = card_panel(1, 0);
            p.set_vault(Some(crate::test_support::temp_vault("card_click2").await));
            click_text(&mut p, "Confirm");
            assert_eq!(group_of(&p).state, GroupState::Running);
        }

        #[test]
        fn a_finished_group_shows_done_failed_and_not_run_words() {
            let mut p = ThreadPanel::new();
            let id = p.thread_mut().ask("q".into());
            let items = (0..3).map(|i| create(&format!("note{i}"))).collect();
            let mut group = crate::ask::actions::ActionGroup::from_proposals(items, 0).unwrap();
            group.begin();
            p.thread_mut()
                .complete(id, "answer".into(), vec![], Some(group));
            p.thread_mut().finish_actions(
                id,
                vec![
                    (0, Ok(crate::ask::actions::ItemDone::default())),
                    (1, Err("boom".into())),
                ],
            );
            assert!(has(&mut p, "done"));
            assert!(has(&mut p, "failed: boom"));
            assert!(has(&mut p, "not run"));
            assert!(!has(&mut p, "Confirm"));
            assert!(!has(&mut p, "Dismiss"));
        }

        #[test]
        fn an_unticked_delete_shows_an_empty_box_and_a_plain_hint() {
            let mut p = ThreadPanel::new();
            let id = p.thread_mut().ask("q".into());
            let delete = crate::agent::proposal::Proposal::DeleteNote {
                path: "old".into(),
                expected_hash: "0123456789abcdef".into(),
            };
            let group =
                crate::ask::actions::ActionGroup::from_proposals(vec![create("a"), delete], 0)
                    .unwrap();
            p.thread_mut()
                .complete(id, "answer".into(), vec![], Some(group));
            assert!(has(&mut p, "[ ] Delete old"));
            assert!(has(&mut p, crate::ask::actions::DELETE_TICK_HINT));
        }
    }
}

#[cfg(test)]
mod ingest_tests {
    use kimun_core::WikiInitOptions;

    use super::*;
    use crate::agent::testing::ScriptedLlm;
    use crate::ask::actions::{ClientStep, ItemAction, ItemDone};
    use crate::logic::message::AppMessage;

    type Stub = ScriptedLlm;

    /// Whether the model's `n`th loop call offered the proposal tool.
    fn may_propose(stub: &Stub, n: usize) -> bool {
        stub.seen_chats()[n]
            .tools
            .contains(&crate::agent::tools::PROPOSE_TOOL)
    }

    type Rx = tokio::sync::mpsc::UnboundedReceiver<AppMessage>;

    /// A panel with a stub Ask engine and a vault, a wiki when `wiki` is set.
    async fn panel(wiki: bool) -> (ThreadPanel, Arc<Stub>, Arc<NoteVault>, AppTx, Rx) {
        let vault = crate::test_support::temp_vault("ingest_panel").await;
        if wiki {
            vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        }
        let stub = Arc::new(Stub::always("Done.", Default::default()));
        let mut p = ThreadPanel::new();
        p.set_engine(Some(AskEngine::with_llm(vault.clone(), stub.clone())));
        p.set_vault(Some(vault.clone()));
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        (p, stub, vault, tx, rx)
    }

    /// Type `text` and submit it, then deliver the start of the ingest.
    async fn type_ingest(p: &mut ThreadPanel, tx: &AppTx, rx: &mut Rx, text: &str) {
        p.composer.set_value(text);
        p.submit(tx);
        let Some(AppMessage::Ask(AskData::IngestStart { turn_id, start })) = rx.recv().await else {
            panic!("expected IngestStart");
        };
        p.handle_ingest_start(turn_id, start, tx);
    }

    /// Deliver the next answer of a job to the panel.
    async fn deliver(p: &mut ThreadPanel, rx: &mut Rx) {
        let Some(AppMessage::Ask(data @ AskData::AnswerReady { .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        p.handle_data(data);
    }

    fn first_item(p: &ThreadPanel) -> (ClientStep, String) {
        let item = p.thread().turns()[0]
            .actions
            .as_ref()
            .expect("a card")
            .items[0]
            .clone();
        let ItemAction::Client(step) = item.action else {
            panic!()
        };
        (step, item.label)
    }

    /// Run the card of turn `id` by hand: it saved `saved`.
    fn finish_card(p: &mut ThreadPanel, id: u64, result: Result<ItemDone, String>) {
        p.thread_mut().group_mut(id).unwrap().begin().unwrap();
        p.thread_mut().finish_actions(id, vec![(0, result)]);
    }

    #[tokio::test]
    async fn typing_ingest_with_a_url_in_a_wiki_vault_makes_a_clip_source_card_and_no_model_call() {
        let (mut p, stub, _v, tx, mut rx) = panel(true).await;
        type_ingest(&mut p, &tx, &mut rx, "ingest https://a.example/x").await;
        let turn = &p.thread().turns()[0];
        assert_eq!(turn.question, "Ingest https://a.example/x");
        assert!(matches!(turn.status, TurnStatus::Done));
        assert!(turn.answer.contains("Confirm the card"));
        assert!(turn.pending_ingest.is_some_and(|i| i.wiki));
        let (step, label) = first_item(&p);
        assert_eq!(
            step,
            ClientStep::ClipSource {
                url: "https://a.example/x".into()
            }
        );
        assert_eq!(label, "Save https://a.example/x as a source");
        assert!(stub.prompts().is_empty());
        assert!(p.composer.value().is_empty());
    }

    #[tokio::test]
    async fn typing_ingest_with_a_url_in_a_plain_vault_makes_a_note_card_for_the_inbox() {
        let (mut p, stub, v, tx, mut rx) = panel(false).await;
        type_ingest(&mut p, &tx, &mut rx, "ingest https://a.example/x").await;
        let (step, _) = first_item(&p);
        assert_eq!(
            step,
            ClientStep::ClipNote {
                url: "https://a.example/x".into(),
                folder: v.inbox_path().clone()
            }
        );
        assert!(
            p.thread().turns()[0]
                .pending_ingest
                .is_some_and(|i| !i.wiki)
        );
        assert!(stub.prompts().is_empty());
    }

    #[tokio::test]
    async fn ingest_of_a_note_in_the_sources_folder_starts_the_follow_up_at_once() {
        let (mut p, stub, v, tx, mut rx) = panel(true).await;
        v.create_note(
            &VaultPath::note_path_from("wiki/sources/bees"),
            "Bees sting.",
        )
        .await
        .unwrap();
        type_ingest(&mut p, &tx, &mut rx, "ingest wiki/sources/bees").await;
        assert_eq!(p.thread().turns().len(), 1, "no card, one turn");
        assert_eq!(p.thread().turns()[0].question, "Ingest bees: wiki changes");
        assert!(matches!(p.thread().turns()[0].status, TurnStatus::Thinking));
        deliver(&mut p, &mut rx).await;
        let calls = stub.prompts();
        assert!(!calls.is_empty());
        assert!(
            calls[0].contains("Question: Ingest the source \"bees\": Bees sting."),
            "{}",
            calls[0]
        );
        assert!(may_propose(&stub, 0), "the agent may propose");
    }

    #[tokio::test]
    async fn ingest_of_a_note_outside_the_sources_folder_makes_a_copy_card_in_a_wiki_vault() {
        let (mut p, stub, v, tx, mut rx) = panel(true).await;
        let note = VaultPath::note_path_from("notes/bees");
        v.create_note(&note, "Bees sting.").await.unwrap();
        type_ingest(&mut p, &tx, &mut rx, "ingest notes/bees").await;
        let (step, label) = first_item(&p);
        assert_eq!(step, ClientStep::CopyToSources { from: note.clone() });
        assert_eq!(
            label,
            format!("Add {} to the wiki as a source", note.to_bare_string())
        );
        assert!(stub.prompts().is_empty());
    }

    #[tokio::test]
    async fn ingest_of_a_note_in_a_plain_vault_starts_the_follow_up_at_once() {
        let (mut p, stub, v, tx, mut rx) = panel(false).await;
        v.create_note(&VaultPath::note_path_from("notes/bees"), "Bees sting.")
            .await
            .unwrap();
        type_ingest(&mut p, &tx, &mut rx, "ingest notes/bees").await;
        assert_eq!(p.thread().turns().len(), 1);
        assert_eq!(p.thread().turns()[0].question, "Ingest bees: summary note");
        deliver(&mut p, &mut rx).await;
        assert!(!stub.prompts().is_empty(), "the follow-up asked the model");
    }

    #[tokio::test]
    async fn ingest_of_a_missing_note_fails_the_turn_with_a_plain_message() {
        let (mut p, stub, _v, tx, mut rx) = panel(true).await;
        type_ingest(&mut p, &tx, &mut rx, "ingest notes/nope").await;
        let turn = &p.thread().turns()[0];
        let TurnStatus::Error(e) = &turn.status else {
            panic!("expected an error");
        };
        assert!(e.starts_with("I cannot find that note: "), "{e}");
        assert!(stub.prompts().is_empty());
        // Nothing to regenerate: the turn made no model call.
        let (tx2, _rx2) = tokio::sync::mpsc::unbounded_channel();
        p.regenerate_selected(&tx2);
        assert!(matches!(p.thread().turns()[0].status, TurnStatus::Error(_)));
    }

    /// A wiki panel after the first card of an ingest of `https://a.example/x`,
    /// with the saved source on disk.
    async fn after_card(
        text: &str,
    ) -> (
        ThreadPanel,
        Arc<Stub>,
        Arc<NoteVault>,
        AppTx,
        Rx,
        VaultPath,
        u64,
    ) {
        let (mut p, stub, v, tx, mut rx) = panel(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        v.create_note(&saved, text).await.unwrap();
        type_ingest(&mut p, &tx, &mut rx, "ingest https://a.example/x").await;
        let id = p.thread().turns()[0].id;
        (p, stub, v, tx, rx, saved, id)
    }

    #[tokio::test]
    async fn confirming_the_first_card_starts_the_follow_up_with_the_saved_path() {
        let (mut p, stub, _v, tx, mut rx, saved, id) = after_card("Bees sting.").await;
        finish_card(
            &mut p,
            id,
            Ok(ItemDone {
                saved: Some(saved),
                already: false,
                ..Default::default()
            }),
        );
        p.continue_ingest(id, &tx);
        assert_eq!(p.thread().turns().len(), 2);
        let follow = p.thread().selected().unwrap();
        assert_eq!(follow.question, "Ingest page: wiki changes");
        assert!(p.thread().turns()[0].pending_ingest.is_none());
        deliver(&mut p, &mut rx).await;
        let calls = stub.prompts();
        assert!(!calls.is_empty());
        assert!(calls[0].contains("Bees sting."), "the source text");
        assert!(
            calls[0].contains("Question: Ingest the source"),
            "{}",
            calls[0]
        );
        assert!(may_propose(&stub, 0));
    }

    #[tokio::test]
    async fn an_already_clipped_source_starts_the_follow_up_and_says_so() {
        let (mut p, _stub, _v, tx, _rx, saved, id) = after_card("Bees sting.").await;
        finish_card(
            &mut p,
            id,
            Ok(ItemDone {
                saved: Some(saved),
                already: true,
                ..Default::default()
            }),
        );
        p.continue_ingest(id, &tx);
        assert_eq!(
            p.thread().selected().unwrap().question,
            "Ingest page: wiki changes (already saved)"
        );
    }

    #[tokio::test]
    async fn a_failed_clip_starts_no_follow_up() {
        let (mut p, stub, _v, tx, _rx, _saved, id) = after_card("x").await;
        finish_card(&mut p, id, Err("page not found".into()));
        p.continue_ingest(id, &tx);
        assert_eq!(p.thread().turns().len(), 1);
        assert!(p.thread().turns()[0].pending_ingest.is_none());
        assert!(stub.prompts().is_empty());
    }

    /// The start of an ingest for a turn that is not being read (or is gone)
    /// leaves the scroll alone, like an unselected completion.
    #[tokio::test]
    async fn an_ingest_start_of_an_unselected_turn_leaves_scroll_untouched() {
        let mut p = ThreadPanel::new();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let start = p.thread_mut().ask_ingest_start("Ingest x".into());
        let other = p.thread_mut().ask("other".into());
        p.thread_mut().complete(other, "a".into(), vec![], None);
        p.thread_mut().select_last();
        p.scroll = 4;
        p.follow_selection = false;
        p.bottom_follow_pending = false;
        p.handle_ingest_start(start, Err("no such note".into()), &tx);
        p.handle_ingest_start(9999, Err("gone".into()), &tx);
        assert_eq!(p.scroll, 4, "an unselected start must not move scroll");
        assert!(!p.follow_selection && !p.bottom_follow_pending);
        // The selected turn does follow the bottom.
        let selected = p.thread_mut().ask_ingest_start("Ingest y".into());
        p.handle_ingest_start(selected, Err("no such note".into()), &tx);
        assert!(p.bottom_follow_pending, "the selected start follows bottom");
    }

    /// A call while the card still runs must not use up the follow-up: the
    /// call after the card finished still starts it.
    #[tokio::test]
    async fn a_follow_up_call_while_the_card_runs_keeps_the_follow_up() {
        let (mut p, _stub, _v, tx, _rx, saved, id) = after_card("Bees sting.").await;
        p.thread_mut().group_mut(id).unwrap().begin().unwrap();
        p.continue_ingest(id, &tx);
        assert_eq!(p.thread().turns().len(), 1, "nothing starts while it runs");
        assert!(p.thread().turns()[0].pending_ingest.is_some());
        p.thread_mut().finish_actions(
            id,
            vec![(
                0,
                Ok(ItemDone {
                    saved: Some(saved),
                    already: false,
                    ..Default::default()
                }),
            )],
        );
        p.continue_ingest(id, &tx);
        assert_eq!(p.thread().turns().len(), 2, "the follow-up starts");
    }

    #[tokio::test]
    async fn calling_the_follow_up_twice_starts_it_once() {
        let (mut p, _stub, _v, tx, _rx, saved, id) = after_card("Bees sting.").await;
        finish_card(
            &mut p,
            id,
            Ok(ItemDone {
                saved: Some(saved),
                already: false,
                ..Default::default()
            }),
        );
        p.continue_ingest(id, &tx);
        p.continue_ingest(id, &tx);
        assert_eq!(p.thread().turns().len(), 2);
    }

    #[tokio::test]
    async fn regenerating_the_start_turn_flashes_why_not() {
        let (mut p, _stub, _v, _tx, _rx, _saved, _id) = after_card("x").await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        p.regenerate_selected(&tx);
        assert!(matches!(
            rx.try_recv(),
            Ok(AppMessage::FlashMessage(m)) if m == session::NO_REGENERATE_START
        ));
        assert!(matches!(p.thread().turns()[0].status, TurnStatus::Done));
    }

    #[tokio::test]
    async fn dismissing_the_first_card_starts_no_follow_up() {
        let (mut p, stub, _v, tx, _rx, _saved, id) = after_card("x").await;
        p.dismiss_group(id, &tx);
        assert!(p.thread().turns()[0].pending_ingest.is_none());
        p.continue_ingest(id, &tx);
        assert_eq!(p.thread().turns().len(), 1);
        assert!(stub.prompts().is_empty());
    }

    #[tokio::test]
    async fn regenerating_the_follow_up_reads_the_source_again() {
        let (mut p, stub, v, tx, mut rx, saved, id) = after_card("Old text.").await;
        finish_card(
            &mut p,
            id,
            Ok(ItemDone {
                saved: Some(saved.clone()),
                already: false,
                ..Default::default()
            }),
        );
        p.continue_ingest(id, &tx);
        deliver(&mut p, &mut rx).await;
        v.save_note(&saved, "New text.").await.unwrap();
        p.regenerate_selected(&tx);
        deliver(&mut p, &mut rx).await;
        let calls = stub.prompts();
        assert!(calls.len() >= 2, "both jobs asked the model");
        let last = calls.last().unwrap();
        assert!(calls[0].contains("Old text."), "{}", calls[0]);
        assert!(last.contains("New text."), "{last}");
        assert!(may_propose(&stub, stub.seen_chats().len() - 1));
        // The start turn never regenerates.
        p.thread_mut().select_index(0);
        p.regenerate_selected(&tx);
        assert!(matches!(p.thread().turns()[0].status, TurnStatus::Done));
    }

    #[tokio::test]
    async fn history_after_an_ingest_holds_no_source_text() {
        let (mut p, _stub, _v, tx, mut rx, saved, id) = after_card("Secret source text.").await;
        finish_card(
            &mut p,
            id,
            Ok(ItemDone {
                saved: Some(saved),
                already: false,
                ..Default::default()
            }),
        );
        p.continue_ingest(id, &tx);
        deliver(&mut p, &mut rx).await;
        p.thread_mut().ask("next question".into());
        let history = p.thread().history();
        assert_eq!(history.len(), 2);
        assert_eq!(history[1].0, "Ingest page: wiki changes");
        assert_eq!(history[1].1, "Done.");
        for (q, a) in &history {
            assert!(!q.contains("Secret source text."), "{q}");
            assert!(!a.contains("Secret source text."), "{a}");
            assert!(!q.starts_with("Ingest the source"), "{q}");
        }
    }

    #[tokio::test]
    async fn typing_ingest_with_no_argument_is_a_normal_question() {
        let (mut p, _stub, _v, tx, _rx) = {
            let (p, s, v, tx, rx) = panel(true).await;
            (p, s, v, tx, rx)
        };
        p.composer.set_value("ingest");
        p.submit(&tx);
        let turn = p.thread().selected().unwrap();
        assert_eq!(turn.question, "ingest");
        assert!(!turn.ingest_start);
    }

    #[tokio::test]
    async fn typing_ingest_with_two_words_is_a_normal_question() {
        let (mut p, _stub, _v, tx, _rx) = panel(true).await;
        p.composer.set_value("ingest the news");
        p.submit(&tx);
        let turn = p.thread().selected().unwrap();
        assert_eq!(turn.question, "ingest the news");
        assert!(!turn.ingest_start);
    }

    #[tokio::test]
    async fn an_ingest_with_no_vault_or_no_engine_does_nothing() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut p = ThreadPanel::new();
        p.set_engine(Some(crate::test_support::placeholder_ask_engine()));
        p.composer.set_value("ingest https://a.example/x");
        p.submit(&tx);
        assert!(p.thread().is_empty(), "no vault");
        let (mut p, _s, _v, tx, _rx) = panel(true).await;
        p.set_engine(None);
        p.composer.set_value("ingest https://a.example/x");
        p.submit(&tx);
        assert!(p.thread().is_empty(), "no engine");
    }

    /// A long note is read in parts. `x` on a part's card skips it and
    /// starts the next part; a part whose answer has no card starts the
    /// next at once (the app calls `continue_parts` after each answer).
    #[tokio::test]
    async fn a_long_source_is_read_in_parts_and_x_skips_a_part() {
        let (mut p, stub, v, tx, mut rx) = panel(false).await;
        let text = (1..=82)
            .map(|i| format!("Paragraph {i:02}. {}", "b".repeat(984)))
            .collect::<Vec<_>>()
            .join("\n\n");
        v.create_note(&VaultPath::note_path_from("long"), &text)
            .await
            .unwrap();
        type_ingest(&mut p, &tx, &mut rx, "ingest long").await;
        // Part 1 lands with a card.
        let Some(AppMessage::Ask(AskData::AnswerReady {
            turn_id,
            result,
            review,
            usage,
            coverage,
            ..
        })) = rx.recv().await
        else {
            panic!("expected AnswerReady");
        };
        let card = crate::ask::actions::ActionGroup::from_proposals(
            vec![crate::agent::proposal::Proposal::CreateNote {
                path: "summary".into(),
                text: "# Summary".into(),
                zone: None,
                source: None,
                checked_for_duplicates: false,
            }],
            0,
        );
        p.handle_data(AskData::AnswerReady {
            turn_id,
            result,
            actions: card,
            review,
            usage,
            coverage,
        });
        p.continue_parts(turn_id, &tx);
        assert_eq!(p.thread().turns().len(), 1, "part 2 waits for the card");
        assert_eq!(
            p.thread().turns()[0].coverage.as_deref(),
            Some("Part 1 of 3")
        );
        p.focus = ThreadFocus::Turns;
        let key = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
        p.handle_input(&InputEvent::Key(key), &tx);
        assert_eq!(p.thread().turns().len(), 2, "x started part 2");
        assert_eq!(p.thread().turns()[1].question, "Ingest long: part 2 of 3");
        // Part 2 has no card: part 3 starts once it lands.
        deliver(&mut p, &mut rx).await;
        let second = p.thread().turns()[1].id;
        p.continue_parts(second, &tx);
        deliver(&mut p, &mut rx).await;
        let lines: Vec<_> = p
            .thread()
            .turns()
            .iter()
            .map(|t| t.coverage.clone())
            .collect();
        assert_eq!(
            lines,
            ["Part 1 of 3", "Part 2 of 3", "Part 3 of 3"].map(|l| Some(l.to_string()))
        );
        assert!(
            stub.prompts()
                .iter()
                .any(|p| p.contains("This is part 3 of 3") && p.contains("Paragraph 61."))
        );
    }
}

/// The multi-line composer and its paste chip (spec Q17).
#[cfg(test)]
mod composer_tests;
