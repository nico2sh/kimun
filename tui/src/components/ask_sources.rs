//! `SourcesPanel` — the Ask workspace's drawer view (CONTEXT.md: **Sources
//! view**, **Source reader**): a ranked per-turn source list that
//! reveals the full note — the retrieved section highlighted — in an inline
//! preview, without leaving the answer.
//!
//! Composes the shared list engine ([`SearchList`]) the same way the FIND
//! drawer (`query_panel.rs`) does — the panel no longer hand-rolls
//! `List`/`ListState`, a cursor, selection styling, plain-letter matching, or a
//! chord pre-intercept. The engine owns navigation, the (new) filter input,
//! selection, list scroll, the list-focus verbs (`l`/`h`/`o`/`y`), the Right/Left preview keys, the
//! FollowLink / `Ctrl+Y` intercepts, and mouse hit-testing; on top of it the
//! panel composes the shared [`PreviewPane`](crate::components::preview_pane::PreviewPane) reveal (the **Source reader**) and
//! the per-turn note-load lifecycle.
//!
//! Unlike FIND (which opens on its query input), the Sources view opens on the
//! list ([`Focus::List`]) — the first production user of `opening_focus`. Its
//! rows are per-turn in-memory sources, so it composes `SearchList` directly
//! (built synchronously over a [`StaticRowSource`]) rather than through
//! `QueryListPanel`:
//! `QueryListPanel` is a bare list with no `PreviewPane` and it swallows the
//! `ListVerb`/`Intercepted` reactions the reveal is driven by.
//!
//! The per-turn sources live in the engine's row set (there is no parallel
//! copy): `set_turn`/`refresh`/`reset` rebuild the engine over the turn's rows,
//! and the directed reveals (`open_reader`/`focus_source`) and note-load
//! resolution all read them back through the engine.

use std::ops::Range;
use std::sync::Arc;

use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, Borders, ListItem, Paragraph};

use crate::ask::{AskSource, locate};
use crate::components::event_state::EventState;
use crate::components::events::InputEvent;
use crate::components::expand_chevron::{ExpandControl, ExpandDir};
use crate::components::note_reader::{NoteAnchor, NoteReader, ReaderMode};
use crate::components::panel::panel_block;
use crate::components::preview_pane::{PreviewHeader, Step};
use crate::components::rich_row::RichRow;
use crate::components::search_list::{
    Filter, Focus, KeyReaction, ListRow, SearchList, SearchMouse, SearchRow, StaticRowSource,
};
use crate::keys::KeyBindings;
use crate::keys::action_shortcuts::ActionShortcuts;
use crate::keys::key_combo::KeyCombo;
use crate::logic::message::{AppMessage, AppTx, AskData, redraw_callback};
use crate::settings::icons::Icons;
use crate::settings::themes::Theme;

/// Rows a PageUp/PageDown leaves visible from the previous view (shared
/// convention with the note preview and the Ask thread).
const PAGE_OVERLAP: u16 = 2;

/// The retrieved section of the anchored source in its note's `text`.
fn source_section(text: &str, anchor: &NoteAnchor) -> Option<Range<usize>> {
    locate::section_range(text, &anchor.heading, &anchor.chunk)
}

fn reader_note(path: VaultPath, text: Option<String>) -> AppMessage {
    AppMessage::Ask(AskData::ReaderNote { path, text })
}

/// One list-engine row: a per-turn source plus its 1-based rank (its position
/// in the turn's ranked list — kept on the row so it survives filtering). The
/// [`SearchRow`] bridge draws it as the shared [`RichRow`] and exposes the
/// heading + path as the fuzzy-filter haystack.
#[derive(Clone)]
struct SourceRow {
    rank: usize,
    source: AskSource,
    /// The `heading path` haystack the list's `Filter::Fuzzy` matches, so the
    /// new filter input narrows the turn's sources by heading or path text.
    filter_text: String,
}

impl SourceRow {
    fn new(rank: usize, source: AskSource) -> Self {
        let filter_text = format!("{} {}", source.heading, source.path);
        Self {
            rank,
            source,
            filter_text,
        }
    }
}

impl ListRow for SourceRow {
    fn match_text(&self) -> Option<&str> {
        Some(&self.filter_text)
    }

    fn yank_target(&self) -> Option<crate::components::search_list::YankTarget> {
        Some(crate::components::search_list::YankTarget::path(
            self.source.path.to_string(),
        ))
    }
}

impl SearchRow for SourceRow {
    fn to_list_item(&self, theme: &Theme, _icons: &Icons, _selected: bool) -> ListItem<'static> {
        source_row(self.rank, &self.source, theme).into_list_item(theme)
    }

    fn visual_height(&self) -> u16 {
        // Title line + dim filename line (the date is inline on the title).
        2
    }
}

/// The Ask workspace's Sources drawer view: a ranked source list (on the shared
/// [`SearchList`]) with the shared [`PreviewPane`](crate::components::preview_pane::PreviewPane) revealing the selected
/// source's note below/over it.
pub struct SourcesPanel {
    turn_id: Option<u64>,
    /// The shared list engine: query/filter input, result list, selection,
    /// list scroll, list-focus verbs and intercepts. Rebuilt per turn,
    /// synchronously, over the turn's in-memory rows (a [`StaticRowSource`]).
    list: SearchList<SourceRow>,
    /// The **Source reader**: the shared preview surface plus the note load
    /// behind it, keyed by the anchored source (stale loads are dropped by
    /// path; another section of the same note moves the highlight without a
    /// refetch). Shared with SEM.
    reader: NoteReader,
    icons: Icons,
    /// Combos the engine intercepts: FollowLink (open). Registered on every
    /// rebuilt list, so an interception here is unambiguously "open".
    intercept: Vec<KeyCombo>,
    /// The user's yank chords, handed to each rebuilt list so the engine can
    /// claim them itself.
    yank_combos: Vec<KeyCombo>,
    /// The preview content viewport height from the last render — the page size
    /// for PageUp/PageDown content scrolling in the Full preview.
    preview_page: u16,
    /// The row chevron and the Alt+Right / Alt+Left chords that step the
    /// preview from either focus.
    expand: ExpandControl,
}

impl SourcesPanel {
    pub fn new(vault: Arc<NoteVault>, key_bindings: &KeyBindings) -> Self {
        let map = key_bindings.to_hashmap();
        let follow = map
            .get(&ActionShortcuts::FollowLink)
            .cloned()
            .unwrap_or_default();
        // The yank chord is NOT intercepted here any more. It used to be a
        // hardcoded Ctrl+Y in this panel's intercept list — which also meant it
        // ignored any rebinding. SearchList now claims the chord itself, from
        // the user's own binding.
        let intercept = follow;
        let icons = Icons::new(false);
        // The initial (turn-less) list is empty and built synchronously
        // ([`build_list`] uses `build_with_rows`), so the redraw callback is
        // never fired — a no-op is harmless by construction.
        let yank_combos = key_bindings.combos_for(&ActionShortcuts::YankRow);
        let list = build_list(
            Vec::new(),
            &intercept,
            &yank_combos,
            &icons,
            Arc::new(|| {}),
        );
        Self {
            turn_id: None,
            list,
            reader: NoteReader::new(vault, source_section, reader_note),
            icons,
            intercept,
            yank_combos,
            preview_page: 0,
            expand: ExpandControl::new(),
        }
    }

    /// Repopulates the list for `turn_id` and collapses the preview. A repeated
    /// call with the same `turn_id` is a no-op — it keeps the selection (and the
    /// preview state) exactly as-is when a selection sync re-points the drawer
    /// at the already-shown turn. Regeneration replaces a turn's sources with
    /// the fresh ones on completion, but that goes through
    /// [`refresh`](Self::refresh) (which never short-circuits), not here.
    pub fn set_turn(&mut self, turn_id: u64, sources: Vec<AskSource>, tx: &AppTx) {
        if self.turn_id == Some(turn_id) {
            return;
        }
        self.refresh(turn_id, sources, tx);
    }

    /// Force the source list for `turn_id` to `sources`, even when it's the
    /// turn already shown — the answer-completion path, where a `Thinking`
    /// turn (empty sources) gains its sources once the answer lands. Unlike
    /// [`set_turn`](Self::set_turn), it never short-circuits on a matching id.
    /// Collapses the preview and resets to the top.
    pub fn refresh(&mut self, turn_id: u64, sources: Vec<AskSource>, tx: &AppTx) {
        self.turn_id = Some(turn_id);
        self.rebuild_list(sources, tx);
        self.reader.preview.reset();
        self.reader.drop_text();
    }

    /// Clear the panel back to its empty, collapsed state — the "new
    /// conversation" action (leader `a n`) drops the old turn's sources.
    pub fn reset(&mut self, tx: &AppTx) {
        self.turn_id = None;
        self.rebuild_list(Vec::new(), tx);
        self.reader.preview.reset();
        self.reader.drop_text();
    }

    /// (Re)build the list engine over `sources` (rank = 1-based position), the
    /// engine-per-turn pattern: the turn's rows live only in the engine. The
    /// rows are applied synchronously ([`build_list`] uses `build_with_rows`),
    /// so they are present the instant this returns — no async load to wake a
    /// redraw for. `tx` is still threaded to the engine's (never-fired) redraw
    /// callback, harmless by construction.
    fn rebuild_list(&mut self, sources: Vec<AskSource>, tx: &AppTx) {
        let rows: Vec<SourceRow> = sources
            .into_iter()
            .enumerate()
            .map(|(i, s)| SourceRow::new(i + 1, s))
            .collect();
        self.list = build_list(
            rows,
            &self.intercept,
            &self.yank_combos,
            &self.icons,
            redraw_callback(tx.clone()),
        );
    }

    /// Whether the current turn has any sources — read from the engine's row
    /// set (the panel keeps no parallel copy).
    fn has_sources(&self) -> bool {
        !self.list.rows().is_empty()
    }

    /// The source at rank position `index` (0-based), from the engine's full
    /// (unfiltered) row set.
    fn source_at(&self, index: usize) -> Option<&AskSource> {
        self.list.rows().get(index).map(|r| &r.source)
    }

    /// Point the list selection at the source with citation `ordinal` and
    /// collapse the preview — a citation click in the thread asks the drawer to
    /// reveal that exact source in the list. This is the ordinal→row boundary:
    /// the panel lists sources in rank order, so it resolves the ordinal to a
    /// position by matching the engine's rows, never by assuming `ordinal - 1`.
    /// An ordinal with no matching source is ignored. Clears any active filter
    /// so the target is never hidden.
    pub fn focus_source(&mut self, ordinal: usize) {
        self.list.set_query(""); // clear any filter so the target is never hidden
        self.reader.preview.reset();
        self.reader.drop_text();
        // The turn's rows are applied synchronously on rebuild, so the target is
        // present now: resolve the ordinal to its visible position and select it
        // inline — no deferral, even for a cross-turn citation click that ran
        // `set_turn` in the same tick. An unknown ordinal is ignored.
        if let Some(pos) = self
            .list
            .visible_rows()
            .iter()
            .position(|r| r.source.ordinal == ordinal)
        {
            self.list.select(pos);
        }
    }

