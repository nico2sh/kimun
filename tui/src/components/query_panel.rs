use std::sync::{Arc, Mutex};

use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, Borders, ListItem, Paragraph};

use crate::components::autocomplete::AutocompleteMode;
use crate::components::event_state::EventState;
use crate::components::expand_chevron::ExpandControl;
use crate::components::preview_pane::{Highlight, PreviewHeader, PreviewPane, Step};
use crate::components::query_vars::{QueryContext, query_has_variables, resolve_query};
use crate::components::saved_search_breadcrumb::SavedSearchBreadcrumb;
use crate::components::search_list::{
    Focus, KeyReaction, ListRow, ResolvingRowSource, SearchList, SearchMouse, SearchRow,
    Unresolvable, VaultSuggestions,
};
use crate::components::sortable::{
    SortableList, chip_text_line, order_of_query, query_chip_label, query_with_sort,
    ranks_by_relevance,
};
use crate::keys::KeyBindings;
use crate::keys::action_shortcuts::ActionShortcuts;
use crate::keys::key_combo::KeyCombo;
use crate::logic::message::{AppMessage, AppTx, FileOp, SortTarget};
pub use crate::logic::query::BacklinkEntry;
#[cfg(test)]
use crate::logic::query::DEFAULT_QUERY;
use crate::logic::query::{BacklinkSource, is_default_query};
use crate::logic::sort::SortState;
use crate::logic::sort::{SortField, SortOrder};
use crate::settings::icons::Icons;
use crate::settings::themes::Theme;

// ---------------------------------------------------------------------------
// BacklinkEntry
// ---------------------------------------------------------------------------

impl SearchRow for BacklinkEntry {
    fn to_list_item(&self, theme: &Theme, icons: &Icons, selected: bool) -> ListItem<'static> {
        let title_display = if self.title.is_empty() {
            &self.filename
        } else {
            &self.title
        };
        let title_style = if selected {
            Style::default()
                .fg(theme.selection_fg.to_ratatui())
                .bg(theme.selection_bg.to_ratatui())
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(theme.fg.to_ratatui())
                .bg(theme.bg_panel.to_ratatui())
        };
        crate::components::rich_row::RichRow::new(icons.note, title_display.clone())
            .title_style(title_style)
            .meta(self.filename.clone())
            .into_list_item(theme)
    }

    fn visual_height(&self) -> u16 {
        1
    }
}

// ---------------------------------------------------------------------------
// QueryPanel
// ---------------------------------------------------------------------------

pub struct QueryPanel {
    /// The SearchList engine: owns the query input, the result list, and the
    /// hashtag/link autocomplete.
    list: SearchList<BacklinkEntry>,
    /// Shared handle to the current note. `BacklinkSource::load` reads this to
    /// resolve `{note}` in the query template.
    current_note: Arc<Mutex<VaultPath>>,
    /// The saved-search breadcrumb shown on the query searchbox border. Owns
    /// its own sticky/clear/edited state machine; this panel only forwards
    /// query events to it. See [`SavedSearchBreadcrumb`].
    saved_search: SavedSearchBreadcrumb,
    /// The note-preview surface (expand state machine + content scroll +
    /// content render). The panel feeds it the selected note's text and the
    /// highlight needles; it owns where the preview is and how far it scrolls.
    /// See [`PreviewPane`].
    preview: PreviewPane,
    /// The sort chip (`Name ↑`) on the query box border from the last render; `None`
    /// while no query runs (nothing to sort).
    sort_chip: crate::components::clickable::BorderChip,
    /// The `[F1] Syntax` chip on the query box's bottom border.
    syntax_chip: crate::components::clickable::BorderChip,
    key_bindings: KeyBindings,
    /// Shared sender filled the first time a `tx` arrives. The engine's redraw
    /// callback reads this slot, so async loads/autocomplete wake the render
    /// loop once the app event channel is wired (the panel is built before the
    /// channel exists in some construction orders).
    redraw_tx: Arc<Mutex<Option<AppTx>>>,
    /// Combos that the engine intercepts: follow-link.
    follow_link_combos: Vec<KeyCombo>,
    /// The row chevron and its Alt+Right / Alt+Left chords, intercepted
    /// before the query box sees them, so they work while typing.
    expand: ExpandControl,
    /// Memoised sort chip label ([`query_chip_label`]), plus the query
    /// string it was parsed from. `render` reparses only when the query
    /// changes, so the per-frame title indicator avoids a full query parse
    /// every frame.
    order_cache: String,
    order_cache_query: String,
    /// Memoised `is_default_query` result for `order_cache_query` — the title
    /// reads it every frame, and the helper allocates (strip + expand), so it
    /// is refreshed in the same query-changed gate as `order_cache`.
    is_default_cache: bool,
    /// Memoised highlight needles derived from the resolved query, plus the
    /// (query template, note) pair they were computed from. The expand/context
    /// preview branches of `render` read needles every frame; recomputing them
    /// means resolving the template and a full query parse, so they are cached
    /// like `order_cache` and refreshed only when a key changes.
    needles_cache: Vec<String>,
    needles_cache_key: (String, VaultPath),
}

impl QueryPanel {
    pub fn new(vault: Arc<NoteVault>, key_bindings: KeyBindings, icons: Icons) -> Self {
        let current_note = Arc::new(Mutex::new(VaultPath::empty()));
        // The redraw callback reads a shared slot that `set_note`/`handle_key`
        // fill once a `tx` is available (the panel is constructed before the
        // app event channel in some orders). Until then it is a no-op.
        let redraw_tx: Arc<Mutex<Option<AppTx>>> = Arc::new(Mutex::new(None));
        let redraw: Arc<dyn Fn() + Send + Sync> = {
            let slot = redraw_tx.clone();
            Arc::new(move || {
                if let Some(tx) = slot.lock().unwrap().as_ref() {
                    let _ = tx.send(AppMessage::Redraw);
                }
            })
        };
        // Resolve `{note}` against the shared (live) current note at load time;
        // a purely note-dependent query with no note open yet shows nothing
        // (the panel has no recent-notes fallback). See [`ResolvingRowSource`].
        let source = ResolvingRowSource::new(
            Arc::new(BacklinkSource::new(vault.clone())),
            {
                let note = current_note.clone();
                move || QueryContext::with_note(Some(note.lock().unwrap().clone()))
            },
            Unresolvable::Empty,
        );
        let combos = |action: &ActionShortcuts| -> Vec<KeyCombo> {
            key_bindings
                .to_hashmap()
                .get(action)
                .cloned()
                .unwrap_or_default()
        };
        let follow_link_combos = combos(&ActionShortcuts::FollowLink);

        let mut intercept = Vec::new();
        intercept.extend(follow_link_combos.iter().cloned());
        let expand = ExpandControl::new();
        intercept.extend(expand.combos());

        let list = SearchList::builder(source, redraw)
            .highlight_query()
            .yank_combos_from(&key_bindings)
            .icons(icons.clone())
            .autocomplete(
                Arc::new(VaultSuggestions {
                    vault: vault.clone(),
                }),
                AutocompleteMode::SearchQuery,
            )
            .intercept(intercept)
            // List-focus verbs (fire once the user Esc-es into the list): the
            // same set the Sources drawer uses — `l`/`h` cycle the preview
            // forward/back (Alt+Right / Alt+Left step it from the query box), `o` opens, `y` yanks the selected note's path.
            .list_verb('l')
            .list_verb('h')
            .list_verb('o')
            .list_verb('y')
            .build();

        Self {
            list,
            current_note,
            saved_search: SavedSearchBreadcrumb::default(),
            preview: PreviewPane::new(),
            sort_chip: Default::default(),
            syntax_chip: Default::default(),
            key_bindings,
            redraw_tx,
            follow_link_combos,
            expand,
            // An empty query carries no order directive → (Title, Ascending).
            order_cache: String::new(),
            order_cache_query: String::new(),
            // The panel starts empty; the first render's query-changed gate
            // recomputes this anyway.
            is_default_cache: false,
            needles_cache: Vec::new(),
            needles_cache_key: (String::new(), VaultPath::empty()),
        }
    }

    // ── Query accessors ─────────────────────────────────────────────────

    pub fn active_query(&self) -> &str {
        self.list.query()
    }

    /// The emphasis payload an open from this panel carries: the resolved
    /// query's needles — resolved, not the template, so `{note}`
    /// never leaks.
    fn emphasis(&self) -> Option<Vec<String>> {
        let resolved = resolve_query(self.list.query(), &self.query_ctx());
        let needles = crate::components::query_highlight::emphasis_needles(&resolved);
        (!needles.is_empty()).then_some(needles)
    }

    /// Number of results currently listed — the status bar's match count.
    pub fn result_count(&self) -> usize {
        self.list.match_count()
    }

    pub fn set_active_query(&mut self, q: String) {
        self.list.set_query(q);
        self.reset_expand();
    }

    /// The breadcrumb label for the query searchbox border, or `None` when no
    /// saved search is active.
    pub fn saved_search_breadcrumb(&self) -> Option<String> {
        self.saved_search.label(self.list.query())
    }

    /// The saved-search name the active query came from (breadcrumb
    /// provenance, no edited marker), or `None`. Pre-fills the save-search
    /// dialog's name field.
    pub fn saved_search_name(&self) -> Option<&str> {
        self.saved_search.name()
    }

    /// Re-pin the breadcrumb to a just-saved search: the saved identity is
    /// the provenance from now on, so the edited marker drops on an update
    /// and the name switches on a save-as-new.
    pub fn repin_saved_search(&mut self, name: String, query: &str) {
        self.saved_search.set(Some(name), query);
    }