    /// Reveal `sources[source_index]` in the preview (leader `a o`): point the
    /// selection at it and make sure the preview ends *revealed* on that source.
    /// Collapsed opens to the half-height Context preview; an already-open
    /// Context/Full stays at its expand level and re-points onto the new source
    /// (never collapsing the way a plain selection move would). Spawns/refreshes
    /// the note load. No-op for an out-of-range index.
    pub fn open_reader(&mut self, source_index: usize, tx: &AppTx) {
        self.list.set_query("");
        // The turn's rows are present synchronously after `set_turn`, so this
        // resolves on the first press — even when leader `a o` runs `set_turn`
        // then `open_reader(0)` in the same tick.
        let Some(source) = self.source_at(source_index).cloned() else {
            return;
        };
        self.list.select(source_index);
        let sel = Some(source.path.clone());
        if self.reader.preview.is_collapsed() {
            self.reader.preview.toggle(sel); // Collapsed -> Context
        } else {
            self.reader.preview.repoint(sel); // keep the expand level, re-anchor here
        }
        self.reader.ensure(anchor_of(&source), tx);
    }

    /// Accepts a `ReaderNote` only when the panel is currently awaiting that
    /// exact path (stale-drop: a source switch, or a new turn, before the load
    /// lands must not clobber whatever is anchored now). Any other `AskData`
    /// variant is addressed elsewhere and ignored.
    pub fn handle_data(&mut self, data: AskData) {
        if let AskData::ReaderNote { path, text } = data {
            self.reader.deliver(path, text);
        }
    }

    pub fn hint_shortcuts(&self) -> Vec<(String, String)> {
        if self.list.focus() == Focus::Input {
            return vec![
                ("Esc".into(), "list".into()),
                ("type".into(), "filter".into()),
            ];
        }
        if self.reader.preview.is_collapsed() {
            vec![
                ("j/k".into(), "Select".into()),
                ("Enter/l/\u{2192}".into(), "Preview".into()),
                ("o/^N".into(), "Open".into()),
                ("y".into(), "Yank".into()),
                ("i".into(), "Filter".into()),
            ]
        } else {
            vec![
                ("j/k".into(), "Select".into()),
                if self.reader.preview.is_full() {
                    ("Enter/l".into(), "Collapse".into())
                } else {
                    ("Enter/l/\u{2192}".into(), "Full".into())
                },
                ("h/\u{2190}/Esc".into(), "Back".into()),
                ("o/^N".into(), "Open".into()),
            ]
        }
    }

    pub fn handle_input(&mut self, event: &InputEvent, tx: &AppTx) -> EventState {
        let key = match event {
            InputEvent::Key(key) => key,
            // The mouse wheel scrolls the open preview's content or the list
            // (converged with FIND, where the engine routes the wheel).
            InputEvent::Mouse(mouse) => return self.handle_mouse(mouse, tx),
            _ => return EventState::NotConsumed,
        };

        // Full takes over the arrow/page keys for content scroll BEFORE the
        // engine sees them (mirrors FIND). `j`/`k` reach the engine so the list
        // cursor stays reachable under the full preview.
        if self.reader.preview.is_full() {
            match key.code {
                KeyCode::Up => {
                    self.reader.preview.scroll_up();
                    return EventState::Consumed;
                }
                KeyCode::Down => {
                    self.reader.preview.scroll_down();
                    return EventState::Consumed;
                }
                KeyCode::PageUp => {
                    self.scroll_preview_page(true);
                    return EventState::Consumed;
                }
                KeyCode::PageDown => {
                    self.scroll_preview_page(false);
                    return EventState::Consumed;
                }
                _ => {}
            }
        }

        // Right grows and Left shrinks the reveal, from the list (in the filter
        // box they move the cursor). Right stops at Full rather than wrapping;
        // Left at Collapsed is left to the engine so the host still gets it.
        // Alt+Right / Alt+Left do the same from either focus, so one key set
        // works in FIND, semantic search and here.
        let plain_list = self.list.focus() == Focus::List && key.modifiers.is_empty();
        let dir = match key.code {
            KeyCode::Right if plain_list => Some(ExpandDir::Grow),
            KeyCode::Left if plain_list => Some(ExpandDir::Shrink),
            _ => self.expand.dir_of_key(key),
        };
        match dir {
            Some(ExpandDir::Grow) if self.has_sources() => {
                self.step(Step::Grow, tx);
                return EventState::Consumed;
            }
            Some(ExpandDir::Shrink) if !self.reader.preview.is_collapsed() => {
                self.step(Step::Shrink, tx);
                return EventState::Consumed;
            }
            _ => {}
        }

        // Esc ladder: in list focus with the preview revealed, Esc steps the
        // reveal back (Full → Context → Collapsed) and is consumed; from a
        // collapsed list the engine's `Cancel` bubbles so the drawer host
        // returns focus to the thread. (In input focus, Esc first returns to
        // the list — the engine handles that.)
        if key.code == KeyCode::Esc
            && self.list.focus() == Focus::List
            && !self.reader.preview.is_collapsed()
        {
            self.step(Step::Shrink, tx);
            return EventState::Consumed;
        }

        match self.list.handle_key(key) {
            // FollowLink opens; `Ctrl+Y` yanks — the canonical chords, now via
            // the engine's intercept mechanism instead of a hand-rolled
            // pre-check. From any focus / reveal state.
            KeyReaction::Intercepted(_) => {
                self.open_selected(tx);
                EventState::Consumed
            }
            // Enter (with no autocomplete open) cycles the reveal, like `l`. Right and Left step it too (above).
            KeyReaction::Submit => {
                if self.has_sources() {
                    self.step(Step::Toggle, tx);
                }
                EventState::Consumed
            }
            // List-focus verbs: `l`/`h` cycle the reveal, `o` opens, `y` yanks.
            KeyReaction::ListVerb(c) => {
                match c {
                    'l' if self.has_sources() => self.step(Step::Toggle, tx),
                    'h' => self.step(Step::Shrink, tx),
                    'o' => self.open_selected(tx),
                    'y' => self.yank_selected_path(tx),
                    _ => {}
                }
                EventState::Consumed
            }
            // A consumed navigation / filter keystroke: re-anchor the preview on
            // the new selection and refresh its note load (Context sticks across
            // moves, Full collapses — see [`PreviewPane::sync`](crate::components::preview_pane::PreviewPane::sync)).
            KeyReaction::Consumed => {
                self.sync_preview();
                self.ensure_loaded(tx);
                EventState::Consumed
            }
            KeyReaction::Yank(target) => {
                crate::components::yank_row(target, tx);
                EventState::Consumed
            }
            // Esc from a collapsed list bubbles so the host returns focus to the
            // thread.
            KeyReaction::Cancel | KeyReaction::Unhandled => EventState::NotConsumed,
        }
    }

    /// Route a mouse event through the engine (converged with FIND): the wheel
    /// scrolls the open preview's content (inside its region) or the list
    /// (elsewhere in the panel); a click selects a row, a second click on the
    /// selected row cycles the reveal.
    fn handle_mouse(&mut self, mouse: &MouseEvent, tx: &AppTx) -> EventState {
        let was_full = self.reader.preview.is_full();
        self.sync_preview();
        // In Full the list is not rendered (its recorded rect is stale), so only
        // the wheel may reach the engine; a click on the header collapses the
        // reveal, anything else is swallowed.
        if was_full {
            match mouse.kind {
                // The wheel, and a click on the filter input or its
                // autocomplete popup (drawn in every reveal state), go on to
                // the engine.
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {}
                _ if crate::components::clickable::is_left_press(mouse)
                    && (self.list.input_contains(mouse.column, mouse.row)
                        || self.list.popup_contains(mouse.column, mouse.row)) => {}
                // The header's chevron steps back one state, never collapses
                // straight away like the title does.
                _ if let Some(hit) = self.expand.hit_header(&self.reader.preview, mouse) => {
                    self.step(hit.step(), tx);
                    return EventState::Consumed;
                }
                _ => return EventState::Consumed,
            }
        }
        // The row chevron grows the preview. It sits on the selected row, so
        // there is no selection to change; it never opens the note and is
        // checked before the engine turns the press into a row activation.
        if self.expand.hit_row(mouse) {
            self.step(Step::Grow, tx);
            return EventState::Consumed;
        }
        match self.list.handle_mouse(mouse) {
            SearchMouse::ContentScrollUp => {
                self.reader.preview.scroll_up();
                EventState::Consumed
            }
            SearchMouse::ContentScrollDown => {
                self.reader.preview.scroll_down();
                EventState::Consumed
            }
            // A fast double-click opens the source note; a slow click-click
            // steps the preview.
            SearchMouse::DoubleClicked { .. } => {
                self.open_selected(tx);
                EventState::Consumed
            }
            SearchMouse::Activated(_) => {
                self.step(Step::Toggle, tx);
                EventState::Consumed
            }
            // A clicked suggestion edits the filter exactly like a Tab-accept,
            // so it refreshes the preview the same way.
            SearchMouse::Autocomplete { edited: true } => {
                self.sync_preview();
                self.ensure_loaded(tx);
                EventState::Consumed
            }
            SearchMouse::InputFocused | SearchMouse::Autocomplete { edited: false } => {
                EventState::Consumed
            }
            SearchMouse::Selected(_) | SearchMouse::Scrolled | SearchMouse::Context(_) => {
                self.sync_preview();
                self.ensure_loaded(tx);
                EventState::Consumed
            }
            SearchMouse::None => EventState::NotConsumed,
        }
    }

    /// The one path every reveal step takes (keys, verbs, Esc, clicks):
    /// step the selected source's preview, drop every region the last frame
    /// recorded — the list rows, the content view, the chevron — since the
    /// layout changed, and back an open preview with its note.
    fn step(&mut self, step: Step, tx: &AppTx) {
        if self.reader.preview.step(step, self.selected_path()) {
            self.list.set_list_rect(Rect::default());
            self.list.set_content_rect(Rect::default());
            self.expand.clear();
            self.ensure_loaded(tx);
        }
    }

    /// Scroll the Full preview by a page (last render's content viewport, less
    /// a small overlap), `up` toward the top. Single-tick scrolls under the
    /// hood so the anchor-takeover/clamp rules hold.
    fn scroll_preview_page(&mut self, up: bool) {
        let page = self.preview_page.saturating_sub(PAGE_OVERLAP).max(1);
        for _ in 0..page {
            if up {
                self.reader.preview.scroll_up();
            } else {
                self.reader.preview.scroll_down();
            }
        }
    }