    /// `true` when the live query carries no saved-search provenance worth
    /// showing — an empty field, or the default backlinks query (which the
    /// panel title already renders as "Backlinks", so a breadcrumb there would
    /// contradict it). Drives the breadcrumb's clear condition.
    fn query_is_blank(&self) -> bool {
        let q = self.list.query();
        q.trim().is_empty() || is_default_query(q)
    }

    /// Apply a query template (e.g. from a saved search) and run it. The engine
    /// holds the template verbatim; `{note}` is resolved at load. `name` pins
    /// the breadcrumb (`None` for the default backlinks query).
    pub fn apply_query(&mut self, query: String, name: Option<String>, tx: AppTx) {
        self.ensure_redraw_tx(&tx);
        self.set_active_query(query.clone());
        self.saved_search.set(name, &query);
    }

    // ── Helpers ─────────────────────────────────────────────────────────

    fn current_note(&self) -> VaultPath {
        self.current_note.lock().unwrap().clone()
    }

    /// The query-resolution context for this panel: the open note. Mirrors what
    /// the panel's [`ResolvingRowSource`] reads at load time, so the panel's own
    /// `{note}` resolutions (emphasis, needles) match the loaded results.
    fn query_ctx(&self) -> QueryContext {
        QueryContext::with_note(Some(self.current_note()))
    }

    /// Fill the shared redraw slot so the engine's async loads / autocomplete
    /// wake the render loop. Idempotent.
    fn ensure_redraw_tx(&self, tx: &AppTx) {
        let mut slot = self.redraw_tx.lock().unwrap();
        if slot.is_none() {
            *slot = Some(tx.clone());
        }
    }

    /// The highlight needles for the active query, memoised on the
    /// (query template, current note) pair — `render` reads these every frame
    /// while a preview is open, and deriving them costs a template resolution
    /// plus a full query parse.
    fn cached_needles(&mut self) -> &[String] {
        let note = self.current_note();
        if self.needles_cache_key.0 != self.list.query() || self.needles_cache_key.1 != note {
            let resolved = resolve_query(self.list.query(), &self.query_ctx());
            // Same needle source as the editor handoff (`emphasis`) and the note
            // browser preview: terms, labels (`#tag`), and link targets. Keeps
            // the preview highlight consistent with what the editor emphasizes.
            self.needles_cache = crate::components::query_highlight::emphasis_needles(&resolved);
            self.needles_cache_key = (self.list.query().to_string(), note);
        }
        &self.needles_cache
    }

    /// Returns true if the selected entry is in full-expand mode (content takes
    /// the whole panel, up/down scrolls content).
    fn is_full_expanded(&self) -> bool {
        self.list.selected_row().is_some() && self.preview.is_full()
    }

    pub fn is_empty(&self) -> bool {
        self.list.rows().is_empty()
    }

    pub fn selected_path(&self) -> Option<&VaultPath> {
        self.list.selected_row().map(|e| &e.path)
    }

    fn reset_expand(&mut self) {
        self.preview.reset();
        self.expand.clear();
        self.list.set_content_rect(Rect::default());
    }

    /// Re-anchor the preview on the currently-selected row (see
    /// [`PreviewPane::sync`]); drop the stale wheel-routing region when it
    /// changed.
    fn sync_expand_anchor(&mut self) {
        let sel = self.list.selected_row().map(|e| e.path.clone());
        if self.preview.sync(sel) {
            self.list.set_content_rect(Rect::default());
            self.expand.clear();
        }
    }

    // ── Loading ─────────────────────────────────────────────────────────

    /// Record the newly-open note. Re-runs the query only when it depends on
    /// `{note}` (otherwise the existing results stay untouched).
    pub fn set_note(&mut self, note_path: VaultPath, tx: AppTx) {
        self.ensure_redraw_tx(&tx);
        *self.current_note.lock().unwrap() = note_path;
        if query_has_variables(self.list.query()) {
            self.list.reload();
            self.reset_expand();
        }
    }

    /// Current sort field/order, derived from the active query's order
    /// directive. Defaults to (Title, Ascending) when the query has none,
    /// the index's order for structural queries (ADR 0070).
    /// Parses the query each call — cheap for the rare callers (dialog open).
    /// The per-frame render path uses the memoised `order_cache` instead.
    pub fn current_order(&self) -> (SortField, SortOrder) {
        order_of_query(self.list.query())
    }

    /// Apply a sort selection from the sort dialog: rewrite the query's order
    /// directive (the query string is the single source of truth) and reload.
    pub fn apply_sort(&mut self, field: SortField, order: SortOrder, tx: &AppTx) {
        let Some(rewritten) = query_with_sort(self.list.query(), &field, order) else {
            return;
        };
        self.ensure_redraw_tx(tx);
        self.list.set_query(rewritten);
        // A sort only rewrites the order directive — the breadcrumb stays
        // pinned, gaining the `• edited` marker (the stored query is saved
        // verbatim, so a different order is an edit).
        self.reset_expand();
    }

    // ── Input handling ──────────────────────────────────────────────────

    pub fn handle_key(&mut self, key: &KeyEvent, tx: &AppTx) -> EventState {
        self.ensure_redraw_tx(tx);
        self.sync_expand_anchor();

        // Full-expand takes over Up/Down for content scroll BEFORE the engine
        // sees them.
        if self.is_full_expanded() && matches!(key.code, KeyCode::Up | KeyCode::Down) {
            self.scroll_content(key);
            return EventState::Consumed;
        }
        // Ctrl+Enter opens the selected note (kitty-protocol terminals; the
        // FollowLink combo below is the always-works path). Pre-checked here
        // because Enter-with-modifiers never participates in the engine's
        // autocomplete/Submit flow.
        if key.code == KeyCode::Enter
            && key
                .modifiers
                .contains(ratatui::crossterm::event::KeyModifiers::CONTROL)
        {
            if let Some(path) = self.selected_path().cloned() {
                tx.send(AppMessage::OpenPath {
                    path,
                    emphasis: self.emphasis(),
                })
                .ok();
            }
            return EventState::Consumed;
        }
        // NOTE: the yank chord is NOT pre-checked here any more — SearchList
        // claims it and reports the selected row's target.
        //
        // NOTE: plain Enter is NOT pre-checked here. It must reach the engine
        // so an open autocomplete popup can accept on Enter; only when the
        // popup is closed does the engine return `Submit`, which toggles
        // expand below.
        let prev_query = self.list.query().to_string();
        match self.list.handle_key(key) {
            KeyReaction::Intercepted(c) if let Some(dir) = self.expand.dir_of(&c) => {
                self.step(dir.into());
                self.sync_expand_anchor();
                EventState::Consumed
            }
            KeyReaction::Intercepted(c) if self.follow_link_combos.contains(&c) => {
                if let Some(path) = self.selected_path().cloned() {
                    tx.send(AppMessage::OpenPath {
                        path,
                        emphasis: self.emphasis(),
                    })
                    .ok();
                }
                EventState::Consumed
            }
            KeyReaction::Consumed => {
                self.after_query_edit(&prev_query);
                EventState::Consumed
            }
            KeyReaction::Submit => {
                // Enter with the autocomplete popup closed: the panel's policy
                // is to cycle the expand state of the selected row.
                self.step(Step::Toggle);
                EventState::Consumed
            }
            // List-focus verbs (fired only once the user Esc-es into the list):
            // the engine reports which char fired; the panel maps it to an
            // action. `l`/`h` cycle the preview (Alt+Right / Alt+Left step it from the
            // query box), `o` opens, `y` yanks.
            KeyReaction::ListVerb(c) => {
                match c {
                    'l' => self.step(Step::Toggle),
                    'h' => self.step(Step::Shrink),
                    'o' => self.open_selected(tx),
                    'y' => self.yank_selected_row(tx),
                    _ => {}
                }
                self.sync_expand_anchor();
                EventState::Consumed
            }
            // Esc bubbles to the editor for focus changes — reached now only
            // from list focus (the first Esc entered it).
            KeyReaction::Cancel => EventState::NotConsumed,
            KeyReaction::Unhandled => EventState::NotConsumed,
            KeyReaction::Intercepted(_) => EventState::Consumed,
            KeyReaction::Yank(target) => {
                crate::components::yank_row(target, tx);
                EventState::Consumed
            }
        }
    }