    /// The selected source (read from the engine's selected row, so it is
    /// correct even under an active filter).
    fn selected_source(&self) -> Option<&AskSource> {
        self.list.selected_row().map(|r| &r.source)
    }

    /// The selected source's path, for preview anchoring and open/yank.
    fn selected_path(&self) -> Option<VaultPath> {
        self.selected_source().map(|s| s.path.clone())
    }

    /// Re-anchor the preview onto the current selection (Context sticks across
    /// moves, Full collapses — see [`PreviewPane::sync`](crate::components::preview_pane::PreviewPane::sync)).
    fn sync_preview(&mut self) {
        let sel = self.selected_path();
        self.reader.preview.sync(sel);
    }

    /// Ensure the preview is backed by the *selected* source's note (the
    /// interactive path — `open_reader` anchors its directed source itself).
    /// No-op while collapsed or with nothing selected. See
    /// [`NoteReader::ensure`] for the same-source / same-note / other-note
    /// cases.
    fn ensure_loaded(&mut self, tx: &AppTx) {
        if self.reader.preview.is_collapsed() {
            return;
        }
        let Some(source) = self.selected_source() else {
            return;
        };
        let anchor = anchor_of(source);
        self.reader.ensure(anchor, tx);
    }

    /// Open the selected source's note in the editor (plain `o`, or the
    /// FollowLink intercept) — from any reveal state.
    fn open_selected(&self, tx: &AppTx) {
        if let Some(source) = self.selected_source() {
            tx.send(AppMessage::open(source.path.clone())).ok();
        }
    }

    /// Copy the selected source's path to the OS clipboard, reusing the
    /// shared [`crate::logic::clipboard::yank`] seam `ThreadPanel` and the FIND
    /// drawer use.
    fn yank_selected_path(&self, tx: &AppTx) {
        let Some(source) = self.selected_source() else {
            return;
        };
        crate::logic::clipboard::yank(source.path.to_string(), "path copied", tx);
    }

    pub fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, focused: bool) {
        self.list.poll();
        // Keep the preview anchored to the selection every frame (Context sticks
        // across moves; Full collapses on a change) before laying anything out.
        self.sync_preview();
        // The whole panel is wheel-scrollable; the content sub-region is
        // re-recorded (or cleared) by the branch that draws a preview.
        self.list.set_panel_rect(rect);
        self.list.set_content_rect(Rect::default());
        self.reader.preview.clear_header();
        self.expand.clear();

        let block = panel_block("Sources", theme, focused);
        let inner = block.inner(rect);
        f.render_widget(block, rect);

        // No sources at all for this turn: the prompt. The row set is applied
        // synchronously on rebuild, so there is no in-flight load to wait on —
        // an empty list here means the turn genuinely has no sources.
        if self.list.rows().is_empty() {
            let style = Style::default().fg(theme.gray.to_ratatui());
            f.render_widget(
                Paragraph::new("no sources — ask something").style(style),
                inner,
            );
            return;
        }

        // A bordered filter box on top, converged with FIND's query searchbox
        // (query_panel.rs): same `Length(3)` box chrome, same `render_query`
        // call. Always visible — like FIND — rather than only once the user
        // has left list focus, so the `/` filter affordance always reads.
        // `render_query` itself dims the field and hides the cursor outside
        // Input sub-focus (the List-focus work), so no extra styling is
        // needed here beyond the shared border-focus style.
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(0)])
            .split(inner);
        let filter_block = Block::default()
            .title(" filter ")
            .borders(Borders::ALL)
            .border_style(theme.border_style(focused))
            .style(theme.panel_style());
        let filter_inner = filter_block.inner(rows[0]);
        f.render_widget(filter_block, rows[0]);
        self.list.render_query(f, filter_inner, theme, focused);
        let body = rows[1];

        // A zero-match filter: mirror FIND's "No results" (query_panel.rs) so a
        // narrowed-to-nothing filter reads as a result, not a silent blank.
        if self.list.visible_rows().is_empty() {
            let gray = theme.gray.to_ratatui();
            let bg = theme.bg_panel.to_ratatui();
            f.render_widget(
                Paragraph::new("  No results").style(Style::default().fg(gray).bg(bg)),
                body,
            );
            return;
        }

        // Full: the preview takes the whole body, no list visible. The wheel
        // scrolls the content from anywhere in the panel.
        if self.reader.preview.is_full() {
            self.list.set_content_rect(rect);
            self.render_preview(f, body, true, theme);
            return;
        }

        // Context: list on top, half-height preview below, divider between.
        if self.reader.preview.is_context() {
            let max_list = body.height / 2;
            // Rows are two lines each; cap the list at half the panel but shrink
            // for a short (or filtered) list so the preview gets the rest. Use
            // the VISIBLE (filtered) count, like FIND (query_panel.rs), so a
            // narrowing filter shrinks the list pane.
            let visible = self.list.visible_rows().len();
            let list_height = (visible as u16 * 2).min(max_list).max(1);
            let areas = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(list_height),
                    Constraint::Length(1),
                    Constraint::Min(0),
                ])
                .split(body);
            self.list.render(f, areas[0], theme, focused);
            self.list.set_list_rect(areas[0]);
            self.paint_chevron(f, theme);
            let gray = theme.gray.to_ratatui();
            let bg = theme.bg_panel.to_ratatui();
            f.render_widget(
                Paragraph::new("\u{2500}".repeat(areas[1].width as usize))
                    .style(Style::default().fg(gray).bg(bg)),
                areas[1],
            );
            self.render_preview(f, areas[2], false, theme);
            self.list.set_content_rect(areas[2]);
            return;
        }

        // Collapsed: list only.
        self.list.render(f, body, theme, focused);
        self.list.set_list_rect(body);
        self.paint_chevron(f, theme);
    }

    /// The expand chevron ends the selected row, where the list is drawn.
    fn paint_chevron(&mut self, f: &mut Frame, theme: &Theme) {
        let row = self.list.selected_row_rect();
        self.expand.paint(f, row, &self.reader.preview, theme);
    }

    /// Feed the anchored source's loaded note into the preview surface (Context
    /// or Full), or show the load's placeholder.
    fn render_preview(&mut self, f: &mut Frame, area: Rect, full: bool, theme: &Theme) {
        // Record the content viewport for page scrolling: Full spends two rows
        // on the fixed title + divider chrome; Context uses the whole area.
        self.preview_page = area.height.saturating_sub(if full { 2 } else { 0 });

        let (selected, title, filename) = match self.selected_source() {
            Some(s) => (
                Some(s.path.clone()),
                s.display_heading(),
                s.path.to_string(),
            ),
            None => (None, "Source".to_string(), String::new()),
        };
        let mode = if full {
            ReaderMode::Full(PreviewHeader {
                title: &title,
                filename: &filename,
            })
        } else {
            ReaderMode::Context
        };
        self.reader.render(f, area, mode, selected.as_ref(), theme);
    }

    #[cfg(test)]
    pub(crate) async fn settle(&mut self) {
        // The static list is applied synchronously at build, so it is already
        // idle; this is a no-op kept so tests read the same as the FIND drawer.
        self.list.poll_until_idle().await;
    }

    #[cfg(test)]
    pub(crate) fn match_count(&self) -> usize {
        self.list.match_count()
    }
}

/// The reader anchor for `source`: its note and retrieved section.
fn anchor_of(source: &AskSource) -> NoteAnchor {
    NoteAnchor {
        path: source.path.clone(),
        ordinal: source.ordinal,
        heading: source.match_heading().to_string(),
        chunk: source.text.clone(),
    }
}

/// (Re)build a [`SearchList`] over the given per-turn rows, wired the same way
/// on every turn: fuzzy local filter, opening on the list, the `l`/`h`/`o`/`y`
/// verbs, and the FollowLink / `Ctrl+Y` intercepts. The rows are applied
/// synchronously (`build_with_rows` over a [`StaticRowSource`]), so they are
/// live the instant this returns; `redraw` is threaded to the engine but never
/// fired on this path.
fn build_list(
    rows: Vec<SourceRow>,
    intercept: &[KeyCombo],
    yank_combos: &[KeyCombo],
    icons: &Icons,
    redraw: Arc<dyn Fn() + Send + Sync>,
) -> SearchList<SourceRow> {
    SearchList::builder(StaticRowSource, redraw)
        .yank_combos(yank_combos.to_vec())
        .icons(icons.clone())
        .filter(Filter::Fuzzy)
        .opening_focus(Focus::List)
        .intercept(intercept.to_vec())
        .list_verb('l')
        .list_verb('h')
        .list_verb('o')
        .list_verb('y')
        .build_with_rows(rows)
}