    /// Mouse behavior: the wheel scrolls — the result list (viewport moves,
    /// selection keeps its screen position), the half-height Context preview
    /// when hovering over it, or, in full-expand, the content — anywhere
    /// within the panel; clicks select/activate list rows (a second click on
    /// the selected row cycles its expand state, mirroring Enter). The engine
    /// owns the wheel routing: render records the content view (preview or
    /// full) as its content sub-region, which wins over the panel bounds and
    /// comes back as `ContentScroll*`.
    pub fn handle_mouse(
        &mut self,
        mouse: &ratatui::crossterm::event::MouseEvent,
        tx: &AppTx,
    ) -> EventState {
        use crate::components::clickable;
        use ratatui::crossterm::event::MouseEventKind;
        self.ensure_redraw_tx(tx);
        // The autocomplete popup draws over the query box's border, so a
        // press on it belongs to the popup, never to a chip under it.
        let on_popup = self.list.popup_contains(mouse.column, mouse.row);
        // The `[F1] Syntax` chip opens the query syntax reference.
        if !on_popup && self.syntax_chip.hit(mouse) {
            self.list.close_autocomplete();
            tx.send(AppMessage::OpenQueryHelp).ok();
            return EventState::Consumed;
        }
        // The sort chip on the query box border opens the sort dialog, in any
        // expand state.
        if !on_popup && self.sort_chip.hit(mouse) {
            self.list.close_autocomplete();
            tx.send(AppMessage::OpenSortDialog(SortTarget::Query)).ok();
            return EventState::Consumed;
        }
        // Read BEFORE the sync: a selection that vanished in this same event
        // batch collapses the expand state, but the screen still shows the
        // full view — the event must be handled against what the user saw,
        // not let through to the engine's stale list rect.
        let was_full = self.is_full_expanded();
        self.sync_expand_anchor();
        // In full-expand the list is not rendered (its recorded rect is
        // stale, from the last non-full frame), so only the wheel may reach
        // the engine — it routes via the content rect, which covers the
        // whole panel in full-expand. Everything else is the panel's;
        // closing the popup here keeps the any-mouse-interaction-dismisses
        // rule for events the engine never sees.
        if was_full {
            match mouse.kind {
                // Fall through to the engine below: the wheel, and a click
                // on the query input or its autocomplete popup (drawn in
                // every expand state).
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {}
                _ if clickable::is_left_press(mouse)
                    && (self.list.input_contains(mouse.column, mouse.row)
                        || self.list.popup_contains(mouse.column, mouse.row)) => {}
                // The header's chevron steps back one state, never opens; a
                // click on the title collapses the view, mirroring Enter.
                // (A sync collapse above already cleared the header rects,
                // so this cannot step a no-longer-full view.)
                _ if let Some(hit) = self.expand.hit_header(&self.preview, mouse) => {
                    self.list.close_autocomplete();
                    self.step(hit.step());
                    return EventState::Consumed;
                }
                // A press elsewhere dismisses the popup; motion leaves it.
                MouseEventKind::Down(_) => {
                    self.list.close_autocomplete();
                    return EventState::Consumed;
                }
                _ => return EventState::Consumed,
            }
        }
        // The row chevron grows the preview. It sits on the selected row, so
        // there is no selection to change; it never opens the note and is
        // checked before the engine turns the press into a row activation.
        if !on_popup && self.expand.hit_row(mouse) {
            self.list.close_autocomplete();
            self.step(Step::Grow);
            return EventState::Consumed;
        }
        let prev_query = self.list.query().to_string();
        match self.list.handle_mouse(mouse) {
            SearchMouse::Autocomplete { edited: true } => {
                self.after_query_edit(&prev_query);
                EventState::Consumed
            }
            SearchMouse::Autocomplete { edited: false } => EventState::Consumed,
            SearchMouse::ContentScrollUp => {
                self.preview.scroll_up();
                EventState::Consumed
            }
            SearchMouse::ContentScrollDown => {
                self.preview.scroll_down();
                EventState::Consumed
            }
            // A slow click-click steps the preview; a fast double-click
            // opens the note, like double-clicking in the sidebar.
            SearchMouse::Activated(_) => {
                self.step(Step::Toggle);
                EventState::Consumed
            }
            SearchMouse::DoubleClicked { .. } => {
                self.open_selected(tx);
                EventState::Consumed
            }
            // Right-click on a result row → file/note context menu.
            SearchMouse::Context(_) => {
                if let Some(path) = self.selected_path().cloned() {
                    tx.send(AppMessage::FileOp(FileOp::ShowMenu(path))).ok();
                }
                EventState::Consumed
            }
            SearchMouse::Selected(_) | SearchMouse::Scrolled => {
                self.sync_expand_anchor();
                EventState::Consumed
            }
            SearchMouse::InputFocused => EventState::Consumed,
            SearchMouse::None => EventState::NotConsumed,
        }
    }

    /// After the query changed (a key, or a clicked suggestion).
    fn after_query_edit(&mut self, prev_query: &str) {
        // Forward the query event to the breadcrumb: a `?name` expansion
        // pins it, a blank query clears it, a manual edit keeps it (sticky).
        let accepted = self.list.take_accepted_saved_search();
        let blank = self.query_is_blank();
        self.saved_search
            .on_query_consumed(accepted, self.list.query(), blank);
        // A query edit moves the needle highlights, so the preview scroll
        // goes back to the link auto-anchor — a user scroll position is stale
        // against the new matches. (Programmatic query changes re-arm via
        // `reset_expand`.)
        if self.list.query() != prev_query {
            self.preview.re_anchor();
        }
        self.sync_expand_anchor();
    }

    /// The list-focus `y` verb. Reads the same `SearchRow::yank_target` the
    /// yank chord does, so the verb and the chord cannot report differently —
    /// including when there is nothing to copy.
    fn yank_selected_row(&self, tx: &AppTx) {
        crate::components::yank_row(self.list.selected_row().and_then(|r| r.yank_target()), tx);
    }

    fn scroll_content(&mut self, key: &KeyEvent) {
        match key.code {
            KeyCode::Up => self.preview.scroll_up(),
            KeyCode::Down => self.preview.scroll_down(),
            _ => {}
        }
    }

    /// The one path every expand step takes (keys, verbs, clicks): step
    /// the selected row's preview, then drop every region the last frame
    /// recorded — the list rows, the content view, the chevron — since the
    /// layout changed and no click or wheel may land on them until the
    /// next render.
    fn step(&mut self, step: Step) {
        let sel = self.list.selected_row().map(|e| e.path.clone());
        if self.preview.step(step, sel) {
            self.list.set_list_rect(Rect::default());
            self.list.set_content_rect(Rect::default());
            self.expand.clear();
        }
    }

    /// Open the selected result (the `o` list-focus verb), carrying the same
    /// resolved-needle emphasis as the FollowLink / Ctrl+Enter open paths.
    fn open_selected(&self, tx: &AppTx) {
        if let Some(path) = self.selected_path().cloned() {
            tx.send(AppMessage::OpenPath {
                path,
                emphasis: self.emphasis(),
            })
            .ok();
        }
    }

    pub fn hint_shortcuts(&self) -> Vec<(String, String)> {
        // In list focus, plain letters are verbs — advertise them instead of
        // the input-focus keybinding hints.
        if self.list.focus() == Focus::List {
            return vec![
                ("j/k".to_string(), "navigate".to_string()),
                ("h/l".to_string(), "preview".to_string()),
                ("o".to_string(), "open".to_string()),
                ("y".to_string(), "yank".to_string()),
                ("i".to_string(), "filter".to_string()),
                ("Esc".to_string(), "\u{2190} editor".to_string()),
            ];
        }
        let mut hints = crate::components::hints::hints_for(
            &self.key_bindings,
            &[
                (ActionShortcuts::FocusSidebar, "\u{2190} editor"),
                (ActionShortcuts::FollowLink, "open note"),
                (ActionShortcuts::SaveCurrentQuery, "save query"),
                (ActionShortcuts::OpenSavedSearches, "searches"),
                (ActionShortcuts::OpenSortDialog, "sort"),
            ],
        );
        // The preview key for the selected row: Alt+Right grows, Alt+Left in Full.
        hints.extend(
            self.expand
                .hint(&self.preview, self.list.selected_row().is_some()),
        );
        hints
    }

    // ── Rendering ──────────────────────────────────────────────────────

    pub fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, focused: bool) {
        self.list.poll();
        self.sync_expand_anchor();
        // The whole panel is wheel-scrollable (query box and preview included);
        // recorded up front so it is fresh on every expand-state branch.
        self.list.set_panel_rect(rect);
        // Cleared every frame; only the branches that draw a content view
        // (Context preview, full-expand) record it, so the engine's wheel
        // routing never sees a stale sub-region from a frame where no
        // content view was drawn. Same life cycle for the full-expand header.
        self.list.set_content_rect(Rect::default());
        self.preview.clear_header();
        self.expand.clear();

        let border_style = theme.border_style(focused);
        let gray = theme.gray.to_ratatui();
        let bg = theme.bg_panel.to_ratatui();

        let count = self.list.visible_rows().len();
        // Reparse the order only when the query changed (memoised) — render runs
        // every frame and `from_query_string` is a full allocating parse.
        if self.list.query() != self.order_cache_query {
            self.order_cache = query_chip_label(self.list.query());
            self.is_default_cache = is_default_query(self.list.query());
            self.order_cache_query = self.list.query().to_string();
        }
        // The saved-search name lives on the query searchbox border (the
        // breadcrumb below), not here, so the outer title stays generic.
        // `is_default_query` ignores the order directive and recognizes every
        // spelling of the default (`<{note}`, bare `<`, `lk:`), so sorting or
        // typing a synonym still reads as "Backlinks". Memoised above — the
        // helper allocates and this runs every frame.
        let querying = !self.list.query().trim().is_empty();
        let title = if !querying {
            "Find".to_string()
        } else if self.is_default_cache {
            format!("Backlinks ({count})")
        } else {
            format!("Query ({count})")
        };
        let outer = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(border_style)
            .style(theme.panel_style());
        let outer_inner = outer.inner(rect);
        f.render_widget(outer, rect);

        // Split off the query line (top) from the list/preview (rest).
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(0)])
            .split(outer_inner);
        // The saved-search breadcrumb (`‹ name ›` / `‹ name • edited ›`) titles
        // the query searchbox when a saved search is active.
        let search_title = self.saved_search.border_title(self.list.query(), " Query");
        let mut search_block = Block::default()
            .title(search_title)
            .borders(Borders::ALL)
            .border_style(border_style)
            .style(theme.panel_style());
        // Parse problems surface as a second, red title segment — the input
        // itself never blocks.
        if let Some(reason) = crate::components::query_highlight::error_reason(self.list.query()) {
            search_block = search_block.title(
                ratatui::text::Line::from(ratatui::text::Span::styled(
                    format!(" ⚠ {reason} "),
                    Style::default().fg(theme.red.to_ratatui()),
                ))
                .right_aligned(),
            );
        }
        // Results are sortable only while a query runs; the sort chip says how
        // and opens the sort dialog. Added last so it is the rightmost
        // right-aligned title (ratatui stacks them leftward), clear of a
        // parse-error segment.
        use crate::components::clickable::Edge;
        if querying {
            search_block = self.sort_chip.place(
                search_block,
                rows[0],
                Edge::Top,
                chip_text_line(self.order_cache.clone(), theme),
            );
        } else {
            self.sort_chip.hide();
        }
        // `[F1] Syntax` on the bottom border: the query grammar is one
        // click away.
        search_block = self.syntax_chip.place(
            search_block,
            rows[0],
            Edge::Bottom,
            ratatui::text::Line::from(vec![
                ratatui::text::Span::styled("[F1]", theme.action()),
                ratatui::text::Span::styled(
                    " Syntax ",
                    Style::default().fg(theme.gray.to_ratatui()),
                ),
            ]),
        );
        let search_inner = search_block.inner(rows[0]);
        f.render_widget(search_block, rows[0]);
        self.list.render_query(f, search_inner, theme, focused);

        let inner = rows[1];

        if self.list.is_loading() {
            f.render_widget(
                Paragraph::new("  Loading...").style(Style::default().fg(gray).bg(bg)),
                inner,
            );
            self.list.render_autocomplete(f, rect, theme);
            return;
        }

        if self.list.visible_rows().is_empty() {
            match self.list.load_error() {
                // The search itself failed: say why, not "No results".
                Some(reason) => f.render_widget(
                    crate::components::search_list::load_error_paragraph(reason, theme)
                        .style(Style::default().fg(theme.red.to_ratatui()).bg(bg)),
                    inner,
                ),
                None => f.render_widget(
                    Paragraph::new("  No results").style(Style::default().fg(gray).bg(bg)),
                    inner,
                ),
            }
            self.list.render_autocomplete(f, rect, theme);
            return;
        }

        // Full mode: content takes the entire panel, no list visible. The
        // wheel scrolls the content from anywhere in the panel, so the whole
        // panel is the engine's content sub-region.
        if self.preview.is_full() {
            self.list.set_content_rect(rect);
            if let Some(entry) = self.list.selected_row() {
                let entry = entry.clone();
                let text = entry.preview_text();
                let needles = self.cached_needles().to_vec();
                self.preview.render_full(
                    f,
                    inner,
                    PreviewHeader {
                        title: &entry.title,
                        filename: &entry.filename,
                    },
                    &text,
                    Highlight::Needles(&needles),
                    theme,
                );
            }
            self.list.render_autocomplete(f, rect, theme);
            return;
        }

        // Context or Collapsed: show the list, optionally with preview below.
        let has_context = self.preview.is_context();

        let (list_area, divider_area, content_area) = if has_context {
            let max_list = inner.height / 2;
            let list_height = (count as u16).min(max_list).max(1);
            let areas = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(list_height),
                    Constraint::Length(1),
                    Constraint::Min(0),
                ])
                .split(inner);
            (areas[0], Some(areas[1]), Some(areas[2]))
        } else {
            (inner, None, None)
        };

        // The engine draws the collapsed list (1 line per row, with the
        // selected-row marker handled in `to_list_item`).
        if self.list.query().trim().is_empty() {
            // Empty-state: a short query-syntax primer instead of a blank
            // list (discoverability; the panel no longer pre-fills
            // a backlinks query — the LINKS drawer owns those).
            let dim = Style::default().fg(theme.gray.to_ratatui());
            let key = Style::default().fg(theme.yellow.to_ratatui());
            let lines = vec![
                ratatui::text::Line::from(Span::styled("type to search the vault", dim)),
                ratatui::text::Line::default(),
                ratatui::text::Line::from(vec![
                    Span::styled(" #tag      ", key),
                    Span::styled("label", dim),
                ]),
                ratatui::text::Line::from(vec![
                    Span::styled(" <  >      ", key),
                    Span::styled("backlinks · links", dim),
                ]),
                ratatui::text::Line::from(vec![
                    Span::styled(" \"phrase\"  ", key),
                    Span::styled("exact match", dim),
                ]),
                ratatui::text::Line::from(vec![
                    Span::styled(" =date     ", key),
                    Span::styled("modified", dim),
                ]),
                ratatui::text::Line::from(vec![
                    Span::styled(" ?name     ", key),
                    Span::styled("saved search", dim),
                ]),
            ];
            f.render_widget(ratatui::widgets::Paragraph::new(lines), list_area);
        } else {
            self.list.render(f, list_area, theme, focused);
        }
        self.list.set_list_rect(list_area);
        // The expand chevron ends the selected row. It only exists where the
        // list is drawn, so the empty-query primer gets none.
        if !self.list.query().trim().is_empty() {
            let row = self.list.selected_row_rect();
            self.expand.paint(f, row, &self.preview, theme);
        }

        // Divider between list and content.
        if let Some(div) = divider_area {
            f.render_widget(
                Paragraph::new("\u{2500}".repeat(div.width as usize))
                    .style(Style::default().fg(gray).bg(bg)),
                div,
            );
        }

        // Render context preview below the list: show the full note text
        // scrolled so the first link occurrence is visible with context above.
        if let Some(area) = content_area
            && self.preview.is_context()
            && let Some(entry) = self.list.selected_row()
        {
            let entry = entry.clone();
            let text = entry.preview_text();
            let needles = self.cached_needles().to_vec();
            self.preview
                .render_context(f, area, &text, Highlight::Needles(&needles), theme);
            // The preview is the engine's content sub-region: wheel events
            // inside it come back as ContentScroll* instead of moving the
            // list.
            self.list.set_content_rect(area);
        }

        self.list.render_autocomplete(f, rect, theme);
    }
}

impl SortableList for QueryPanel {
    fn sort_state(&self) -> SortState {
        let (field, order) = self.current_order();
        SortState {
            field,
            order,
            group_dirs: None,
        }
    }

    fn apply_sort(&mut self, state: &SortState, tx: &AppTx) {
        QueryPanel::apply_sort(self, state.field.clone(), state.order, tx);
    }

    fn allows_property(&self) -> bool {
        true
    }

    /// A free-text query with no sort lists by relevance (ADR 0070), which
    /// is none of the dialog's sorts.
    fn is_unsorted(&self) -> bool {
        ranks_by_relevance(self.list.query())
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn make_panel(vault: Arc<NoteVault>) -> QueryPanel {
        let kb = crate::settings::AppSettings::default().key_bindings.clone();
        QueryPanel::new(vault, kb, Icons::new(false))
    }

    /// Ctrl+Enter opens the selected result (kitty-protocol terminals) —
    /// regression: it must not fall through to the engine as a plain key.
    #[tokio::test(flavor = "multi_thread")]
    async fn ctrl_enter_opens_selected_result() {
        let vault = crate::test_support::temp_vault("qp-ctrl-enter").await;
        vault.validate_and_init().await.unwrap();
        vault
            .save_note(&VaultPath::note_path_from("target"), "the note body")
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

        // Query for the note and let the async load land.
        panel.apply_query("target".to_string(), None, tx.clone());
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            panel.list.poll();
        }
        assert!(
            panel.selected_path().is_some(),
            "result loaded and selected"
        );

        panel.handle_key(
            &KeyEvent::new(
                KeyCode::Enter,
                ratatui::crossterm::event::KeyModifiers::CONTROL,
            ),
            &tx,
        );

        let mut opened = None;
        while let Ok(ev) = rx.try_recv() {
            if let AppMessage::OpenPath { path, .. } = ev {
                opened = Some(path);
            }
        }
        // The index returns canonical (vault-absolute) paths.
        assert_eq!(opened, Some(VaultPath::note_path_from("target").absolute()));
    }