/// The similarity as a whole-percent integer (`score` is the server's
/// normalized `0.0..=1.0` similarity — clamped defensively).
fn score_percent(score: f64) -> u32 {
    (score.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// Build the shared [`RichRow`] for a source: the 1-based `rank` as the leading
/// glyph, the journal date and heading kept as distinct spaced elements (never
/// the wire's glued `2026-04-08Afternoon`), the score percentage as dim meta,
/// and the path on the dim filename line.
fn source_row(rank: usize, source: &AskSource, theme: &Theme) -> RichRow {
    let bold = Style::default()
        .fg(theme.fg_bright.to_ratatui())
        .add_modifier(Modifier::BOLD);
    let date_style = Style::default().fg(theme.color_journal_date.to_ratatui());
    let rank_style = Style::default()
        .fg(theme.accent.to_ratatui())
        .add_modifier(Modifier::BOLD);
    // A lint review row names a page the answer only explains: it has no
    // heading, no text and no score. It shows the note's name and no
    // similarity.
    let review = source.heading.is_empty() && source.text.is_empty() && source.score == 0.0;

    let mut row = if review {
        RichRow::new(rank.to_string(), source.path.get_clean_name()).title_style(bold)
    } else if source.heading.is_empty() {
        // A bare-date chunk (empty heading) shows just the date as its title,
        // in the date color, so there is no dangling separator.
        match &source.date {
            Some(date) => RichRow::new(rank.to_string(), date.clone()).title_style(date_style),
            None => RichRow::new(rank.to_string(), String::new()).title_style(bold),
        }
    } else {
        let mut r = RichRow::new(rank.to_string(), source.heading.clone()).title_style(bold);
        if let Some(date) = &source.date {
            r = r.date(date.clone(), Some(date_style));
        }
        r
    };
    row = row
        .glyph_style(rank_style)
        .filename(source.path.to_string());
    if !review {
        row = row.meta(format!("{}%", score_percent(source.score)));
    }
    // The role word sits dim after the path. A row with no role is unchanged.
    match source.role {
        Some(role) => row.tag(role.label()),
        None => row,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::NoteRole;
    use kimun_core::VaultConfig;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyEvent, KeyModifiers};
    use tempfile::TempDir;

    fn source(path: &str, heading: &str, score: f64, text: &str) -> AskSource {
        AskSource {
            path: VaultPath::new(path),
            heading: heading.to_string(),
            date: None,
            score,
            text: text.to_string(),
            ordinal: 0,
            role: None,
        }
    }

    fn dated_source(path: &str, heading: &str, date: &str, score: f64) -> AskSource {
        AskSource {
            path: VaultPath::new(path),
            heading: heading.to_string(),
            date: Some(date.to_string()),
            score,
            text: String::new(),
            ordinal: 0,
            role: None,
        }
    }

    async fn test_vault() -> (TempDir, NoteVault) {
        let dir = TempDir::new().unwrap();
        let vault = NoteVault::new(VaultConfig::new(crate::test_support::sys(dir.path())))
            .await
            .unwrap();
        (dir, vault)
    }

    fn key_bindings() -> KeyBindings {
        crate::settings::AppSettings::default().key_bindings.clone()
    }

    /// A throwaway sender for `set_turn`/`refresh` in tests that do not inspect
    /// the engine's redraw wake (its receiver is dropped, so the redraw send is
    /// a harmless no-op). Tests that assert on the Redraw event use a live
    /// channel instead.
    fn noop_tx() -> AppTx {
        tokio::sync::mpsc::unbounded_channel().0
    }

    /// A panel over a throwaway vault, for tests that never touch the note load.
    /// The backing dir is leaked so the vault stays valid for the test's
    /// lifetime.
    async fn test_panel() -> SourcesPanel {
        let (dir, vault) = test_vault().await;
        std::mem::forget(dir);
        SourcesPanel::new(Arc::new(vault), &key_bindings())
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::CONTROL)
    }

    /// Populate `p` with two sources and drain the engine's initial load so the
    /// rows (and the seeded selection) are live.
    async fn two_source_panel(p: &mut SourcesPanel) {
        p.set_turn(
            1,
            vec![
                source("a.md", "A", 0.9, "alpha body"),
                source("b.md", "B", 0.5, "beta body"),
            ],
            &noop_tx(),
        );
        p.settle().await;
    }

    /// Move the list selection to visible index `i` by driving the engine.
    async fn select_index(p: &mut SourcesPanel, i: usize) {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        for _ in 0..i {
            p.handle_input(&InputEvent::Key(key(KeyCode::Char('j'))), &tx);
        }
    }

    /// The reader anchor for the row on `path` (its heading and chunk), or a
    /// bare one when no row is on it.
    fn test_anchor(p: &SourcesPanel, path: VaultPath, ordinal: usize) -> NoteAnchor {
        p.list
            .rows()
            .iter()
            .map(|r| &r.source)
            .find(|s| s.path == path)
            .map(|s| NoteAnchor {
                ordinal,
                ..anchor_of(s)
            })
            .unwrap_or(NoteAnchor {
                path,
                ordinal,
                heading: String::new(),
                chunk: String::new(),
            })
    }

    fn selected_heading(p: &SourcesPanel) -> Option<String> {
        p.selected_source().map(|s| s.heading.clone())
    }

    /// Heading of the source at rank position `i` (0-based) in the engine's row
    /// set — the panel keeps no parallel sources copy.
    fn nth_heading(p: &SourcesPanel, i: usize) -> Option<String> {
        p.source_at(i).map(|s| s.heading.clone())
    }

    #[test]
    fn score_percent_rounds_and_clamps() {
        assert_eq!(score_percent(0.874), 87);
        assert_eq!(score_percent(1.5), 100);
        assert_eq!(score_percent(-0.2), 0);
    }

    #[test]
    fn dated_source_display_heading_separates_date_and_heading() {
        let s = dated_source("journal/2026-04-08.md", "Afternoon", "2026-04-08", 0.9);
        assert_eq!(s.display_heading(), "2026-04-08 \u{b7} Afternoon");
        assert_eq!(source("n.md", "Ideas", 0.5, "").display_heading(), "Ideas");
    }

    #[tokio::test]
    async fn new_panel_starts_empty_and_collapsed() {
        let p = test_panel().await;
        assert_eq!(p.match_count(), 0);
        assert!(p.reader.preview.is_collapsed());
    }

    #[tokio::test]
    async fn set_turn_populates_and_collapses() {
        let mut p = test_panel().await;
        p.set_turn(1, vec![source("a.md", "A", 0.9, "text a")], &noop_tx());
        p.settle().await;
        assert_eq!(p.turn_id, Some(1));
        assert_eq!(p.match_count(), 1, "the engine mirrors the turn's rows");
        assert!(p.reader.preview.is_collapsed());
    }

    #[tokio::test]
    async fn set_turn_same_id_is_a_noop_and_keeps_selection() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        select_index(&mut p, 1).await;
        assert_eq!(selected_heading(&p).as_deref(), Some("B"));
        p.set_turn(1, vec![source("c.md", "C", 0.1, "text c")], &noop_tx());
        p.settle().await;
        assert_eq!(
            selected_heading(&p).as_deref(),
            Some("B"),
            "selection must survive a same-id set_turn"
        );
        assert_eq!(p.match_count(), 2, "rows must not be replaced");
        assert_eq!(nth_heading(&p, 0).as_deref(), Some("A"));
    }

    #[tokio::test]
    async fn set_turn_new_id_resets_selection_and_collapses() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        select_index(&mut p, 1).await;
        p.reader.preview.toggle(Some(VaultPath::new("a.md")));
        p.set_turn(2, vec![source("c.md", "C", 0.1, "text c")], &noop_tx());
        p.settle().await;
        assert_eq!(selected_heading(&p).as_deref(), Some("C"));
        assert_eq!(p.match_count(), 1);
        assert!(p.reader.preview.is_collapsed());
    }

    #[tokio::test]
    async fn focus_source_points_selection_by_ordinal_through_the_engine() {
        let mut p = test_panel().await;
        let mut a = source("a.md", "A", 0.9, "a");
        a.ordinal = 3;
        let mut b = source("b.md", "B", 0.5, "b");
        b.ordinal = 7;
        p.set_turn(1, vec![a, b], &noop_tx());
        p.settle().await;
        p.reader.preview.toggle(Some(VaultPath::new("a.md")));
        p.focus_source(7);
        assert_eq!(
            p.selected_source().map(|s| s.ordinal),
            Some(7),
            "resolved ordinal 7 to its row through the engine, not ordinal-1"
        );
        assert_eq!(selected_heading(&p).as_deref(), Some("B"));
        assert!(p.reader.preview.is_collapsed());
        // An unknown ordinal is ignored.
        p.focus_source(99);
        assert_eq!(p.selected_source().map(|s| s.ordinal), Some(7));
    }

    /// `refresh` (the answer-completion path) applies the turn's rows
    /// synchronously — they are present the instant it returns, with ZERO prior
    /// interaction and no `poll`/`settle`. There is no async row load to wait
    /// on, so the drawer paints the freshly-ranked sources on the next frame
    /// without needing a Redraw wake.
    #[tokio::test]
    async fn refresh_applies_rows_synchronously_no_redraw_needed() {
        let mut p = test_panel().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        p.refresh(1, vec![source("a.md", "A", 0.9, "alpha body")], &tx);
        // No poll, no settle: the rows are live now.
        assert_eq!(
            p.match_count(),
            1,
            "refresh's rows are applied synchronously"
        );
        assert!(!p.list.is_loading(), "no async load is in flight");
        assert_eq!(nth_heading(&p, 0).as_deref(), Some("A"));
        // The synchronous path never fires the engine's redraw callback — the
        // render loop repaints on its own; no Redraw event is required.
        let mut redraws = 0;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, AppMessage::Redraw) {
                redraws += 1;
            }
        }
        assert_eq!(redraws, 0, "no Redraw wake is needed for the sync row set");
    }

    /// A cross-turn citation click runs `set_turn` (rebuild) then `focus_source`
    /// in the SAME tick. Because the rows are applied synchronously, the ordinal
    /// jump lands immediately — no deferral, no `settle` needed.
    #[tokio::test]
    async fn cross_turn_focus_source_applies_immediately() {
        let mut p = test_panel().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut a = source("a.md", "A", 0.9, "a");
        a.ordinal = 3;
        let mut b = source("b.md", "B", 0.5, "b");
        b.ordinal = 7;
        // New turn + citation focus in the same tick: rows are present now.
        p.set_turn(2, vec![a, b], &tx);
        p.focus_source(7);
        assert_eq!(
            p.selected_source().map(|s| s.ordinal),
            Some(7),
            "citation focus applied in the same tick as set_turn"
        );
        assert_eq!(selected_heading(&p).as_deref(), Some("B"));
    }

    /// Leader `a o` shape: `set_turn(new id)` then `open_reader(0)` in the SAME
    /// tick. The rows are synchronous, so the preview opens on the requested
    /// source on the FIRST press (the pre-fix bug needed two presses because the
    /// rows had not landed when `open_reader` read `source_at(0)`).
    #[tokio::test]
    async fn set_turn_then_open_reader_same_tick_opens_first_press() {
        let (_dir, vault) = test_vault().await;
        vault
            .create_note(&VaultPath::new("a.md"), "# ha\nalpha text\n")
            .await
            .unwrap();
        let mut p = SourcesPanel::new(Arc::new(vault), &key_bindings());
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        // Fresh turn + open the top source in the same tick — no settle between.
        p.set_turn(9, vec![source("a.md", "ha", 0.9, "alpha text")], &tx);
        p.open_reader(0, &tx);
        assert!(
            p.reader.preview.is_context(),
            "open_reader opens the preview on the first press"
        );
        assert_eq!(
            selected_heading(&p).as_deref(),
            Some("ha"),
            "the requested source is selected"
        );
        assert_eq!(
            p.reader.anchor().map(|a| a.path.clone()),
            Some(VaultPath::new("a.md")),
            "the note load is anchored to the opened source"
        );
    }

    // ── New filter input (in-memory, heading/path text) ───────────────────

    #[tokio::test]
    async fn filter_input_narrows_sources_by_heading_or_path_text() {
        let mut p = test_panel().await;
        p.set_turn(
            1,
            vec![
                source("alpha.md", "Alpha section", 0.9, "a"),
                source("beta.md", "Beta section", 0.5, "b"),
                source("gamma.md", "Gamma section", 0.3, "g"),
            ],
            &noop_tx(),
        );
        p.settle().await;
        assert_eq!(p.match_count(), 3, "no filter shows every source");
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        // `i` reveals the filter input; typing filters by heading text.
        assert_eq!(p.list.focus(), Focus::List);
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('i'))), &tx);
        assert_eq!(p.list.focus(), Focus::Input, "`i` reveals the filter input");
        for c in ['B', 'e', 't', 'a'] {
            p.handle_input(&InputEvent::Key(key(KeyCode::Char(c))), &tx);
        }
        p.settle().await;
        assert_eq!(p.match_count(), 1, "typed filter narrows to the match");
        assert_eq!(selected_heading(&p).as_deref(), Some("Beta section"));
    }

    #[tokio::test]
    async fn slash_also_reveals_the_filter_and_matches_path_text() {
        let mut p = test_panel().await;
        p.set_turn(
            1,
            vec![
                source("notes/alpha.md", "One", 0.9, "a"),
                source("journal/beta.md", "Two", 0.5, "b"),
            ],
            &noop_tx(),
        );
        p.settle().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('/'))), &tx);
        assert_eq!(p.list.focus(), Focus::Input, "`/` reveals the filter input");
        for c in ['j', 'o', 'u', 'r'] {
            p.handle_input(&InputEvent::Key(key(KeyCode::Char(c))), &tx);
        }
        p.settle().await;
        assert_eq!(p.match_count(), 1, "path text filters too");
        assert_eq!(selected_heading(&p).as_deref(), Some("Two"));
    }

    // ── Reveal cycle (Enter / l / h) ──────────────────────────────────────

    #[tokio::test]
    async fn enter_and_l_cycle_forward_h_cycles_back() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        assert!(p.reader.preview.is_collapsed());

        p.handle_input(&InputEvent::Key(key(KeyCode::Enter)), &tx);
        assert!(p.reader.preview.is_context(), "Enter: Collapsed -> Context");
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('l'))), &tx);
        assert!(p.reader.preview.is_full(), "l: Context -> Full");
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('l'))), &tx);
        assert!(
            p.reader.preview.is_collapsed(),
            "l: Full -> Collapsed (wraps)"
        );

        // Back cycle with h stops at Collapsed.
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('l'))), &tx); // -> Context
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('l'))), &tx); // -> Full
        assert!(p.reader.preview.is_full());
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('h'))), &tx);
        assert!(p.reader.preview.is_context(), "h: Full -> Context");
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('h'))), &tx);
        assert!(p.reader.preview.is_collapsed(), "h: Context -> Collapsed");
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('h'))), &tx);
        assert!(
            p.reader.preview.is_collapsed(),
            "h at Collapsed stays Collapsed"
        );
    }

    #[tokio::test]
    async fn esc_steps_back_then_bubbles_to_thread() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        p.reader.preview.toggle(Some(VaultPath::new("a.md"))); // Context

        let st = p.handle_input(&InputEvent::Key(key(KeyCode::Esc)), &tx);
        assert_eq!(st, EventState::Consumed);
        assert!(
            p.reader.preview.is_collapsed(),
            "Esc steps back one reveal state"
        );

        // From Collapsed (list focus), Esc bubbles so the host returns focus to
        // the thread.
        let st = p.handle_input(&InputEvent::Key(key(KeyCode::Esc)), &tx);
        assert_eq!(
            st,
            EventState::NotConsumed,
            "Collapsed Esc -> back to thread"
        );
    }

    #[tokio::test]
    async fn jk_moves_selection_within_bounds() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        p.handle_input(&InputEvent::Key(key(KeyCode::Char('j'))), &tx);
        assert_eq!(selected_heading(&p).as_deref(), Some("B"));
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('j'))), &tx);
        assert_eq!(
            selected_heading(&p).as_deref(),
            Some("B"),
            "clamped at the last row"
        );
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('k'))), &tx);
        assert_eq!(selected_heading(&p).as_deref(), Some("A"));
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('k'))), &tx);
        assert_eq!(
            selected_heading(&p).as_deref(),
            Some("A"),
            "clamped at the first row"
        );
    }

    // ── Open (o / FollowLink) — from any reveal state ─────────────────────

    async fn assert_opens_selected(setup: impl Fn(&mut SourcesPanel), open: KeyEvent) {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        select_index(&mut p, 1).await;
        setup(&mut p);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let st = p.handle_input(&InputEvent::Key(open), &tx);
        assert_eq!(st, EventState::Consumed);
        let mut opened = None;
        while let Ok(ev) = rx.try_recv() {
            if let AppMessage::OpenPath { path, .. } = ev {
                opened = Some(path);
            }
        }
        assert_eq!(
            opened,
            Some(VaultPath::new("b.md")),
            "opened the selected source"
        );
    }

    /// A fast double-click on a source opens it, like `o`.
    #[tokio::test]
    async fn double_click_on_a_source_opens_it() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let theme = crate::settings::themes::Theme::default();
        let mut t = Terminal::new(TestBackend::new(40, 20)).unwrap();
        t.draw(|f| p.render(f, f.area(), &theme, true)).unwrap();
        let (x, y) =
            crate::test_support::find_text(t.backend().buffer(), "b.md").expect("b.md row drawn");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let press = crate::test_support::mouse_down_at(x, y);
        p.handle_input(&press, &tx);
        p.handle_input(&press, &tx);
        let opened = crate::test_support::drain(&mut rx)
            .into_iter()
            .find_map(|e| match e {
                AppMessage::OpenPath { path, .. } => Some(path),
                _ => None,
            });
        assert_eq!(opened, Some(VaultPath::new("b.md")));
    }

    #[tokio::test]
    async fn o_opens_selected_from_every_reveal_state() {
        // Collapsed, Context, Full — `o` opens the selected source each time.
        assert_opens_selected(|_p| {}, key(KeyCode::Char('o'))).await;
        assert_opens_selected(
            |p| p.reader.preview.toggle(Some(VaultPath::new("b.md"))),
            key(KeyCode::Char('o')),
        )
        .await;
        assert_opens_selected(
            |p| {
                p.reader.preview.toggle(Some(VaultPath::new("b.md")));
                p.reader.preview.toggle(Some(VaultPath::new("b.md")));
            },
            key(KeyCode::Char('o')),
        )
        .await;
    }

    #[tokio::test]
    async fn followlink_ctrl_u_opens_selected() {
        assert_opens_selected(|_p| {}, ctrl(KeyCode::Char('u'))).await;
        // Also from Full.
        assert_opens_selected(
            |p| {
                p.reader.preview.toggle(Some(VaultPath::new("b.md")));
                p.reader.preview.toggle(Some(VaultPath::new("b.md")));
            },
            ctrl(KeyCode::Char('u')),
        )
        .await;
    }

    // ── Yank (y / Ctrl+Y) ─────────────────────────────────────────────────

    async fn assert_yanks(k: KeyEvent) {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let st = p.handle_input(&InputEvent::Key(k), &tx);
        assert_eq!(st, EventState::Consumed);
        let mut flashed = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, AppMessage::FlashMessage(_)) {
                flashed = true;
            }
        }
        assert!(
            flashed,
            "yank emits a flash message (ok or clipboard error)"
        );
    }

    #[tokio::test]
    async fn plain_y_and_ctrl_y_both_yank() {
        assert_yanks(key(KeyCode::Char('y'))).await;
        assert_yanks(ctrl(KeyCode::Char('y'))).await;
    }

    // ── Async note load + stale-drop ──────────────────────────────────────

    #[tokio::test]
    async fn reader_note_for_the_wrong_path_is_dropped() {
        let mut p = test_panel().await;
        p.set_turn(1, vec![source("a.md", "A", 0.9, "alpha body")], &noop_tx());
        p.reader
            .set_loading(test_anchor(&p, VaultPath::new("a.md"), 0));
        p.handle_data(AskData::ReaderNote {
            path: VaultPath::new("other.md"),
            text: Some("nope".to_string()),
        });
        assert!(
            p.reader.is_loading(),
            "wrong-path ReaderNote must be dropped, not accepted"
        );
    }

    #[tokio::test]
    async fn reader_note_for_the_right_path_loads_and_highlights() {
        let mut p = test_panel().await;
        p.set_turn(1, vec![source("a.md", "b", 0.9, "beta body")], &noop_tx());
        p.settle().await;
        p.reader
            .set_loading(test_anchor(&p, VaultPath::new("a.md"), 0));
        p.handle_data(AskData::ReaderNote {
            path: VaultPath::new("a.md"),
            text: Some("# a\nalpha body\n# b\nbeta body\n".to_string()),
        });
        let text = p.reader.text().expect("expected Loaded");
        let r = p.reader.highlight().expect("chunk resolves");
        assert_eq!(&text[r], "beta body");
    }

    #[tokio::test]
    async fn reader_note_load_failure_is_recorded() {
        let mut p = test_panel().await;
        p.set_turn(1, vec![source("a.md", "A", 0.9, "alpha body")], &noop_tx());
        p.reader
            .set_loading(test_anchor(&p, VaultPath::new("a.md"), 0));
        p.handle_data(AskData::ReaderNote {
            path: VaultPath::new("a.md"),
            text: None,
        });
        assert!(p.reader.is_failed());
    }

    #[tokio::test]
    async fn handle_data_ignores_answer_ready() {
        let mut p = test_panel().await;
        p.set_turn(1, vec![source("a.md", "A", 0.9, "alpha body")], &noop_tx());
        p.reader
            .set_loading(test_anchor(&p, VaultPath::new("a.md"), 0));
        p.handle_data(AskData::AnswerReady {
            turn_id: 1,
            result: Ok(("x".into(), vec![])),
            actions: None,
            review: Vec::new(),
        });
        assert!(p.reader.is_loading());
    }

    #[tokio::test]
    async fn open_reader_opens_preview_and_round_trips_a_real_vault() {
        let (_dir, vault) = test_vault().await;
        let path = VaultPath::new("note.md");
        vault.create_note(&path, "# h\nbody text\n").await.unwrap();

        let mut p = SourcesPanel::new(Arc::new(vault), &key_bindings());
        p.set_turn(
            1,
            vec![source("note.md", "h", 0.9, "body text")],
            &noop_tx(),
        );
        p.settle().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        p.open_reader(0, &tx);
        assert!(
            p.reader.preview.is_context(),
            "open_reader opens the Context preview"
        );

        let event = rx.recv().await.expect("open_reader spawns a ReaderNote");
        let AppMessage::Ask(data) = event else {
            panic!("expected an Ask event");
        };
        p.handle_data(data);
        assert_eq!(p.reader.text(), Some("# h\nbody text\n"));
    }

    #[tokio::test]
    async fn navigating_in_context_reloads_for_the_new_source() {
        let (_dir, vault) = test_vault().await;
        std::mem::forget(_dir);
        let mut p = SourcesPanel::new(Arc::new(vault), &key_bindings());
        two_source_panel(&mut p).await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        p.reader.preview.toggle(Some(VaultPath::new("a.md"))); // Context
        p.ensure_loaded(&tx);
        assert_eq!(p.reader.anchor().unwrap().path, VaultPath::new("a.md"));
        // Move down while the preview is open: the load re-keys to b.md, so a
        // late a.md ReaderNote would now be dropped.
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('j'))), &tx);
        assert_eq!(p.reader.anchor().unwrap().path, VaultPath::new("b.md"));
    }

    // ── Rendering ─────────────────────────────────────────────────────────

    fn buffer_text(p: &mut SourcesPanel, w: u16, h: u16) -> String {
        let theme = Theme::default();
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| {
            let area = f.area();
            p.render(f, area, &theme, true);
        })
        .unwrap();
        let buf = term.backend().buffer().clone();
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[tokio::test]
    async fn row_render_carries_rank_and_score() {
        let mut p = test_panel().await;
        p.set_turn(
            1,
            vec![
                dated_source("journal/2026-04-08.md", "Afternoon", "2026-04-08", 0.9),
                source("b.md", "Beta section", 0.42, "beta body"),
            ],
            &noop_tx(),
        );
        p.settle().await;
        // Height grown to fit the always-visible filter box (Length(3)) above
        // the list plus both two-line rows.
        let text = buffer_text(&mut p, 60, 11);
        assert!(text.contains("1 "), "rank 1 leads the first row: {text}");
        assert!(text.contains("2 "), "rank 2 leads the second row: {text}");
        assert!(text.contains("90%"), "score percent shown: {text}");
        assert!(text.contains("42%"), "second score shown: {text}");
        assert!(text.contains("2026-04-08"), "date kept: {text}");
        assert!(
            text.contains('\u{b7}'),
            "date \u{b7} heading separation: {text}"
        );
        assert!(text.contains("Afternoon"), "heading kept: {text}");
    }

    /// Render one Sources row into a buffer, cells and styles both.
    fn row_buffer(item: ListItem<'static>) -> ratatui::buffer::Buffer {
        let mut term = Terminal::new(TestBackend::new(50, 2)).unwrap();
        term.draw(|f| f.render_widget(ratatui::widgets::List::new(vec![item]), f.area()))
            .unwrap();
        term.backend().buffer().clone()
    }

    /// The row as it was drawn before roles: the reference a row with no role
    /// must still match.
    fn row_before_roles(rank: usize, source: &AskSource, theme: &Theme) -> ListItem<'static> {
        let bold = Style::default()
            .fg(theme.fg_bright.to_ratatui())
            .add_modifier(Modifier::BOLD);
        let date_style = Style::default().fg(theme.color_journal_date.to_ratatui());
        let rank_style = Style::default()
            .fg(theme.accent.to_ratatui())
            .add_modifier(Modifier::BOLD);
        let mut row = RichRow::new(rank.to_string(), source.heading.clone()).title_style(bold);
        if let Some(date) = &source.date {
            row = row.date(date.clone(), Some(date_style));
        }
        row.glyph_style(rank_style)
            .meta(format!("{}%", score_percent(source.score)))
            .filename(source.path.to_string())
            .into_list_item(theme)
    }

    fn with_role(mut source: AskSource, role: NoteRole) -> AskSource {
        source.role = Some(role);
        source
    }

    #[test]
    fn a_row_with_no_role_is_unchanged() {
        let theme = Theme::default();
        for source in [
            source("b.md", "Beta section", 0.42, "beta body"),
            dated_source("journal/2026-04-08.md", "Afternoon", "2026-04-08", 0.9),
        ] {
            assert_eq!(
                row_buffer(source_row(2, &source, &theme).into_list_item(&theme)),
                row_buffer(row_before_roles(2, &source, &theme)),
                "{source:?}"
            );
        }
    }

    /// A lint review row (a page the answer only names: no heading, no text,
    /// no score) shows the note's name as its title and no similarity.
    #[test]
    fn a_review_row_shows_the_note_name_and_no_score() {
        let theme = Theme::default();
        let review = source("wiki/honey-bees.md", "", 0.0, "");
        let buf = row_buffer(source_row(3, &review, &theme).into_list_item(&theme));
        let title: String = (0..buf.area.width).map(|x| buf[(x, 0)].symbol()).collect();
        assert!(title.contains("honey-bees"), "{title}");
        assert!(!title.contains('%'), "{title}");
        // A real source with an empty heading keeps its score.
        let real = source("wiki/bees.md", "", 0.42, "body");
        let buf = row_buffer(source_row(1, &real, &theme).into_list_item(&theme));
        let title: String = (0..buf.area.width).map(|x| buf[(x, 0)].symbol()).collect();
        assert!(title.contains("42%"), "{title}");
    }

    /// A review row opens like any source, with `o` and a double-click.
    #[tokio::test]
    async fn a_review_row_opens_with_o_and_a_double_click() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut p = test_panel().await;
        p.set_turn(1, vec![source("wiki/honey.md", "", 0.0, "")], &noop_tx());
        p.settle().await;
        let opened = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>| {
            crate::test_support::drain(rx)
                .into_iter()
                .find_map(|e| match e {
                    AppMessage::OpenPath { path, .. } => Some(path),
                    _ => None,
                })
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('o'))), &tx);
        assert_eq!(opened(&mut rx), Some(VaultPath::new("wiki/honey.md")));
        let theme = crate::settings::themes::Theme::default();
        let mut t = Terminal::new(TestBackend::new(40, 20)).unwrap();
        t.draw(|f| p.render(f, f.area(), &theme, true)).unwrap();
        let (x, y) = crate::test_support::find_text(t.backend().buffer(), "honey")
            .expect("the review row is drawn");
        let press = crate::test_support::mouse_down_at(x, y);
        p.handle_input(&press, &tx);
        p.handle_input(&press, &tx);
        assert_eq!(opened(&mut rx), Some(VaultPath::new("wiki/honey.md")));
    }

    #[test]
    fn a_row_shows_the_word_of_its_role_dim_after_the_path() {
        let theme = Theme::default();
        for (role, word) in [(NoteRole::WikiPage, "Wiki"), (NoteRole::Source, "Source")] {
            let marked = with_role(source("kb/bees.md", "Bees", 0.42, "x"), role);
            let buf = row_buffer(source_row(1, &marked, &theme).into_list_item(&theme));
            let (x, y) = crate::test_support::find_text(&buf, word).expect("the word is drawn");
            let (path_x, path_y) =
                crate::test_support::find_text(&buf, "kb/bees.md").expect("the path is drawn");
            assert_eq!(y, path_y, "{word} sits on the path line");
            assert!(x > path_x, "{word} comes after the path");
            let cell = &buf[(x, y)];
            assert_eq!(cell.fg, theme.gray.to_ratatui(), "{word} is dim");
            assert!(
                !cell.modifier.contains(Modifier::UNDERLINED),
                "{word} has no underline"
            );
            // The title line and its score are the same as with no role.
            let plain = row_buffer(
                source_row(1, &source("kb/bees.md", "Bees", 0.42, "x"), &theme)
                    .into_list_item(&theme),
            );
            for col in 0..buf.area.width {
                assert_eq!(buf[(col, 0)], plain[(col, 0)], "{word}: title line kept");
            }
        }
    }

    #[tokio::test]
    async fn the_panel_shows_the_role_words() {
        let mut p = test_panel().await;
        p.set_turn(
            1,
            vec![
                with_role(source("wiki/bees.md", "Bees", 0.9, "x"), NoteRole::WikiPage),
                with_role(
                    source("sources/article.md", "Article", 0.5, "x"),
                    NoteRole::Source,
                ),
                source("inbox/idea.md", "Idea", 0.4, "x"),
            ],
            &noop_tx(),
        );
        p.settle().await;
        let text = buffer_text(&mut p, 60, 12);
        let line_of = |needle: &str| {
            text.lines()
                .find(|l| l.contains(needle))
                .unwrap_or_else(|| panic!("{needle} drawn: {text}"))
                .to_string()
        };
        assert!(line_of("wiki/bees.md").contains("Wiki"), "{text}");
        assert!(line_of("sources/article.md").contains("Source"), "{text}");
        let idea = line_of("inbox/idea.md");
        assert!(!idea.contains("Wiki") && !idea.contains("Source"), "{text}");
    }

    /// Converged with FIND (query_panel.rs): the filter field is a bordered
    /// box titled "filter", always visible — even before the user leaves list
    /// focus for the input — not a bare text line that only appears once `/`
    /// or `i` is pressed.
    #[tokio::test]
    async fn filter_box_is_bordered_and_always_visible() {
        let mut p = test_panel().await;
        p.set_turn(
            1,
            vec![source("a.md", "Alpha", 0.9, "alpha body")],
            &noop_tx(),
        );
        p.settle().await;

        // Sources opens on the list (CONTEXT.md "List focus"), but the filter
        // box must already be on screen — the pre-convergence behavior only
        // rendered it once focus moved to Input.
        assert_eq!(p.list.focus(), Focus::List, "Sources opens on the list");
        let text = buffer_text(&mut p, 40, 10);
        assert!(
            text.contains("filter"),
            "filter box shows in list focus, before `/`/`i`: {text}"
        );
        assert!(
            text.contains('\u{250c}') || text.contains('\u{2500}'),
            "filter field is boxed (bordered), not a bare line: {text}"
        );

        // Same boxed chrome once the user reveals the input — no layout
        // change, just the (already-existing) focused/unfocused input style.
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('/'))), &noop_tx());
        assert_eq!(p.list.focus(), Focus::Input);
        let text = buffer_text(&mut p, 40, 10);
        assert!(
            text.contains("filter"),
            "filter box stays visible in input focus: {text}"
        );
    }

    /// F3: a filter that matches nothing must render FIND's "No results"
    /// message, not a silent blank — the row set is non-empty, only the visible
    /// (filtered) set is empty.
    #[tokio::test]
    async fn zero_match_filter_shows_no_results() {
        let mut p = test_panel().await;
        p.set_turn(1, vec![source("a.md", "Alpha", 0.9, "body")], &noop_tx());
        p.settle().await;
        p.list.set_query("zzznomatch");
        assert_eq!(p.list.visible_rows().len(), 0, "filter narrows to nothing");
        let text = buffer_text(&mut p, 40, 10);
        assert!(
            text.contains("No results"),
            "zero-match filter shows the No results message: {text}"
        );
    }

    /// F2: the Context list pane is sized by the VISIBLE (filtered) count, so a
    /// narrowing filter shrinks the list and the preview gets the reclaimed
    /// space (more of the note is shown).
    #[tokio::test]
    async fn context_list_pane_shrinks_when_filter_narrows() {
        let mut p = test_panel().await;
        let srcs: Vec<_> = (0..10)
            .map(|i| source(&format!("n{i}.md"), &format!("Alpha{i}"), 0.9, "body"))
            .collect();
        p.set_turn(1, srcs, &noop_tx());
        p.settle().await;
        // Open Context on the first source with a long note and NO highlight, so
        // the preview renders from the top and a taller pane shows more lines.
        p.reader.preview.toggle(Some(VaultPath::new("n0.md")));
        let mut text = String::new();
        for i in 0..40 {
            text.push_str(&format!("noteline{i}\n"));
        }
        p.reader.set_loaded(VaultPath::new("n0.md"), text, None);
        let count_lines = |p: &mut SourcesPanel| buffer_text(p, 40, 20).matches("noteline").count();
        let before = count_lines(&mut p);
        // Narrow to a single source: the list pane shrinks, the preview grows.
        p.list.set_query("Alpha0");
        assert_eq!(p.list.visible_rows().len(), 1, "filter narrows to one");
        // The loaded note stays the selected one: a preview never paints
        // another note's text.
        assert_eq!(p.selected_path(), Some(VaultPath::new("n0.md")));
        let after = count_lines(&mut p);
        assert!(
            after > before,
            "preview gained the space the shrunken list gave up: before={before} after={after}"
        );
    }

    #[tokio::test]
    async fn render_does_not_panic_across_states_and_sizes() {
        let mut p = test_panel().await;
        buffer_text(&mut p, 40, 10); // empty list

        p.set_turn(
            1,
            vec![
                dated_source("journal/2026-04-08.md", "Afternoon", "2026-04-08", 0.9),
                source("b.md", "Beta section", 0.4, "beta body"),
            ],
            &noop_tx(),
        );
        p.settle().await;
        buffer_text(&mut p, 40, 10); // collapsed list
        select_index(&mut p, 1).await;
        buffer_text(&mut p, 40, 3); // tiny viewport

        // Context with a loaded note.
        p.reader.preview.toggle(Some(VaultPath::new("b.md")));
        p.reader.set_loaded(
            VaultPath::new("b.md"),
            "# Beta\nbeta body\nmore\n".to_string(),
            Some(7..16),
        );
        buffer_text(&mut p, 40, 12); // context + preview
        p.reader.preview.toggle(Some(VaultPath::new("b.md"))); // -> Full
        buffer_text(&mut p, 40, 12); // full preview

        // Loading / Failed placeholders.
        p.reader
            .set_loading(test_anchor(&p, VaultPath::new("b.md"), 0));
        buffer_text(&mut p, 40, 12);
        p.reader.set_failed(VaultPath::new("b.md"));
        buffer_text(&mut p, 40, 12);

        buffer_text(&mut p, 3, 3); // degenerate
        buffer_text(&mut p, 0, 0); // zero rect
    }

    #[tokio::test]
    async fn full_preview_anchors_scroll_to_the_highlighted_section() {
        let mut p = test_panel().await;
        p.set_turn(1, vec![source("a.md", "b", 0.9, "beta body")], &noop_tx());
        p.settle().await;
        // Open to Full and load a note where the section is several lines down.
        p.reader.preview.toggle(Some(VaultPath::new("a.md"))); // Context
        p.reader.preview.toggle(Some(VaultPath::new("a.md"))); // Full
        // Section is deep enough that anchoring scrolls past the top (the "two
        // lines of context above the section" rule needs room above it).
        let mut body = String::new();
        for i in 0..8 {
            body.push_str(&format!("line{i}\n"));
        }
        body.push_str("beta body\n");
        for i in 0..8 {
            body.push_str(&format!("tail{i}\n"));
        }
        let start = body.find("beta body").unwrap();
        p.reader.set_loaded(
            VaultPath::new("a.md"),
            body,
            Some(start..start + "beta body".len()),
        );
        // Full mode: title(1) + divider(1) + content; a short content viewport so
        // the section (line 2) is scrollable into view.
        buffer_text(&mut p, 40, 6);
        assert!(
            p.reader.preview.scroll_offset() > 0,
            "preview anchored the scroll to the section, offset={}",
            p.reader.preview.scroll_offset()
        );
    }

    // ── Full-preview content scroll (F1) ──────────────────────────────────

    #[tokio::test]
    async fn full_down_scrolls_content_not_the_list() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        p.reader.preview.toggle(Some(VaultPath::new("a.md"))); // Context
        p.reader.preview.toggle(Some(VaultPath::new("a.md"))); // Full
        // A note taller than the viewport with the section at the very top, so
        // the anchor sits at offset 0 with room to scroll down.
        let mut body = String::from("alpha body\n");
        for i in 0..20 {
            body.push_str(&format!("line{i}\n"));
        }
        p.reader
            .set_loaded(VaultPath::new("a.md"), body, Some(0.."alpha body".len()));
        buffer_text(&mut p, 40, 6); // render sets max; anchor at the top
        assert_eq!(p.reader.preview.scroll_offset(), 0);
        // Down scrolls the preview content; the list selection stays put.
        p.handle_input(&InputEvent::Key(key(KeyCode::Down)), &tx);
        assert_eq!(
            selected_heading(&p).as_deref(),
            Some("A"),
            "Down in Full scrolls content, not the list"
        );
        assert!(
            p.reader.preview.scroll_offset() > 0,
            "Full + Down scrolled the content, offset={}",
            p.reader.preview.scroll_offset()
        );
    }

    #[tokio::test]
    async fn full_j_still_moves_the_list_selection() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        p.reader.preview.toggle(Some(VaultPath::new("a.md"))); // Context
        p.reader.preview.toggle(Some(VaultPath::new("a.md"))); // Full
        assert!(p.reader.preview.is_full());
        // `j` is left for list navigation even under the full preview.
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('j'))), &tx);
        assert_eq!(
            selected_heading(&p).as_deref(),
            Some("B"),
            "j moves the list selection in Full"
        );
    }

    #[tokio::test]
    async fn wheel_scrolls_the_open_preview_and_is_ignored_when_collapsed() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        // Collapsed with no list rect recorded yet: the wheel misses everything
        // and is left unconsumed for the host.
        let wheel = |kind| {
            InputEvent::Mouse(MouseEvent {
                kind,
                column: 0,
                row: 0,
                modifiers: KeyModifiers::NONE,
            })
        };
        assert_eq!(
            p.handle_input(&wheel(MouseEventKind::ScrollDown), &tx),
            EventState::NotConsumed,
            "collapsed preview with no recorded rect does not eat the wheel"
        );
        // Open to Full with scrollable content.
        p.reader.preview.toggle(Some(VaultPath::new("a.md")));
        p.reader.preview.toggle(Some(VaultPath::new("a.md")));
        let mut body = String::from("alpha body\n");
        for i in 0..20 {
            body.push_str(&format!("line{i}\n"));
        }
        p.reader
            .set_loaded(VaultPath::new("a.md"), body, Some(0.."alpha body".len()));
        buffer_text(&mut p, 40, 6);
        assert_eq!(
            p.handle_input(&wheel(MouseEventKind::ScrollDown), &tx),
            EventState::Consumed,
            "open preview consumes the wheel"
        );
        assert!(
            p.reader.preview.scroll_offset() > 0,
            "wheel scrolled the content"
        );
    }

    // ── Same-note, different-section re-anchor (F2) ───────────────────────

    #[tokio::test]
    async fn same_note_different_heading_recomputes_highlight_without_reload() {
        let (_dir, vault) = test_vault().await;
        std::mem::forget(_dir);
        let mut p = SourcesPanel::new(Arc::new(vault), &key_bindings());
        // Two sources in the SAME note, different sections (distinct ordinals).
        let mut s0 = source("doc.md", "Alpha", 0.9, "alpha body");
        s0.ordinal = 1;
        let mut s1 = source("doc.md", "Beta", 0.8, "beta body");
        s1.ordinal = 2;
        p.set_turn(1, vec![s0, s1], &noop_tx());
        p.settle().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        p.reader.preview.toggle(Some(VaultPath::new("doc.md"))); // Context
        p.ensure_loaded(&tx); // spawns a load for doc.md, ordinal 1
        // Deliver the note text (simulating the load landing).
        let note = "# Alpha\nalpha body\n# Beta\nbeta body\n".to_string();
        p.handle_data(AskData::ReaderNote {
            path: VaultPath::new("doc.md"),
            text: Some(note),
        });
        let first = p.reader.highlight().expect("section resolves");
        assert_eq!(
            &p.reader.text().expect("expected Loaded")[first.clone()],
            "alpha body"
        );
        // Move to the second source (same note): the highlight re-resolves to
        // the new section and the loaded note is REUSED (no drop to Loading).
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('j'))), &tx);
        let text = p
            .reader
            .text()
            .expect("must reuse the loaded note, not reload");
        let r = p.reader.highlight().expect("re-resolved");
        assert_eq!(&text[r.clone()], "beta body");
        assert_ne!(r, first, "highlight moved to the new section");
        assert_eq!(
            p.reader.anchor().unwrap().ordinal,
            2,
            "re-keyed to the new source"
        );
    }

    // ── open_reader keeps the reveal (F5) ─────────────────────────────────

    #[tokio::test]
    async fn open_reader_stays_full_and_re_points_to_the_source() {
        let (_dir, vault) = test_vault().await;
        vault
            .create_note(&VaultPath::new("a.md"), "# ha\nalpha text\n")
            .await
            .unwrap();
        vault
            .create_note(&VaultPath::new("b.md"), "# hb\nbeta text\n")
            .await
            .unwrap();
        let mut p = SourcesPanel::new(Arc::new(vault), &key_bindings());
        let mut s0 = source("a.md", "ha", 0.9, "alpha text");
        s0.ordinal = 1;
        let mut s1 = source("b.md", "hb", 0.8, "beta text");
        s1.ordinal = 2;
        p.set_turn(1, vec![s0, s1], &noop_tx());
        p.settle().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        // Reveal source 1 in Full.
        select_index(&mut p, 1).await;
        p.reader.preview.toggle(Some(VaultPath::new("b.md"))); // Context
        p.reader.preview.toggle(Some(VaultPath::new("b.md"))); // Full
        assert!(p.reader.preview.is_full());
        // Directed reveal of source 0 must STAY Full (not collapse) and re-point.
        p.open_reader(0, &tx);
        assert!(
            p.reader.preview.is_full(),
            "open_reader keeps the Full reveal"
        );
        assert_eq!(selected_heading(&p).as_deref(), Some("ha"));
        // It spawned a load for source 0's note; deliver it and check the section.
        let ev = rx.recv().await.expect("open_reader spawns a ReaderNote");
        let AppMessage::Ask(data) = ev else {
            panic!("expected an Ask event");
        };
        p.handle_data(data);
        let text = p.reader.text().expect("expected Loaded for source 0");
        assert_eq!(text, "# ha\nalpha text\n", "source 0's note is shown");
        let r = p.reader.highlight().expect("section resolves");
        assert_eq!(&text[r], "alpha text");
    }

    // ── Expand chevron and Right/Left keys ────────────────────────────────

    fn draw_panel(p: &mut SourcesPanel, w: u16, h: u16) -> ratatui::buffer::Buffer {
        let theme = crate::settings::themes::Theme::default();
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| p.render(f, f.area(), &theme, true)).unwrap();
        t.backend().buffer().clone()
    }

    fn glyph_cells(buf: &ratatui::buffer::Buffer, glyph: &str) -> Vec<(u16, u16)> {
        let a = buf.area;
        (a.y..a.bottom())
            .flat_map(|y| (a.x..a.right()).map(move |x| (x, y)))
            .filter(|&(x, y)| buf[(x, y)].symbol() == glyph)
            .collect()
    }

    fn opened_any(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>) -> bool {
        crate::test_support::drain(rx)
            .iter()
            .any(|m| matches!(m, AppMessage::OpenPath { .. }))
    }

    /// A panel whose two sources exist as notes, so the preview can load them.
    async fn panel_with_notes() -> SourcesPanel {
        let (dir, vault) = test_vault().await;
        std::mem::forget(dir);
        for n in ["a.md", "b.md"] {
            vault
                .create_note(&VaultPath::new(n), "# h\nbody text\n")
                .await
                .unwrap();
        }
        let mut p = SourcesPanel::new(Arc::new(vault), &key_bindings());
        two_source_panel(&mut p).await;
        p
    }

    /// Deliver the spawned note load to the panel so the preview draws its
    /// chrome (the Full header and its chevron only exist for a loaded note).
    async fn deliver_load(
        p: &mut SourcesPanel,
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>,
    ) -> Vec<AppMessage> {
        let mut other = Vec::new();
        while let Ok(Some(ev)) =
            tokio::time::timeout(std::time::Duration::from_millis(500), rx.recv()).await
        {
            if let AppMessage::Ask(data) = ev {
                p.handle_data(data);
                break;
            }
            other.push(ev);
        }
        other
    }

    #[tokio::test]
    async fn right_grows_and_left_shrinks_the_preview() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let right = InputEvent::Key(key(KeyCode::Right));
        let left = InputEvent::Key(key(KeyCode::Left));
        assert_eq!(p.handle_input(&right, &tx), EventState::Consumed);
        assert!(p.reader.preview.is_context(), "Right: Collapsed -> Context");
        p.handle_input(&right, &tx);
        assert!(p.reader.preview.is_full(), "Right: Context -> Full");
        p.handle_input(&right, &tx);
        assert!(p.reader.preview.is_full(), "Right in Full does not wrap");
        p.handle_input(&left, &tx);
        assert!(p.reader.preview.is_context(), "Left: Full -> Context");
        p.handle_input(&left, &tx);
        assert!(
            p.reader.preview.is_collapsed(),
            "Left: Context -> Collapsed"
        );
    }

    #[tokio::test]
    async fn right_and_left_do_nothing_without_sources() {
        let mut p = test_panel().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        p.handle_input(&InputEvent::Key(key(KeyCode::Right)), &tx);
        assert!(p.reader.preview.is_collapsed());
    }

    #[tokio::test]
    async fn only_the_selected_row_shows_the_grow_chevron() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let buf = draw_panel(&mut p, 40, 20);
        let found = glyph_cells(&buf, "\u{203A}");
        assert_eq!(found.len(), 1, "{found:?}");
        let rect = p.list.selected_row_rect().expect("selected row placed");
        assert_eq!(found[0], (rect.right() - 1, rect.y));
        assert!(glyph_cells(&buf, "\u{2039}").is_empty());

        p.reader.preview.toggle(Some(VaultPath::new("a.md")));
        let buf = draw_panel(&mut p, 40, 20);
        assert_eq!(
            glyph_cells(&buf, "\u{203A}").len(),
            1,
            "Context still grows"
        );
    }

    #[tokio::test]
    async fn full_shows_only_the_header_shrink_chevron() {
        let mut p = panel_with_notes().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        p.handle_input(&InputEvent::Key(key(KeyCode::Right)), &tx);
        p.handle_input(&InputEvent::Key(key(KeyCode::Right)), &tx);
        assert!(p.reader.preview.is_full());
        let _ = deliver_load(&mut p, &mut rx).await;
        let buf = draw_panel(&mut p, 40, 20);
        let found = glyph_cells(&buf, "\u{2039}");
        assert_eq!(found.len(), 1, "{found:?}");
        let header = p.reader.preview.full_header_rect();
        assert_eq!(found[0], (header.right() - 1, header.y));
        assert!(glyph_cells(&buf, "\u{203A}").is_empty());
    }

    #[tokio::test]
    async fn clicking_the_chevron_steps_the_preview_without_opening() {
        let mut p = panel_with_notes().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let buf = draw_panel(&mut p, 40, 20);
        let (x, y) = glyph_cells(&buf, "\u{203A}")[0];
        p.handle_input(&crate::test_support::mouse_down_at(x, y), &tx);
        assert!(p.reader.preview.is_context(), "click grows to Context");
        let buf = draw_panel(&mut p, 40, 20);
        let (x, y) = glyph_cells(&buf, "\u{203A}")[0];
        p.handle_input(&crate::test_support::mouse_down_at(x, y), &tx);
        assert!(p.reader.preview.is_full(), "second click grows to Full");
        let skipped = deliver_load(&mut p, &mut rx).await;
        let buf = draw_panel(&mut p, 40, 20);
        let (x, y) = glyph_cells(&buf, "\u{2039}")[0];
        p.handle_input(&crate::test_support::mouse_down_at(x, y), &tx);
        assert!(
            p.reader.preview.is_context(),
            "header chevron: Full -> Context"
        );
        assert!(!opened_any(&mut rx), "the chevron never opens the note");
        assert!(
            !skipped
                .iter()
                .any(|m| matches!(m, AppMessage::OpenPath { .. })),
            "nor while the load was delivered"
        );
    }

    #[tokio::test]
    async fn clicking_an_unselected_rows_last_column_only_selects() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let buf = draw_panel(&mut p, 40, 20);
        let (x, y) = glyph_cells(&buf, "\u{203A}")[0];
        p.handle_input(&crate::test_support::mouse_down_at(x, y + 2), &tx);
        assert!(
            p.reader.preview.is_collapsed(),
            "no step on an unselected row"
        );
        assert_eq!(selected_heading(&p).as_deref(), Some("B"));
        assert!(!opened_any(&mut rx));
    }

    /// Esc steps the preview back and changes the layout: until the next
    /// render a click on the old chevron cell must not grow it again.
    #[tokio::test]
    async fn esc_collapse_drops_the_stale_chevron() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        p.handle_input(&InputEvent::Key(key(KeyCode::Right)), &tx);
        assert!(p.reader.preview.is_context());
        let buf = draw_panel(&mut p, 40, 20);
        let (x, y) = glyph_cells(&buf, "\u{203A}")[0];
        p.handle_input(&InputEvent::Key(key(KeyCode::Esc)), &tx);
        assert!(p.reader.preview.is_collapsed());
        // No render: the chevron's old cell.
        p.handle_input(&crate::test_support::mouse_down_at(x, y), &tx);
        assert!(
            p.reader.preview.is_collapsed(),
            "the stale chevron grew the preview"
        );
        assert!(!opened_any(&mut rx));
    }

    fn alt_key(code: KeyCode) -> InputEvent {
        InputEvent::Key(KeyEvent::new(code, KeyModifiers::ALT))
    }

    /// Alt+Right and Alt+Left step the preview from list focus, like the
    /// plain arrows, and Right stops at Full.
    #[tokio::test]
    async fn alt_arrows_step_the_preview_from_the_list() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        assert_eq!(p.list.focus(), Focus::List);
        assert_eq!(
            p.handle_input(&alt_key(KeyCode::Right), &tx),
            EventState::Consumed
        );
        assert!(p.reader.preview.is_context());
        p.handle_input(&alt_key(KeyCode::Right), &tx);
        assert!(p.reader.preview.is_full());
        p.handle_input(&alt_key(KeyCode::Right), &tx);
        assert!(p.reader.preview.is_full(), "Alt+Right in Full stays Full");
        p.handle_input(&alt_key(KeyCode::Left), &tx);
        assert!(p.reader.preview.is_context());
        p.handle_input(&alt_key(KeyCode::Left), &tx);
        assert!(p.reader.preview.is_collapsed());
    }

    /// In the filter box Alt+Right and Alt+Left step the preview, the text
    /// is untouched, and the plain arrows still only move the cursor.
    #[tokio::test]
    async fn alt_arrows_step_the_preview_from_the_filter_box() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        p.handle_input(&InputEvent::Key(key(KeyCode::Char('i'))), &tx);
        assert_eq!(p.list.focus(), Focus::Input);
        p.handle_input(&InputEvent::Key(key(KeyCode::Right)), &tx);
        p.handle_input(&InputEvent::Key(key(KeyCode::Left)), &tx);
        assert!(
            p.reader.preview.is_collapsed(),
            "plain arrows only move the cursor"
        );
        p.handle_input(&alt_key(KeyCode::Right), &tx);
        assert!(p.reader.preview.is_context(), "Alt+Right grows");
        p.handle_input(&alt_key(KeyCode::Right), &tx);
        assert!(p.reader.preview.is_full());
        p.handle_input(&alt_key(KeyCode::Left), &tx);
        assert!(p.reader.preview.is_context(), "Alt+Left shrinks");
        assert_eq!(p.list.focus(), Focus::Input, "focus stays in the box");
        assert_eq!(p.list.query(), "", "the filter text is untouched");
    }

    #[tokio::test]
    async fn hints_are_true_for_each_state() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let hint = |p: &SourcesPanel, k: &str| {
            p.hint_shortcuts()
                .into_iter()
                .find(|(key, _)| key.contains(k))
                .map(|(_, v)| v)
        };
        p.reader.preview.toggle(Some(VaultPath::new("a.md")));
        assert!(p.reader.preview.is_context());
        assert_eq!(hint(&p, "Enter").as_deref(), Some("Full"));
        assert!(hint(&p, "\u{2192}").is_some(), "Right is named in Context");
        p.reader.preview.toggle(Some(VaultPath::new("a.md")));
        assert!(p.reader.preview.is_full());
        assert_eq!(hint(&p, "Enter").as_deref(), Some("Collapse"));
    }

    #[tokio::test]
    async fn hints_name_right_and_left() {
        let mut p = test_panel().await;
        two_source_panel(&mut p).await;
        let has =
            |p: &SourcesPanel, k: &str| p.hint_shortcuts().iter().any(|(key, _)| key.contains(k));
        assert!(has(&p, "\u{2192}"));
        assert!(!has(&p, "Alt"));
        p.reader.preview.toggle(Some(VaultPath::new("a.md")));
        p.reader.preview.toggle(Some(VaultPath::new("a.md")));
        assert!(has(&p, "\u{2190}"));
        assert!(!has(&p, "Alt"));
    }
}