    /// Ctrl+Y yanks the selected result's path (converged with Sources) — it
    /// must claim the key before the engine drops it, and emit a flash message.
    #[tokio::test(flavor = "multi_thread")]
    async fn ctrl_y_yanks_selected_path() {
        use ratatui::crossterm::event::KeyModifiers;
        let vault = crate::test_support::temp_vault("qp-ctrl-y").await;
        vault.validate_and_init().await.unwrap();
        vault
            .save_note(&VaultPath::note_path_from("target"), "the note body")
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        panel.apply_query("target".to_string(), None, tx.clone());
        settle(&mut panel).await;
        assert!(panel.selected_path().is_some(), "result selected");

        let st = panel.handle_key(
            &KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL),
            &tx,
        );
        assert_eq!(st, EventState::Consumed);
        let mut flashed = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, AppMessage::FlashMessage(_)) {
                flashed = true;
            }
        }
        assert!(
            flashed,
            "Ctrl+Y emits a flash message (ok or clipboard error)"
        );
    }

    /// Plain letters (`l`/`h`/`o`/`y`) stay query text in FIND — the query input
    /// always has focus, so they must edit the query, never trigger the Sources
    /// vim shortcuts. Guards the asymmetry in the converged key table.
    #[tokio::test(flavor = "multi_thread")]
    async fn plain_letters_stay_query_text_in_find() {
        use ratatui::crossterm::event::{KeyEvent, KeyModifiers};
        let vault = crate::test_support::temp_vault("qp-letters").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_active_query(String::new());
        for ch in ['l', 'h', 'o', 'y'] {
            panel.handle_key(&KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE), &tx);
        }
        assert_eq!(panel.active_query(), "lhoy", "letters edit the query");
        assert!(
            panel.preview.is_collapsed(),
            "letters must not cycle the preview in FIND"
        );
    }

    // ── Expand chevron and Alt+Arrow keys ──────────────────────────────

    use ratatui::buffer::Buffer;
    use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

    /// A panel over `names.len()` notes that all match `#todo`, settled, with
    /// the first row selected.
    async fn panel_with_notes(tag: &str, names: &[&str]) -> QueryPanel {
        let vault = crate::test_support::temp_vault(tag).await;
        vault.validate_and_init().await.unwrap();
        for n in names {
            vault
                .create_note(&VaultPath::note_path_from(*n), "#todo body")
                .await
                .unwrap();
        }
        let mut panel = make_panel(vault);
        panel.set_active_query("#todo".to_string());
        settle(&mut panel).await;
        panel
    }

    fn alt(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::ALT)
    }

    fn draw(panel: &mut QueryPanel, w: u16, h: u16) -> Buffer {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        let theme = crate::settings::themes::Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal
            .draw(|f| panel.render(f, f.area(), &theme, true))
            .unwrap();
        terminal.backend().buffer().clone()
    }

    fn cells(buf: &Buffer, glyph: &str) -> Vec<(u16, u16)> {
        let a = buf.area;
        (a.y..a.bottom())
            .flat_map(|y| (a.x..a.right()).map(move |x| (x, y)))
            .filter(|&(x, y)| buf[(x, y)].symbol() == glyph)
            .collect()
    }

    fn click(x: u16, y: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn opened(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>) -> bool {
        crate::test_support::drain(rx)
            .iter()
            .any(|m| matches!(m, AppMessage::OpenPath { .. }))
    }

    /// Alt+Right grows the preview one step and Alt+Left shrinks it one
    /// step, with the query box focused and its text untouched.
    #[tokio::test(flavor = "multi_thread")]
    async fn alt_arrows_step_the_preview_from_the_query_box() {
        let mut panel = panel_with_notes("qp-alt-arrows", &["/a.md"]).await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        assert_eq!(panel.list.focus(), Focus::Input);

        let st = panel.handle_key(&alt(KeyCode::Right), &tx);
        assert_eq!(st, EventState::Consumed);
        assert!(
            panel.preview.is_context(),
            "Alt+Right: Collapsed -> Context"
        );
        panel.handle_key(&alt(KeyCode::Right), &tx);
        assert!(panel.preview.is_full(), "Alt+Right: Context -> Full");

        panel.handle_key(&alt(KeyCode::Right), &tx);
        assert!(panel.preview.is_full(), "Alt+Right in Full stays Full");

        panel.handle_key(&alt(KeyCode::Left), &tx);
        assert!(panel.preview.is_context(), "Alt+Left: Full -> Context");
        panel.handle_key(&alt(KeyCode::Left), &tx);
        assert!(
            panel.preview.is_collapsed(),
            "Alt+Left: Context -> Collapsed"
        );
        panel.handle_key(&alt(KeyCode::Left), &tx);
        assert!(panel.preview.is_collapsed(), "Alt+Left stops at Collapsed");

        assert_eq!(panel.active_query(), "#todo", "the query text is untouched");
        assert_eq!(panel.list.focus(), Focus::Input, "focus stays in the box");
    }

    /// With nothing selected the Alt keys are inert and never panic.
    #[tokio::test(flavor = "multi_thread")]
    async fn alt_arrows_without_a_selection_do_nothing() {
        let vault = crate::test_support::temp_vault("qp-alt-empty").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_active_query("nothing-matches-this".to_string());
        settle(&mut panel).await;
        assert!(panel.list.selected_row().is_none());
        panel.handle_key(&alt(KeyCode::Right), &tx);
        panel.handle_key(&alt(KeyCode::Left), &tx);
        assert!(panel.preview.is_collapsed());
        assert_eq!(panel.active_query(), "nothing-matches-this");
    }

    /// Enter in the query box still cycles the preview.
    #[tokio::test(flavor = "multi_thread")]
    async fn enter_still_cycles_the_preview() {
        let mut panel = panel_with_notes("qp-enter-cycles", &["/a.md"]).await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        panel.handle_key(&enter, &tx);
        assert!(panel.preview.is_context());
        panel.handle_key(&enter, &tx);
        assert!(panel.preview.is_full());
        panel.handle_key(&enter, &tx);
        assert!(panel.preview.is_collapsed());
    }

    /// The selected row ends in `›` while Collapsed and in Context; only
    /// that row carries it.
    #[tokio::test(flavor = "multi_thread")]
    async fn only_the_selected_row_shows_the_grow_chevron() {
        let mut panel = panel_with_notes("qp-chev-grow", &["/a.md", "/b.md", "/c.md"]).await;
        let buf = draw(&mut panel, 40, 30);
        let found = cells(&buf, "\u{203A}");
        assert_eq!(found.len(), 1, "exactly one chevron: {found:?}");
        let rect = panel.list.selected_row_rect().expect("selected row placed");
        assert_eq!(
            found[0],
            (rect.right() - 1, rect.y),
            "last column of the selected row"
        );
        assert!(cells(&buf, "\u{2039}").is_empty());

        panel.step(Step::Toggle);
        let buf = draw(&mut panel, 40, 30);
        assert_eq!(cells(&buf, "\u{203A}").len(), 1, "Context still grows");
    }

    /// In Full the header carries `‹` and the list (so every row) is gone.
    #[tokio::test(flavor = "multi_thread")]
    async fn full_preview_header_shows_the_shrink_chevron() {
        let mut panel = panel_with_notes("qp-chev-full", &["/a.md", "/b.md"]).await;
        panel.step(Step::Toggle);
        panel.step(Step::Toggle);
        let buf = draw(&mut panel, 40, 30);
        let found = cells(&buf, "\u{2039}");
        assert_eq!(found.len(), 1, "one shrink chevron: {found:?}");
        let header = panel.preview.full_header_rect();
        assert_eq!(found[0], (header.right() - 1, header.y));
        assert!(cells(&buf, "\u{203A}").is_empty());
    }

    /// No row shows a chevron when the list is empty.
    #[tokio::test(flavor = "multi_thread")]
    async fn empty_list_shows_no_chevron() {
        let vault = crate::test_support::temp_vault("qp-chev-empty").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        panel.set_active_query("nothing-matches-this".to_string());
        settle(&mut panel).await;
        let buf = draw(&mut panel, 40, 30);
        assert!(cells(&buf, "\u{203A}").is_empty());
        assert!(cells(&buf, "\u{2039}").is_empty());
    }

    /// A click on the chevron steps the preview and never opens the note.
    #[tokio::test(flavor = "multi_thread")]
    async fn clicking_the_chevron_steps_the_preview_without_opening() {
        let mut panel = panel_with_notes("qp-chev-click", &["/a.md", "/b.md"]).await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let buf = draw(&mut panel, 40, 30);
        let (x, y) = cells(&buf, "\u{203A}")[0];

        panel.handle_mouse(&click(x, y), &tx);
        assert!(panel.preview.is_context(), "click grows the preview");
        let buf = draw(&mut panel, 40, 30);
        let (x, y) = cells(&buf, "\u{203A}")[0];
        panel.handle_mouse(&click(x, y), &tx);
        assert!(panel.preview.is_full(), "second click grows to Full");
        assert!(!opened(&mut rx), "the chevron never opens the note");

        // The Full header chevron shrinks one step.
        let buf = draw(&mut panel, 40, 30);
        let (x, y) = cells(&buf, "\u{2039}")[0];
        panel.handle_mouse(&click(x, y), &tx);
        assert!(
            panel.preview.is_context(),
            "header chevron: Full -> Context"
        );
        assert!(!opened(&mut rx));
    }

    /// The last column of a row that is not selected is not a chevron: the
    /// click selects that row and leaves the preview alone.
    #[tokio::test(flavor = "multi_thread")]
    async fn clicking_an_unselected_rows_last_column_only_selects() {
        let mut panel = panel_with_notes("qp-chev-unsel", &["/a.md", "/b.md"]).await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let first = panel.selected_path().cloned();
        let buf = draw(&mut panel, 40, 30);
        let (x, y) = cells(&buf, "\u{203A}")[0];
        panel.handle_mouse(&click(x, y + 1), &tx);
        assert!(panel.preview.is_collapsed(), "no step on an unselected row");
        assert_ne!(
            panel.selected_path().cloned(),
            first,
            "the row got selected"
        );
        assert!(!opened(&mut rx));
    }

    /// A very narrow panel keeps the chevron in the last column of the
    /// selected row, and the keys and click still work there.
    #[tokio::test(flavor = "multi_thread")]
    async fn narrow_panel_keeps_the_chevron_and_the_controls() {
        let mut panel = panel_with_notes("qp-chev-narrow", &["/a.md", "/b.md"]).await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let buf = draw(&mut panel, 12, 20);
        let found = cells(&buf, "\u{203A}");
        assert_eq!(found.len(), 1, "{found:?}");
        let rect = panel.list.selected_row_rect().unwrap();
        assert_eq!(found[0].0, rect.right() - 1);

        panel.handle_mouse(&click(found[0].0, found[0].1), &tx);
        assert!(panel.preview.is_context());
        panel.handle_key(&alt(KeyCode::Left), &tx);
        assert!(panel.preview.is_collapsed());
        assert!(!opened(&mut rx));
    }

    /// A step changes the layout: until the next render a click on where
    /// the list rows were must hit nothing, not select an old row.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_click_right_after_a_step_misses_the_old_rows() {
        let mut panel = panel_with_notes("qp-stale-rows", &["/a.md", "/b.md"]).await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let first = panel.selected_path().cloned();
        let buf = draw(&mut panel, 40, 30);
        let (x, y) = cells(&buf, "\u{203A}")[0];
        panel.handle_key(&alt(KeyCode::Right), &tx);
        assert!(panel.preview.is_context());
        // No render: the second row's old cell.
        panel.handle_mouse(&click(x, y + 1), &tx);
        assert_eq!(
            panel.selected_path().cloned(),
            first,
            "the stale list rect selected an old row"
        );
        assert!(panel.preview.is_context());
        assert!(!opened(&mut rx));
    }

    /// The hint row advertises the chevron's key for the current state.
    #[tokio::test(flavor = "multi_thread")]
    async fn hints_advertise_the_chevron_key() {
        let mut panel = panel_with_notes("qp-chev-hint", &["/a.md"]).await;
        let has = |p: &QueryPanel, k: &str| p.hint_shortcuts().iter().any(|(key, _)| key == k);
        assert!(has(&panel, "Alt+\u{2192}"));
        panel.step(Step::Toggle);
        panel.step(Step::Toggle);
        assert!(has(&panel, "Alt+\u{2190}"));
        assert!(!has(&panel, "Alt+\u{2192}"));
    }

    /// The memoised highlight needles must follow both cache keys: recompute
    /// when the current note changes and when the query template changes.
    #[tokio::test]
    async fn cached_needles_track_query_and_note() {
        let vault = crate::test_support::temp_vault("qp_needles").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        panel.list.set_query(DEFAULT_QUERY);

        // Backlinks query `<{note}` resolved against "spec".
        *panel.current_note.lock().unwrap() = VaultPath::note_path_from("spec");
        assert!(panel.cached_needles().iter().any(|n| n == "spec"));

        // Note change invalidates.
        *panel.current_note.lock().unwrap() = VaultPath::note_path_from("other");
        assert!(panel.cached_needles().iter().any(|n| n == "other"));

        // Query change invalidates.
        panel.list.set_query("widget".to_string());
        let needles = panel.cached_needles();
        assert!(needles.iter().any(|n| n == "widget"));
        assert!(!needles.iter().any(|n| n == "other"));

        // Labels are highlight needles too (consistent with the editor handoff
        // and the note-browser preview): `#todo` → needle `#todo`.
        panel.list.set_query("#todo".to_string());
        assert!(
            panel.cached_needles().iter().any(|n| n == "#todo"),
            "preview needles must include labels"
        );
    }

    /// Drive the engine until its async load settles. Unlike the engine's
    /// `poll_until_idle` (tight `yield_now` loop), this gives the spawned
    /// sqlite-backed search task real wall-clock time to complete — `load_query`
    /// awaits a full-text search plus per-result `get_note_text`, which a
    /// yield-only loop does not advance fast enough.
    async fn settle(panel: &mut QueryPanel) {
        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            panel.list.poll();
            if !panel.list.is_loading() {
                break;
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn apply_sort_rewrites_query_order_directive() {
        let vault = crate::test_support::temp_vault("qp-sort").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_active_query("widget".to_string());

        panel.apply_sort(SortField::Title, SortOrder::Ascending, &tx);
        assert_eq!(panel.active_query(), "widget or:title");

        panel.apply_sort(SortField::Name, SortOrder::Descending, &tx);
        assert_eq!(panel.active_query(), "widget -or:file");
    }

    /// Regression: a directive-less query must still return a stable
    /// Name-ascending order (the DB only sorts when an `or:` directive is
    /// present). Without the fallback, results came back in arbitrary DB order.
    #[tokio::test(flavor = "multi_thread")]
    async fn directiveless_query_is_name_ascending() {
        let vault = crate::test_support::temp_vault("qp-defaultorder").await;
        vault.validate_and_init().await.unwrap();
        // Create in non-alphabetical order; all share the term "widget".
        for name in ["/charlie.md", "/alpha.md", "/bravo.md"] {
            vault
                .create_note(&VaultPath::note_path_from(name), "widget")
                .await
                .unwrap();
        }
        let mut panel = make_panel(vault);
        panel.set_active_query("widget".to_string()); // no order directive
        settle(&mut panel).await;

        let names: Vec<String> = panel
            .list
            .visible_rows()
            .iter()
            .map(|e| e.filename.clone())
            .collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted, "directive-less query must be name-ascending");
    }

    /// Accepting a `?name` expansion through the panel pins the saved-search
    /// breadcrumb to the accepted name and runs the stored query.
    #[tokio::test(flavor = "multi_thread")]
    async fn accepting_saved_search_pins_breadcrumb() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let vault = crate::test_support::temp_vault("qp-ss-accept").await;
        vault.validate_and_init().await.unwrap();
        vault.save_search("todo-week", "#todo").await.unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        // Clear the default query so `?` is the leading char, then type a
        // prefix, draining the async popup load between keystrokes so the
        // suggestion lands before we accept.
        panel.set_active_query(String::new());
        for ch in ['?', 't', 'o'] {
            panel.handle_key(&KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE), &tx);
            for _ in 0..30 {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                panel.list.poll();
            }
        }
        panel.handle_key(&KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), &tx);

        assert_eq!(panel.active_query(), "#todo");
        assert_eq!(
            panel.saved_search_breadcrumb().as_deref(),
            Some("todo-week")
        );
    }

    /// Editing the expanded query keeps the breadcrumb (sticky provenance) and
    /// marks it `• edited` once the text diverges from the stored query.
    #[tokio::test(flavor = "multi_thread")]
    async fn editing_expanded_query_keeps_breadcrumb_marked_edited() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let vault = crate::test_support::temp_vault("qp-ss-edit").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.apply_query("#todo".to_string(), Some("todo".to_string()), tx.clone());
        assert_eq!(panel.saved_search_breadcrumb().as_deref(), Some("todo"));

        // A manual edit must NOT drop the breadcrumb; it gains the marker.
        panel.handle_key(&KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE), &tx);
        assert_eq!(panel.active_query(), "#todox");
        assert_eq!(
            panel.saved_search_breadcrumb().as_deref(),
            Some("todo • edited")
        );
    }

    /// Emptying the query field clears the breadcrumb entirely (one of the two
    /// clear triggers, the other being a fresh expansion).
    #[tokio::test(flavor = "multi_thread")]
    async fn emptying_field_clears_breadcrumb() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let vault = crate::test_support::temp_vault("qp-ss-empty").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.apply_query("#todo".to_string(), Some("todo".to_string()), tx.clone());

        // Backspace the whole "#todo" away.
        for _ in 0.."#todo".len() {
            panel.handle_key(&KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE), &tx);
        }
        assert_eq!(panel.active_query(), "");
        assert_eq!(panel.saved_search_breadcrumb(), None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn apply_query_pins_breadcrumb() {
        let vault = crate::test_support::temp_vault("qp-name").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.apply_query("#todo".to_string(), Some("todo".to_string()), tx.clone());
        assert_eq!(panel.saved_search_breadcrumb().as_deref(), Some("todo"));
    }

    /// Applying a sort rewrites the query's order directive — the breadcrumb
    /// stays sticky but gains the edited marker, because the stored query is
    /// saved verbatim and any text divergence counts as an edit.
    #[tokio::test(flavor = "multi_thread")]
    async fn apply_sort_marks_saved_search_breadcrumb_edited() {
        let vault = crate::test_support::temp_vault("qp-sort-name").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.apply_query("#todo".to_string(), Some("todo".to_string()), tx.clone());

        panel.apply_sort(SortField::Title, SortOrder::Ascending, &tx);
        assert_eq!(panel.active_query(), "#todo or:title");
        assert_eq!(
            panel.saved_search_breadcrumb().as_deref(),
            Some("todo • edited"),
            "sorting diverges from the stored query, so the breadcrumb is edited"
        );
    }

    /// Saving the live query re-pins the breadcrumb to the saved identity:
    /// the edited marker drops, and a save-as-new switches the name.
    #[tokio::test(flavor = "multi_thread")]
    async fn repin_after_save_adopts_saved_identity() {
        let vault = crate::test_support::temp_vault("qp-repin").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.apply_query("#todo".to_string(), Some("todo".to_string()), tx.clone());

        panel.set_active_query("#todo and #urgent".to_string());
        assert_eq!(
            panel.saved_search_breadcrumb().as_deref(),
            Some("todo • edited")
        );

        panel.repin_saved_search("urgent-todos".to_string(), "#todo and #urgent");
        assert_eq!(
            panel.saved_search_breadcrumb().as_deref(),
            Some("urgent-todos"),
            "after a save the saved identity is the provenance — no edited marker"
        );
    }

    /// Regression: a programmatic sort change must update the VISIBLE input bar,
    /// not just the internal query string. (Previously `set_query` left the
    /// input widget stale, so the bar didn't show the `or:` directive.)
    #[tokio::test(flavor = "multi_thread")]
    async fn apply_sort_updates_visible_input_bar() {
        let vault = crate::test_support::temp_vault("qp-bar").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_active_query("widget".to_string());
        assert_eq!(
            panel.list.input_value(),
            "widget",
            "set_active_query syncs the bar"
        );

        panel.apply_sort(SortField::Title, SortOrder::Ascending, &tx);
        assert_eq!(panel.active_query(), "widget or:title");
        assert_eq!(
            panel.list.input_value(),
            "widget or:title",
            "the input bar must reflect the rewritten query"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn current_order_reads_query_directive() {
        let vault = crate::test_support::temp_vault("qp-order").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        panel.set_active_query("widget -or:title".to_string());
        assert_eq!(
            panel.current_order(),
            (SortField::Title, SortOrder::Descending)
        );
        panel.set_active_query("#widget".to_string());
        assert_eq!(
            panel.current_order(),
            (SortField::Title, SortOrder::Ascending)
        );
        assert!(!panel.is_unsorted(), "a structural query lists by title");
        // ADR 0070: free text with no sort comes back by relevance, which
        // the dialog reports as no sort of its own.
        panel.set_active_query("widget".to_string());
        assert!(panel.is_unsorted());
        panel.set_active_query("widget or:title".to_string());
        assert!(!panel.is_unsorted());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn current_order_reports_a_property_sort() {
        let vault = crate::test_support::temp_vault("qp-prop-order").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        panel.set_active_query("#work -^%due".to_string());
        assert_eq!(
            panel.current_order(),
            (SortField::Property("due".into()), SortOrder::Descending)
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn apply_sort_ignores_empty_property_key() {
        let vault = crate::test_support::temp_vault("qp-prop-empty").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_active_query("x -or:title".to_string());
        panel.apply_sort(
            SortField::Property(String::new()),
            SortOrder::Ascending,
            &tx,
        );
        panel.apply_sort(SortField::Property("  ".into()), SortOrder::Ascending, &tx);
        assert_eq!(panel.active_query(), "x -or:title");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn property_sort_survives_order_toggle() {
        let vault = crate::test_support::temp_vault("qp-prop-toggle").await;
        vault.validate_and_init().await.unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_active_query("x ^%\"due date\"".to_string());
        let (field, order) = panel.current_order();
        panel.apply_sort(field, order.toggle(), &tx);
        assert_eq!(panel.active_query(), "x -or:prop:\"due date\"");
        panel.apply_sort(SortField::Name, SortOrder::Ascending, &tx);
        assert_eq!(panel.active_query(), "x or:file");
    }

    /// The wheel over the half-height Context preview scrolls the preview
    /// text (taking over from the link auto-anchor); over the list it keeps
    /// scrolling the list and leaves the preview's scroll untouched.
    #[tokio::test(flavor = "multi_thread")]
    async fn context_preview_wheel_scrolls_preview_not_list() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use ratatui::crossterm::event::{KeyModifiers, MouseEvent, MouseEventKind};

        let vault = crate::test_support::temp_vault("qp-preview-wheel").await;
        vault.validate_and_init().await.unwrap();
        // Long note so the preview content overflows its half-height viewport;
        // the needle on the first line anchors the auto-scroll at 0.
        let mut body = String::from("#todo first line\n");
        for i in 0..40 {
            body.push_str(&format!("line {}\n", i));
        }
        vault
            .create_note(&VaultPath::note_path_from("/long.md"), &body)
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_active_query("#todo".to_string());
        settle(&mut panel).await;
        assert!(panel.list.selected_row().is_some());

        // Open the half-height Context preview and render once to record the
        // list/preview rects.
        panel.step(Step::Toggle);
        assert!(panel.preview.is_context());
        let theme = crate::settings::themes::Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(40, 30)).unwrap();
        terminal
            .draw(|f| panel.render(f, f.area(), &theme, true))
            .unwrap();
        let preview = panel.list.content_rect();
        assert!(!preview.is_empty(), "preview rect recorded");
        assert_eq!(
            panel.preview.scroll_offset(),
            0,
            "auto-anchor at the top needle"
        );
        assert!(panel.preview.scroll_max() > 0, "content overflows viewport");

        let wheel = move |y: u16| MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: preview.x + 1,
            row: y,
            modifiers: KeyModifiers::NONE,
        };

        // Wheel over the LIST area: list scroll path, preview untouched.
        let over_list = wheel(preview.y.saturating_sub(3));
        panel.handle_mouse(&over_list, &tx);
        assert_eq!(
            panel.preview.scroll_offset(),
            0,
            "list wheel must not move preview"
        );
        assert!(panel.preview.is_anchored(), "anchor stays armed");

        // Wheel over the PREVIEW area: preview scrolls, anchor hands over.
        let over_preview = wheel(preview.y + 1);
        panel.handle_mouse(&over_preview, &tx);
        assert_eq!(
            panel.preview.scroll_offset(),
            1,
            "preview wheel scrolls content"
        );
        assert!(!panel.preview.is_anchored(), "user owns the scroll now");

        // Re-render keeps the user position (no re-anchor) and clamps.
        terminal
            .draw(|f| panel.render(f, f.area(), &theme, true))
            .unwrap();
        assert_eq!(panel.preview.scroll_offset(), 1);

        // Scrolling up past the top saturates at 0.
        let up = MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: preview.x + 1,
            row: preview.y + 1,
            modifiers: KeyModifiers::NONE,
        };
        panel.handle_mouse(&up, &tx);
        panel.handle_mouse(&up, &tx);
        assert_eq!(panel.preview.scroll_offset(), 0);
    }

    /// A wheel tick that cannot move the preview (content fits the viewport,
    /// or already at the top) is a no-op and must NOT disarm the link
    /// auto-anchor.
    #[tokio::test(flavor = "multi_thread")]
    async fn noop_preview_wheel_keeps_autoscroll_armed() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use ratatui::crossterm::event::{KeyModifiers, MouseEvent, MouseEventKind};

        let vault = crate::test_support::temp_vault("qp-noop-wheel").await;
        vault.validate_and_init().await.unwrap();
        // Short note: the preview content fits the half-height viewport.
        vault
            .create_note(&VaultPath::note_path_from("/short.md"), "#todo only line")
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_active_query("#todo".to_string());
        settle(&mut panel).await;
        panel.step(Step::Toggle);
        let theme = crate::settings::themes::Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(40, 30)).unwrap();
        terminal
            .draw(|f| panel.render(f, f.area(), &theme, true))
            .unwrap();
        assert_eq!(panel.preview.scroll_max(), 0, "content fits the viewport");

        let preview = panel.list.content_rect();
        let down = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: preview.x + 1,
            row: preview.y + 1,
            modifiers: KeyModifiers::NONE,
        };
        panel.handle_mouse(&down, &tx);
        assert!(
            panel.preview.is_anchored(),
            "no-op wheel tick must not disarm the auto-anchor"
        );
    }

    /// Editing the query by keystroke moves the needle highlights, so a
    /// wheel-scrolled Context preview hands the scroll back to the
    /// auto-anchor.
    #[tokio::test(flavor = "multi_thread")]
    async fn query_keystroke_rearms_preview_autoscroll() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

        let vault = crate::test_support::temp_vault("qp-rearm").await;
        vault.validate_and_init().await.unwrap();
        let mut body = String::from("#todo first line\n");
        for i in 0..40 {
            body.push_str(&format!("line {}\n", i));
        }
        vault
            .create_note(&VaultPath::note_path_from("/long.md"), &body)
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_active_query("#todo".to_string());
        settle(&mut panel).await;
        panel.step(Step::Toggle);
        // Simulate a user-owned scroll.
        panel.preview.force_user_scrolled();

        panel.handle_key(&KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE), &tx);
        assert_eq!(panel.active_query(), "#todox");
        assert!(
            panel.preview.is_anchored(),
            "a query edit must re-arm the preview auto-anchor"
        );
    }

    /// A wheel over the Context preview consumes the event without reaching
    /// the engine, but must still dismiss an open autocomplete popup (the
    /// any-mouse-interaction-dismisses rule).
    #[tokio::test(flavor = "multi_thread")]
    async fn preview_wheel_closes_autocomplete_popup() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use ratatui::crossterm::event::{
            KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind,
        };

        let vault = crate::test_support::temp_vault("qp-wheel-popup").await;
        vault.validate_and_init().await.unwrap();
        let mut body = String::from("#todo first line\n");
        for i in 0..40 {
            body.push_str(&format!("line {}\n", i));
        }
        vault
            .create_note(&VaultPath::note_path_from("/long.md"), &body)
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_active_query("#todo".to_string());
        settle(&mut panel).await;
        panel.step(Step::Toggle);
        let theme = crate::settings::themes::Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(40, 30)).unwrap();
        terminal
            .draw(|f| panel.render(f, f.area(), &theme, true))
            .unwrap();
        let preview = panel.list.content_rect();
        assert!(!preview.is_empty());

        // Type ` #` to open the hashtag autocomplete popup (the note's #todo
        // tag is a suggestion), draining the async suggestion load.
        for ch in [' ', '#'] {
            panel.handle_key(&KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE), &tx);
            for _ in 0..30 {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                panel.list.poll();
            }
        }
        assert!(panel.list.autocomplete_is_open(), "popup open after `#`");

        let wheel = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: preview.x + 1,
            row: preview.y + 1,
            modifiers: KeyModifiers::NONE,
        };
        panel.handle_mouse(&wheel, &tx);
        assert!(
            !panel.list.autocomplete_is_open(),
            "wheel over the preview must dismiss the popup"
        );
    }

    /// A fast double-click on a result opens the note — the same
    /// `OpenPath` that `o` sends.
    #[tokio::test(flavor = "multi_thread")]
    async fn double_click_on_a_result_opens_it() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let vault = crate::test_support::temp_vault("qp-double-click").await;
        vault.validate_and_init().await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("/hit.md"), "#todo body")
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_active_query("#todo".to_string());
        settle(&mut panel).await;
        let theme = crate::settings::themes::Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(40, 30)).unwrap();
        terminal
            .draw(|f| panel.render(f, f.area(), &theme, true))
            .unwrap();
        let (x, y) = crate::test_support::find_text(terminal.backend().buffer(), "hit")
            .expect("result row drawn");
        let press = match crate::test_support::mouse_down_at(x, y) {
            crate::components::events::InputEvent::Mouse(m) => m,
            _ => unreachable!(),
        };
        panel.handle_mouse(&press, &tx);
        panel.handle_mouse(&press, &tx);
        let opened = crate::test_support::drain(&mut rx)
            .into_iter()
            .any(|e| matches!(e, AppMessage::OpenPath { .. }));
        assert!(opened, "a double-click opens the result");
        assert!(
            panel.preview.is_collapsed(),
            "and does not toggle the preview"
        );
    }

    /// A broken `.kimun/synonyms.toml` makes the search fail: the panel
    /// names the file instead of showing "No results".
    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_search_shows_its_reason_instead_of_no_results() {
        let vault = crate::test_support::temp_vault("qp-synonyms-render").await;
        vault.validate_and_init().await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("/hit.md"), "#todo body")
            .await
            .unwrap();
        crate::test_support::break_synonyms(&vault);
        let mut panel = make_panel(vault);
        panel.set_active_query("#todo".to_string());
        settle(&mut panel).await;
        let buf = draw(&mut panel, 80, 20);
        assert!(
            crate::test_support::find_text(&buf, "synonyms.toml").is_some(),
            "the reason names the file"
        );
        assert!(crate::test_support::find_text(&buf, "No results").is_none());
    }

    /// In full-expand, a click on the fixed title header collapses the view
    /// (mirroring Enter); clicks elsewhere are swallowed (the list under the
    /// content is not rendered).
    #[tokio::test(flavor = "multi_thread")]
    async fn full_expand_header_click_collapses() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

        let vault = crate::test_support::temp_vault("qp-header-click").await;
        vault.validate_and_init().await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("/long.md"), "#todo body")
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_active_query("#todo".to_string());
        settle(&mut panel).await;
        // Collapsed -> Context -> Full.
        panel.step(Step::Toggle);
        panel.step(Step::Toggle);
        assert!(panel.is_full_expanded());
        let theme = crate::settings::themes::Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(40, 30)).unwrap();
        terminal
            .draw(|f| panel.render(f, f.area(), &theme, true))
            .unwrap();
        let header = panel.preview.full_header_rect();
        assert!(!header.is_empty(), "header rect recorded in full mode");

        let click = |x: u16, y: u16| MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        };

        // A click below the header (over the content) is swallowed.
        panel.handle_mouse(&click(header.x + 1, header.y + 3), &tx);
        assert!(panel.is_full_expanded(), "content click must not collapse");

        // A click on the header collapses, like Enter.
        panel.handle_mouse(&click(header.x + 1, header.y), &tx);
        assert!(!panel.is_full_expanded());
        assert!(panel.preview.is_collapsed());
    }

    /// Deliberate unification (preview-pane `Highlight` seam): FIND's Full
    /// preview now auto-anchors on the first needle match, like the Context
    /// preview and the Ask Sources range variant already did. Previously Full
    /// was the one render path that ignored the anchor and always opened at
    /// the top; mirrors `ask_sources.rs`'s
    /// `full_preview_anchors_scroll_to_the_highlighted_section`.
    #[tokio::test(flavor = "multi_thread")]
    async fn full_preview_anchors_scroll_to_first_needle_match() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let vault = crate::test_support::temp_vault("qp-full-anchor").await;
        vault.validate_and_init().await.unwrap();
        // The needle is deep enough that anchoring scrolls past the top (the
        // "two lines of context above the match" rule needs room above it).
        let mut body = String::new();
        for i in 0..8 {
            body.push_str(&format!("line{i}\n"));
        }
        body.push_str("#todo widget line\n");
        for i in 0..8 {
            body.push_str(&format!("tail{i}\n"));
        }
        vault
            .create_note(&VaultPath::note_path_from("/long.md"), &body)
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        panel.set_active_query("#todo".to_string());
        settle(&mut panel).await;
        assert!(panel.list.selected_row().is_some());

        // Collapsed -> Context -> Full.
        panel.step(Step::Toggle);
        panel.step(Step::Toggle);
        assert!(panel.is_full_expanded());

        let theme = crate::settings::themes::Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(40, 6)).unwrap();
        terminal
            .draw(|f| panel.render(f, f.area(), &theme, true))
            .unwrap();

        assert!(
            panel.preview.scroll_offset() > 0,
            "Full preview anchors on the first needle match, offset={}",
            panel.preview.scroll_offset()
        );
    }

    /// Every expand-state change must drop the recorded content regions: the
    /// event loop drains queued events between renders, so a mouse event in
    /// the same batch as the toggle must not be routed against rects from
    /// the previous frame's content view.
    #[tokio::test(flavor = "multi_thread")]
    async fn toggling_expand_clears_stale_content_regions() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let vault = crate::test_support::temp_vault("qp-stale-regions").await;
        vault.validate_and_init().await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("/long.md"), "#todo body")
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        panel.set_active_query("#todo".to_string());
        settle(&mut panel).await;
        let theme = crate::settings::themes::Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(40, 30)).unwrap();

        // Render in Full so both regions are recorded.
        panel.step(Step::Toggle);
        panel.step(Step::Toggle);
        terminal
            .draw(|f| panel.render(f, f.area(), &theme, true))
            .unwrap();
        assert!(!panel.list.content_rect().is_empty());
        assert!(!panel.preview.full_header_rect().is_empty());

        // Toggle (Full -> Collapsed) WITHOUT a render in between — as when
        // Enter and a mouse event are drained in the same batch.
        panel.step(Step::Toggle);
        assert!(
            panel.list.content_rect().is_empty(),
            "stale content rect must not survive a state change"
        );
        assert!(
            panel.preview.full_header_rect().is_empty(),
            "stale header rect must not survive a state change"
        );
    }

    /// A static query (no `{note}`) must survive navigation: `set_note` leaves
    /// its query template untouched and does NOT reload the engine.
    // Multi-thread flavour: the engine drives the source load on a spawned
    // task, and `search_notes` awaits a sqlite pool that needs the IO driver
    // (a current-thread runtime only advances the spawned task on `yield_now`).
    #[tokio::test(flavor = "multi_thread")]
    async fn static_query_survives_navigation() {
        let vault = crate::test_support::temp_vault("nav-static").await;
        vault.validate_and_init().await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("/a.md"), "alpha #todo")
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        panel.set_active_query("#todo".to_string());
        settle(&mut panel).await;
        assert_eq!(panel.list.visible_rows().len(), 1);

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_note(VaultPath::note_path_from("x.md"), tx);

        // Query template untouched (not reset to <{note}); a static query is
        // not reloaded, so it is not in a loading state.
        assert_eq!(panel.active_query(), "#todo");
        assert!(!panel.list.is_loading());
        settle(&mut panel).await;
        assert_eq!(panel.list.visible_rows().len(), 1); // results untouched
    }

    /// A `{note}` query re-runs on navigation: `set_note` resolves `{note}`
    /// against the new note and reloads, so results follow the open note.
    #[tokio::test(flavor = "multi_thread")]
    async fn note_variable_query_reruns_on_navigation() {
        let vault = crate::test_support::temp_vault("nav-var").await;
        vault.validate_and_init().await.unwrap();
        // `target` is linked from `linker`; opening `target` should surface
        // `linker` as a backlink.
        vault
            .create_note(&VaultPath::note_path_from("/target.md"), "I am the target")
            .await
            .unwrap();
        vault
            .create_note(&VaultPath::note_path_from("/linker.md"), "see [[target]]")
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        // The panel starts empty (LINKS owns backlinks); type the backlinks
        // query to exercise the `{note}` re-resolution machinery.
        assert_eq!(panel.active_query(), "");
        panel.list.set_query(DEFAULT_QUERY);

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        panel.set_note(VaultPath::note_path_from("/target.md"), tx);
        settle(&mut panel).await;

        // The `{note}` query resolved against `target` and found the backlink.
        assert!(
            panel
                .list
                .visible_rows()
                .iter()
                .any(|e| e.filename.contains("linker")),
            "expected linker as a backlink, got {:?}",
            panel
                .list
                .visible_rows()
                .iter()
                .map(|e| e.filename.clone())
                .collect::<Vec<_>>()
        );
    }

    /// Navigating to a different `{note}` re-resolves and changes results.
    #[tokio::test(flavor = "multi_thread")]
    async fn note_variable_query_changes_with_note() {
        let vault = crate::test_support::temp_vault("nav-var2").await;
        vault.validate_and_init().await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("/a.md"), "I am a")
            .await
            .unwrap();
        vault
            .create_note(&VaultPath::note_path_from("/b.md"), "I am b")
            .await
            .unwrap();
        vault
            .create_note(&VaultPath::note_path_from("/links_a.md"), "see [[a]]")
            .await
            .unwrap();
        let mut panel = make_panel(vault);
        panel.list.set_query(DEFAULT_QUERY);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        panel.set_note(VaultPath::note_path_from("/a.md"), tx.clone());
        settle(&mut panel).await;
        assert!(
            panel
                .list
                .visible_rows()
                .iter()
                .any(|e| e.filename.contains("links_a"))
        );

        panel.set_note(VaultPath::note_path_from("/b.md"), tx);
        settle(&mut panel).await;
        assert!(
            !panel
                .list
                .visible_rows()
                .iter()
                .any(|e| e.filename.contains("links_a")),
            "b has no backlinks, expected empty"
        );
    }
}
