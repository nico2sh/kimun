//! The **note picker** (M6 G4): one component for choosing a note, in the
//! window's modal slot. Two doors open it:
//!
//! - the **finder** (`OpenNote` chord, leader `f f`): every note, most
//!   recently changed first, fuzzy-ranked as you type, with a `Create:` row
//!   for whatever was typed (`FileFinderProvider`);
//! - the **link chooser**: a followed link that several notes answer to
//!   lists every one of them, narrowed by what you type
//!   (`LinkResultsProvider`);
//! - the **search browser** (`SearchNotes` chord, leader `f g` / `f r`, a
//!   followed `#tag`): the vault's query search, with a preview column
//!   ([`super::search`], M7b G4) and a sort chip ([`super::sort`], M7b G7);
//! - the **saved searches** (`OpenSavedSearches` chord, leader `f s`): the
//!   workspace's saved searches under the virtual Backlinks entry, run in
//!   FIND ([`super::saved_searches`], M7b G6).
//!
//! The picker is generic over its row ([`PickerRow`]): notes for the first
//! three doors, saved searches for the last; the input, keys, list and
//! dialog are one.
//!
//! **State.** The rows, their order, the `Create:` row and the selection are
//! the logic [`ListCore`]'s, as in FILES; the sources load and rank off the
//! UI thread and a newer query's rows replace an older one's (the core's
//! generation guard). The query lives in the kit's [`InputState`]. Rows are
//! drawn like FILES' rows ([`entry_row`]) in a virtualised list.
//!
//! **Keys.** Typing filters; Up/Down move the selection; Enter chooses it;
//! Escape closes the picker and gives the keyboard back to its opener. The
//! finder's own chord closes it too (the modal host's toggle).
//!
//! **Pointer** ([`ClickPolicy`]). A click chooses a row as Enter does,
//! under the pointing hand — except in the search browser, whose selection
//! drives the preview: there a click selects and a double-click opens the
//! row it hits. While a `Create:` runs no row can be chosen (no hand).
//!
//! **Choosing** is the logic's rule (`picker_open`): a note opens through the
//! note session (the open note is saved first), and `Create:` makes the note
//! through core before opening it. A create that fails keeps the picker open
//! and says why; the next keystroke clears it.

use std::sync::Arc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{
    Delete, Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp, Position,
};
use gpui_kit::component::window_paddings;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, ClickEvent, Context, Div, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, ScrollStrategy, SharedString, Stateful,
    StatefulInteractiveElement as _, StyleRefinement, Styled as _, Subscription,
    UniformListScrollHandle, WeakEntity, Window, div, rems, uniform_list,
};
use kimun_core::NoteVault;
use kimun_core::nfs::{NoteEntryData, VaultPath};
use kimun_core::note::NoteContentData;
use kimun_notes::logic::file_ops::{self, NewEntryKind};
use kimun_notes::logic::files::FileListEntry;
use kimun_notes::logic::layout::Panel;
use kimun_notes::logic::list::{Filter, ListCore, ListRow, ListSetup, RowSource};
use kimun_notes::logic::message::SortTarget;
use kimun_notes::logic::message::redraw_callback;
use kimun_notes::logic::nav::DrawerView;
use kimun_notes::logic::pickers::{
    FileFinderProvider, LinkResultsProvider, PickerOpen, picker_open,
};
use kimun_notes::logic::query::{QueryContext, emphasis_needles, error_reason, resolve_query};
use kimun_notes::logic::sort::{SortField, SortOrder, order_of_query, query_with_sort};
use kimun_notes::settings::themes::Theme;

use super::Workspace;
use super::files::{ClickPolicy, ClickRows, entry_row, with_click_cursor};
use super::ingest_entry::{INGEST_PLACEHOLDER, IngestChoice, ingest_choice};
use super::input_autocomplete::{InputAutocomplete, QueryFieldOwner, popup_keys, show, watch};
use super::modal::{self, ModalKind, Slot};
use super::note::OpenAt;
use super::query_tools::{QueryToolIds, QueryTools};
use super::search::SearchPreview;
use super::sort::{chip_label, sort_chip};
use crate::theme;

/// Element ids, for tests.
pub(crate) const PICKER_ID: &str = "note-picker";
pub(crate) const PICKER_INPUT_ID: &str = "note-picker-input";
pub(crate) const PICKER_LIST_ID: &str = "note-picker-list";
pub(crate) const PICKER_ERROR_ID: &str = "note-picker-error";
pub(crate) const QUERY_ERROR_ID: &str = "note-picker-query-error";
pub(crate) const HELP_BUTTON_ID: &str = "note-picker-help";
pub(crate) const BUILD_BUTTON_ID: &str = "note-picker-build";
/// The line under the field: what the list shows, then the sort and help.
pub(crate) const PICKER_SUMMARY_ID: &str = "note-picker-summary";
pub(crate) const SAVE_BUTTON_ID: &str = "note-picker-save";
/// The search browser's button carrying its query to the FIND view.
pub(crate) const TO_FIND_BUTTON_ID: &str = "note-picker-to-find";
pub(crate) const PICKER_DELETE_ID: &str = "note-picker-delete";
pub(crate) const BROWSER_SORT_ID: &str = "note-picker-sort";
pub(crate) const BROWSER_COLLECTION_ID: &str = "note-picker-collection";

/// The picker's width, in rems.
const WIDTH_REMS: f32 = 36.;
/// The list's height, in rems: about seven rows.
const LIST_REMS: f32 = 20.;

/// The saved searches' teaching line, shown while nothing is saved.
pub(crate) const SAVED_EMPTY_ID: &str = "saved-searches-empty";

/// How to make a saved search: `chord` is the
/// `SaveCurrentQuery` chord, when bound.
pub(crate) fn saved_empty_text(chord: Option<&str>) -> String {
    match chord {
        Some(chord) => {
            format!("No saved searches yet. In Find, press {chord} or choose Save… to keep one.")
        }
        None => "No saved searches yet. In Find, choose Save… to keep one.".to_string(),
    }
}
/// The search browser's width, in rems: results and preview side by side.
const SEARCH_WIDTH_REMS: f32 = 64.;
/// Below this window width (rems) the preview goes under the results.
const SEARCH_NARROW_REMS: f32 = 52.;
/// The results' width beside the preview, in rems.
const SEARCH_LIST_REMS: f32 = 24.;
/// What the search browser's window keeps clear of its body (results and
/// preview), in rems: the dialog's margins and padding (4), the query row
/// and its gap (2.5), the summary row under it (1.5), room for both error
/// rows (3.5) and slack.
const SEARCH_CHROME_REMS: f32 = 13.5;
/// The search browser's body height bounds, in rems: never squashed below
/// a few rows, never taller than reading needs on a big screen.
const SEARCH_MIN_BODY_REMS: f32 = 6.;
const SEARCH_MAX_BODY_REMS: f32 = 44.;
/// The results' share of the body when the preview is under them (narrow
/// window).
const SEARCH_STACKED_LIST_SHARE: f32 = 0.4;

/// The `Open in FIND` button's tooltip: what it does (FIND's own title, as
/// the registry has it: the view may sit on either side), and the chord that
/// does it.
fn to_find_tooltip(cx: &gpui_kit::App) -> SharedString {
    let title = kimun_notes::logic::view_registry::spec(DrawerView::Find).title;
    super::chrome::tooltip_with_chord(
        &format!("Open in {title}"),
        &kimun_notes::logic::actions::ActionShortcuts::OpenQueryInSidebar,
        cx,
    )
}

/// The search browser's body height, in rems, in a window whose usable
/// height is `window_rems`: all of it but the dialog's chrome, within
/// [`SEARCH_MIN_BODY_REMS`]..=[`SEARCH_MAX_BODY_REMS`].
pub(crate) fn search_body_rems(window_rems: f32) -> f32 {
    (window_rems - SEARCH_CHROME_REMS).clamp(SEARCH_MIN_BODY_REMS, SEARCH_MAX_BODY_REMS)
}

/// A picker row's element id: its path (or the one `Create:` row), never
/// its position.
pub(crate) fn picker_row_id(row: &FileListEntry) -> SharedString {
    match row {
        FileListEntry::CreateNote { .. } => "note-picker-create".into(),
        other => format!("note-picker-row:{}", other.path()).into(),
    }
}

/// Which door opened the picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PickerKind {
    /// Every note, and `Create:`.
    Finder,
    /// The notes a followed link names; the pick opens where `at` says
    /// (a new tab for a follow from a facet view, ADR-0061; where the Link
    /// menu item says for a pick there).
    Links { at: OpenAt },
    /// The vault's query search, with a preview (the search browser).
    Search,
    /// The workspace's saved searches (rows: [`SearchItem`](kimun_notes::logic::saved_search::SearchItem)).
    SavedSearches,
    /// The note an Ask ingest reads, or a typed URL (`ingest_entry`).
    Ingest,
}

/// A row the picker lists: its identity, how it is drawn, and what
/// choosing it does.
pub(crate) trait PickerRow: ListRow + Clone + 'static {
    /// The row's element id: from what it stands for, never its position.
    fn element_id(&self) -> SharedString;
    /// The row as the list draws it (the picker adds the pointer handling).
    fn render_row(&self, selected: bool, t: &Theme) -> Stateful<Div>;
    /// How typing narrows the rows the source loaded: the source's own
    /// order (its load runs the query) unless a row type ranks locally.
    fn filter() -> Filter<Self> {
        Filter::SourceOrder
    }
    /// The note the search browser's preview shows for the row.
    fn preview_path(&self) -> Option<VaultPath> {
        None
    }
    /// The row choosing resolves to among the picker's rows: a `Create:`
    /// row for a name a listed note has is that note's row (it opens, never
    /// asks to be made again). Every other row is itself.
    fn resolved_among(&self, _rows: &[Self]) -> Self
    where
        Self: Clone,
    {
        self.clone()
    }
    /// The name Delete removes the row by (a saved search; never its
    /// virtual Backlinks entry), if it can go.
    fn deletable_name(&self) -> Option<&str> {
        None
    }
    /// Enter (or a click, by the picker's click policy) on the row, opened
    /// by `kind`; `emphasis`
    /// is the query's needles (search browser). True when the picker must
    /// wait (busy) for what started.
    fn choose(
        &self,
        kind: PickerKind,
        emphasis: Option<Vec<String>>,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> bool;
}

impl PickerRow for FileListEntry {
    fn resolved_among(&self, rows: &[Self]) -> Self {
        self.resolve_create_among(rows)
    }

    fn element_id(&self) -> SharedString {
        picker_row_id(self)
    }

    fn render_row(&self, selected: bool, t: &Theme) -> Stateful<Div> {
        entry_row(self.element_id(), self, selected, true, None, t)
    }

    fn preview_path(&self) -> Option<VaultPath> {
        match self {
            FileListEntry::Note { path, .. } => Some(path.clone()),
            _ => None,
        }
    }

    fn choose(
        &self,
        kind: PickerKind,
        emphasis: Option<Vec<String>>,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> bool {
        match (kind, picker_open(self)) {
            (PickerKind::Search, PickerOpen::Open(path)) => {
                workspace.search_open(path, emphasis, window, cx)
            }
            (PickerKind::Ingest, PickerOpen::Open(path)) => {
                workspace.ingest_note(path, window, cx);
                false
            }
            // The ingest list offers no `Create:` row.
            (PickerKind::Ingest, PickerOpen::Create(_)) => false,
            (PickerKind::Links { at }, PickerOpen::Open(path)) if at != OpenAt::Here => {
                workspace.close_modal(window, cx);
                workspace.focus_panel(Panel::Editor, window, cx);
                workspace.open_note_at(path, at, cx);
                false
            }
            (_, open) => workspace.picker_chose(open, window, cx),
        }
    }
}

/// What the search browser adds to the picker: the preview column and what
/// the query's variables resolve against (the open note).
pub(crate) struct SearchParts {
    pub(crate) preview: Entity<SearchPreview>,
    pub(crate) context: QueryContext,
}

/// The picker's view. See the module docs.
pub(crate) struct NotePicker<R: PickerRow = FileListEntry> {
    kind: PickerKind,
    core: ListCore<R>,
    pub(crate) input: Entity<InputState>,
    /// `#label`, `<note` and `?saved` completion under the field: the finder
    /// and the search browser have it (the TUI's note browser does), the
    /// link chooser and the saved-search list do not.
    ac: Option<InputAutocomplete>,
    scroll: UniformListScrollHandle,
    workspace: WeakEntity<Workspace>,
    /// Why the last `Create:` failed; cleared by the next keystroke.
    error: Option<SharedString>,
    /// A `Create:` is running: Enter and Escape wait for it.
    busy: bool,
    /// The search browser's preview and query context.
    search: Option<SearchParts>,
    /// The query's emphasis needles (search browser), made once per query.
    needles: Arc<[String]>,
    _input_events: Subscription,
    _caret_events: Subscription,
}

impl<R: PickerRow> NotePicker<R> {
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is distinct context; a parameter struct would only move the list"
    )]
    fn new(
        kind: PickerKind,
        source: Arc<dyn RowSource<R>>,
        query: String,
        search: Option<SearchParts>,
        redraw: kimun_notes::logic::message::Notifier,
        vault: Option<Arc<NoteVault>>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Suggestions complete query syntax (`#tag`, `<note`), which only the
        // search browser has: the finder is a free-text fuzzy search.
        let ac = vault
            .filter(|_| matches!(kind, PickerKind::Search))
            .map(|vault| InputAutocomplete::new(vault, redraw.clone()));
        let placeholder = match kind {
            PickerKind::Finder => "Find a note, or name a new one",
            PickerKind::Links { .. } => "Filter the matches",
            PickerKind::Search => "Search notes: words, #tag, <note, prop:key=value",
            PickerKind::SavedSearches => "Filter by name or number",
            PickerKind::Ingest => INGEST_PLACEHOLDER,
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(query.clone())
        });
        let input_events = cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                // An accept's own edit was handled by the accept.
                let typed = match this.ac.as_mut() {
                    Some(ac) => ac.on_change(input.read(cx)),
                    None => true,
                };
                if typed {
                    let query = input.read(cx).value().to_string();
                    this.set_query(query, cx);
                }
            }
        });
        // A caret move can leave the trigger: look again.
        let caret_events = watch(&input, window, cx);
        let needles = Self::needles_of(search.as_ref(), &query);
        let setup = ListSetup {
            query,
            filter: R::filter(),
            ..ListSetup::default()
        };
        Self {
            kind,
            core: ListCore::new(source, redraw, setup),
            input,
            ac,
            scroll: UniformListScrollHandle::new(),
            workspace,
            error: None,
            busy: false,
            search,
            needles,
            _input_events: input_events,
            _caret_events: caret_events,
        }
    }

    /// The needles `query` implies, resolved against the open note first so
    /// `{note}` never leaks (search browser only).
    fn needles_of(search: Option<&SearchParts>, query: &str) -> Arc<[String]> {
        match search {
            Some(search) => emphasis_needles(&resolve_query(query, &search.context)).into(),
            None => Arc::from([]),
        }
    }

    /// The preview's entity (tests).
    #[cfg(test)]
    pub(crate) fn preview(&self) -> Option<Entity<SearchPreview>> {
        self.search.as_ref().map(|s| s.preview.clone())
    }

    /// The query's needles (tests).
    #[cfg(test)]
    pub(crate) fn needles(&self) -> Vec<String> {
        self.needles.to_vec()
    }

    /// Point the preview at the selected note (none for `Create:` or no
    /// selection). Cheap when nothing changed.
    fn sync_preview(&self, cx: &mut Context<Self>) {
        let Some(search) = self.search.as_ref() else {
            return;
        };
        let path = self.core.selected_row().and_then(R::preview_path);
        let needles = self.needles.clone();
        search
            .preview
            .update(cx, |preview, cx| preview.show(path, needles, cx));
    }

    /// The rows shown, top first (tests).
    #[cfg(test)]
    pub(crate) fn rows(&self) -> Vec<R> {
        self.core.visible_rows().into_iter().cloned().collect()
    }

    /// Whether the rows for the current query have landed (tests).
    #[cfg(test)]
    pub(crate) fn is_loading(&self) -> bool {
        self.core.is_loading()
    }

    /// Why the current load listed nothing, when its source failed (tests).
    #[cfg(test)]
    pub(crate) fn load_error(&self) -> Option<&str> {
        self.core.load_error()
    }

    /// The query typed (tests).
    #[cfg(test)]
    pub(crate) fn query(&self) -> &str {
        self.core.query()
    }

    /// The suggestions under the field, top first (tests).
    #[cfg(test)]
    pub(crate) fn suggested(&self) -> Vec<String> {
        self.ac.as_ref().map(|ac| ac.shown()).unwrap_or_default()
    }

    /// The row Enter would choose (tests).
    #[cfg(test)]
    pub(crate) fn selected(&self) -> Option<R> {
        self.core.selected_row().cloned()
    }

    /// The error the picker shows (tests).
    #[cfg(test)]
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Apply what the load delivered (on the redraw it sends).
    pub(crate) fn poll(&mut self, cx: &mut Context<Self>) {
        // Suggestions for the field may have landed too.
        if self.ac.is_some() {
            cx.notify();
        }
        let polled = self.core.poll();
        if polled.changed {
            if polled.restarted {
                // The search browser starts on the best result: Enter opens
                // it; `Create:` is one Up away.
                if self.kind == PickerKind::Search
                    && self.core.leading().is_some()
                    && self.core.match_count() > 0
                    && self.core.selected() == Some(0)
                {
                    self.core.move_selection(Some(1));
                }
                self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
            self.seed_saved_search();
            self.sync_preview(cx);
            cx.notify();
        }
    }

    /// The saved searches' quick select (the TUI modal's ranking, made one
    /// step): a filter puts the best match — the search numbered as typed,
    /// else the first name that holds it — under Enter; an empty filter
    /// the Backlinks entry on top.
    fn seed_saved_search(&mut self) {
        if self.kind != PickerKind::SavedSearches {
            return;
        }
        let leading = usize::from(self.core.leading().is_some());
        let pos = if self.core.query().trim().is_empty() || self.core.match_count() == 0 {
            0
        } else {
            leading
        };
        if self.core.visible_len() > pos {
            self.core.move_selection(Some(pos));
        }
    }

    /// A sort dialog pick (search browser): the query's order directive
    /// becomes `field` / `order` and the rows load again. On the empty
    /// query the recent notes take that order. A property sort with no key
    /// changes nothing.
    pub(crate) fn apply_sort(
        &mut self,
        field: &SortField,
        order: SortOrder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.core.query().to_string();
        let Some(sorted) = query_with_sort(&query, field, order) else {
            return;
        };
        if sorted == query {
            return;
        }
        self.apply_query(sorted, window, cx);
    }

    /// Put `query` in the field and run it (a sort, the query builder): what
    /// was being completed is gone.
    pub(crate) fn apply_query(
        &mut self,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // `set_value` reports no change: the query runs here.
        if let Some(ac) = self.ac.as_mut() {
            ac.close();
        }
        self.input
            .update(cx, |input, cx| input.set_value(query.clone(), window, cx));
        self.set_query(query, cx);
    }

    /// The search browser's sort chip: the query's order, or "Unsorted" on
    /// the recent notes.
    fn render_sort_chip(&self, cx: &mut Context<Self>) -> impl IntoElement + use<R> {
        let query = self.core.query();
        let label = if query.trim().is_empty() {
            SharedString::from("Unsorted")
        } else {
            let (field, order) = order_of_query(query);
            chip_label(&field, order)
        };
        sort_chip(BROWSER_SORT_ID, label, &theme::current(cx))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                // After this update: the dialog reads the browser's query.
                let workspace = this.workspace.clone();
                window.defer(cx, move |window, cx| {
                    workspace
                        .update(cx, |workspace, cx| {
                            workspace.open_sort(SortTarget::Browser, window, cx)
                        })
                        .ok();
                });
            }))
            .test_support()
    }

    /// Load the rows again (a saved search was deleted).
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.core.reload();
        cx.notify();
    }

    fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.error = None;
        self.needles = Self::needles_of(self.search.as_ref(), &query);
        self.core.set_query(query);
        self.seed_saved_search();
        self.reveal_selection();
        self.sync_preview(cx);
        cx.notify();
    }

    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        if down {
            self.core.select_next();
        } else {
            self.core.select_prev();
        }
        self.reveal_selection();
        self.sync_preview(cx);
        cx.notify();
    }

    fn reveal_selection(&self) {
        if let Some(pos) = self.core.selected() {
            self.scroll.scroll_to_item(pos, ScrollStrategy::Nearest);
        }
    }

    /// A `Create:` started (`true`) or failed with `error`.
    pub(crate) fn set_busy(&mut self, busy: bool, error: Option<String>, cx: &mut Context<Self>) {
        self.busy = busy;
        self.error = error.map(Into::into);
        cx.notify();
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.busy
    }

    /// Enter (or a click on a row, by the picker's policy): choose the
    /// selected row.
    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.kind == PickerKind::Ingest {
            let typed = self.input.read(cx).value().to_string();
            match ingest_choice(&typed) {
                IngestChoice::Nothing => return,
                IngestChoice::Url(arg) => {
                    self.workspace
                        .update(cx, |workspace, cx| workspace.ingest_start(arg, window, cx))
                        .ok();
                    return;
                }
                IngestChoice::Pick => {}
            }
        }
        let Some(row) = self.core.selected_row() else {
            return;
        };
        let row = row.resolved_among(self.core.rows());
        let emphasis = (!self.needles.is_empty()).then(|| self.needles.to_vec());
        let kind = self.kind;
        let creating = self
            .workspace
            .update(cx, |workspace, cx| {
                row.choose(kind, emphasis, workspace, window, cx)
            })
            .unwrap_or(false);
        if creating {
            self.set_busy(true, None, cx);
        }
    }

    /// What a click on a row does here: the search browser's selection
    /// drives its preview, so a click selects and a double-click opens;
    /// every other picker chooses on a click.
    fn click_policy(&self) -> ClickPolicy {
        match self.kind {
            PickerKind::Search => ClickPolicy::Select,
            PickerKind::Finder
            | PickerKind::Links { .. }
            | PickerKind::SavedSearches
            | PickerKind::Ingest => ClickPolicy::Open,
        }
    }

    /// Delete (the key or the button): ask before the selected row goes.
    fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(name) = self
            .core
            .selected_row()
            .and_then(|row| row.deletable_name())
            .map(str::to_string)
        else {
            return;
        };
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.ask_delete_saved_search(name, window, cx)
            })
            .ok();
    }

    /// The saved searches' footer: what Enter does, and `Delete…` for the
    /// selected search (disabled on the Backlinks entry, which is not one).
    fn render_saved_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let deletable = self
            .core
            .selected_row()
            .is_some_and(|row| row.deletable_name().is_some());
        let row = div()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(theme::muted(&theme::current(cx)))
            .child(div().flex_1().min_w_0().child("Enter runs it in FIND"))
            .child(
                Button::new(PICKER_DELETE_ID)
                    .ghost()
                    .xsmall()
                    .label("Delete…")
                    .tooltip(if deletable {
                        "Delete the selected search (Delete)"
                    } else {
                        "The Backlinks entry is built in"
                    })
                    .disabled(!deletable)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.delete_selected(window, cx)
                    })),
            );
        // With nothing saved yet (only the built-in Backlinks entry, and no
        // filter hiding any), say what a saved search is and how to make one.
        let nothing_saved = !self.core.is_loading()
            && self.core.query().trim().is_empty()
            && self
                .core
                .rows()
                .iter()
                .all(|row| row.deletable_name().is_none());
        let teach = nothing_saved.then(|| {
            let chord = crate::keymap::chord_label(
                cx,
                &kimun_notes::logic::actions::ActionShortcuts::SaveCurrentQuery,
            );
            div()
                .id(SAVED_EMPTY_ID)
                .test_support()
                .text_sm()
                .text_color(theme::muted(&theme::current(cx)))
                .child(saved_empty_text(chord.as_deref()))
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(teach)
            .child(row)
            .into_any_element()
    }

    fn render_note(&self, text: &'static str, cx: &gpui_kit::App) -> AnyElement {
        div()
            .px_3()
            .py_2()
            .text_sm()
            .text_color(theme::muted(&theme::current(cx)))
            .child(text)
            .into_any_element()
    }
}

/// A click on a row selects it (the preview follows), then chooses it as
/// Enter does (which waits while a `Create:` runs), under the picker's
/// policy.
impl<R: PickerRow> ClickRows for NotePicker<R> {
    fn select_row(&mut self, pos: usize, cx: &mut Context<Self>) {
        self.core.select(pos);
        self.sync_preview(cx);
        cx.notify();
    }

    fn activate_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose(window, cx);
    }
}

impl<R: PickerRow> QueryFieldOwner for NotePicker<R> {
    fn autocomplete_mut(&mut self) -> Option<&mut InputAutocomplete> {
        self.ac.as_mut()
    }

    fn field(&self) -> &Entity<InputState> {
        &self.input
    }

    fn accepted(&mut self, _: Option<String>, cx: &mut Context<Self>) {
        // The browser pins no saved-search name (FIND does).
        let query = self.input.read(cx).value().to_string();
        self.set_query(query, cx);
    }
}

impl<R: PickerRow> Render for NotePicker<R> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = theme::current(cx);
        let t = &*theme;
        let popup = show(self, t, window, cx);
        let count = self.core.visible_len();
        let selected = self.core.selected();
        let policy = self.click_policy();
        // Nothing can be chosen while a `Create:` runs: no pointing hand.
        let enabled = !self.busy;
        let list = if count > 0 {
            uniform_list(
                PICKER_LIST_ID,
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    // Only the visible rows are built, each from its row.
                    range
                        .filter_map(|pos| {
                            let row = this.core.visible_row(pos)?;
                            let element = with_click_cursor(
                                row.render_row(selected == Some(pos), &theme::current(cx)),
                                policy,
                                enabled,
                            )
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                this.click_policy().apply(event, this, pos, window, cx)
                            }))
                            .test_support();
                            Some(element.into_any_element())
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        } else if self.core.is_loading() {
            self.render_note("Loading…", cx)
        } else if let Some(reason) = self.core.load_error() {
            // The search itself failed (a broken `.kimun/synonyms.toml`):
            // say why instead of "No notes match".
            div()
                .px_3()
                .py_2()
                .text_sm()
                .text_color(theme::error(&theme::current(cx)))
                .child(SharedString::from(reason.to_string()))
                .into_any_element()
        } else {
            match self.kind {
                PickerKind::Finder if self.core.query().trim().is_empty() => {
                    self.render_note("No notes yet. Type a name to create one.", cx)
                }
                PickerKind::Search if self.core.query().trim().is_empty() => {
                    self.render_note("No recent notes. Type to search.", cx)
                }
                PickerKind::SavedSearches => self.render_note("No saved search matches", cx),
                PickerKind::Ingest if self.core.query().trim().is_empty() => {
                    self.render_note("No notes yet. Paste a URL to ingest.", cx)
                }
                _ => self.render_note("No notes match", cx),
            }
        };
        let (label, rows_label) = match self.kind {
            PickerKind::Finder => ("Find a note, or name a new one", "Notes"),
            PickerKind::Links { .. } => ("Filter the matching notes", "Notes"),
            PickerKind::Search => ("Search notes", "Notes"),
            PickerKind::SavedSearches => ("Filter the saved searches", "Saved searches"),
            PickerKind::Ingest => (INGEST_PLACEHOLDER, "Notes"),
        };
        let rows = div()
            .id("note-picker-rows")
            .role(Role::ListBox)
            .aria_label(rows_label)
            .child(list);
        let input = Input::new(&self.input)
            .id(PICKER_INPUT_ID)
            .aria_label(label);
        let (input_row, body) = match self.search.as_ref() {
            None => (
                input.into_any_element(),
                rows.h(rems(LIST_REMS)).into_any_element(),
            ),
            Some(search) => {
                let to_find = Button::new(TO_FIND_BUTTON_ID)
                    .ghost()
                    .xsmall()
                    .icon(crate::workspace::rail_icon(DrawerView::Find))
                    .tooltip(to_find_tooltip(cx))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        let query = this.input.read(cx).value().to_string();
                        this.workspace
                            .update(cx, |workspace, cx| {
                                workspace.open_browser_query_in_find(query, window, cx)
                            })
                            .ok();
                    }))
                    .into_any_element();
                let to_collection = Button::new(BROWSER_COLLECTION_ID)
                    .ghost()
                    .xsmall()
                    .icon(super::find::COLLECTION_ICON)
                    .accessibility_label(super::find::COLLECTION_LABEL)
                    .tooltip(super::chrome::tooltip_with_chord(
                        super::find::COLLECTION_LABEL,
                        &kimun_notes::logic::actions::ActionShortcuts::OpenQueryAsCollection,
                        cx,
                    ))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        let query = this.input.read(cx).value().to_string();
                        // The busy check reads this picker: after this update.
                        this.workspace
                            .update(cx, |workspace, cx| {
                                workspace.with_window(cx, |workspace, window, cx| {
                                    workspace.open_browser_as_collection(query, window, cx)
                                })
                            })
                            .ok();
                    }))
                    .into_any_element();
                let tools = QueryTools {
                    ids: QueryToolIds {
                        build: BUILD_BUTTON_ID,
                        save: SAVE_BUTTON_ID,
                        help: HELP_BUTTON_ID,
                    },
                    chip: Some(self.render_sort_chip(cx).into_any_element()),
                    can_save: !self.core.query().trim().is_empty(),
                    busy: self.busy,
                    extras: vec![to_find, to_collection],
                    on_build: Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                        // The builder reads this field and whether the
                        // browser is busy: after this update.
                        this.workspace
                            .update(cx, |workspace, cx| {
                                workspace.with_window(cx, |workspace, window, cx| {
                                    workspace.open_query_builder(window, cx)
                                })
                            })
                            .ok();
                    })),
                    on_save: Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                        // The browser gives way to the dialog: after this update.
                        this.workspace
                            .update(cx, |workspace, cx| {
                                workspace.with_window(cx, |workspace, window, cx| {
                                    workspace.save_browser_query(window, cx)
                                })
                            })
                            .ok();
                    })),
                    on_help: Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.workspace
                            .update(cx, |workspace, cx| workspace.open_query_help(window, cx))
                            .ok();
                    })),
                }
                .render(cx);
                let (actions, meta) = tools;
                // What the list shows, the way FIND's bar says it.
                let summary: Option<SharedString> = if self.core.is_loading() {
                    None
                } else if self.core.query().trim().is_empty() {
                    Some("Recent notes".into())
                } else {
                    Some(super::files::note_count_text(count))
                };
                let input_row = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(input))
                            .child(actions),
                    )
                    .child(
                        div()
                            .id(PICKER_SUMMARY_ID)
                            .test_support()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_nowrap()
                                    .text_color(theme::muted(t))
                                    .children(summary),
                            )
                            .child(meta),
                    )
                    .into_any_element();
                // A cached view: rebuilt only when the preview itself changes.
                let preview = search
                    .preview
                    .clone()
                    .cached(StyleRefinement::default().size_full());
                let rem = window.rem_size();
                let narrow = window.viewport_size().width < rem * SEARCH_NARROW_REMS;
                // Most of the window's height (inside any client-side frame),
                // so the dialog grows with the window and fits a small one.
                let frame = window_paddings(window);
                let usable = window.viewport_size().height - frame.top - frame.bottom;
                let height = rem * search_body_rems(usable / rem);
                let pane = div()
                    .min_w_0()
                    .min_h_0()
                    .rounded_md()
                    .border_1()
                    .border_color(theme::divider(t))
                    .overflow_hidden()
                    .child(preview);
                let body = if narrow {
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .h(height)
                        .child(rows.h(height * SEARCH_STACKED_LIST_SHARE).flex_none())
                        .child(pane.flex_1())
                } else {
                    div()
                        .flex()
                        .items_stretch()
                        .gap_2()
                        .h(height)
                        .child(rows.w(rems(SEARCH_LIST_REMS)).flex_none())
                        .child(pane.flex_1())
                };
                (input_row, body.into_any_element())
            }
        };
        let query_error = match self.kind {
            PickerKind::Search => error_reason(self.core.query()),
            _ => None,
        };
        let footer = (self.kind == PickerKind::SavedSearches).then(|| self.render_saved_footer(cx));
        div()
            .id(PICKER_ID)
            .test_support()
            .flex()
            .flex_col()
            .gap_2()
            // The input's keys that mean something else here, taken before
            // the input sees them.
            // With suggestions open they have these keys first.
            .map(|el| popup_keys(el, cx))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.step(false, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.step(true, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &Enter, window, cx| {
                this.choose(window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if !this.busy {
                    this.workspace
                        .update(cx, |workspace, cx| workspace.close_modal(window, cx))
                        .ok();
                }
                cx.stop_propagation();
            }))
            // Delete: the selected saved search (the TUI modal's key; the
            // filter gives up its forward delete there, as in the TUI).
            .when(self.kind == PickerKind::SavedSearches, |picker| {
                picker.capture_action(cx.listener(|this, _: &Delete, window, cx| {
                    this.delete_selected(window, cx);
                    cx.stop_propagation();
                }))
            })
            .child(input_row)
            .children(popup)
            .child(body)
            .children(footer)
            .when_some(query_error, |picker, reason| {
                let text = query_problem(reason);
                picker.child(
                    div()
                        .id(QUERY_ERROR_ID)
                        .test_support()
                        .role(Role::Alert)
                        .aria_label(text.clone())
                        .text_sm()
                        .text_color(theme::error(t))
                        .child(text),
                )
            })
            .when_some(self.error.clone(), |picker, error| {
                picker.child(
                    div()
                        .id(PICKER_ERROR_ID)
                        .test_support()
                        .role(Role::Alert)
                        .aria_label(error.clone())
                        .text_sm()
                        .text_color(theme::error(t))
                        .child(error),
                )
            })
    }
}

/// What the search browser says about a query core cannot read: its
/// reason, as a sentence.
pub(crate) fn query_problem(reason: &str) -> SharedString {
    let mut chars = reason.chars();
    match chars.next() {
        Some(first) => format!("{}{} in the query", first.to_uppercase(), chars.as_str()).into(),
        None => SharedString::default(),
    }
}

// ---- The workspace's side ----------------------------------------------------

impl Workspace {
    /// Whether the picker's `Create:` is running.
    pub(crate) fn picker_busy(&self, cx: &gpui_kit::App) -> bool {
        self.picker
            .as_ref()
            .and_then(|p| p.upgrade())
            .is_some_and(|p| p.read(cx).is_busy())
    }

    /// Open the finder over every note; `Create:` rows resolve in the open
    /// note's folder (the TUI's rule). Refused while a modal is open; says
    /// so without a workspace.
    pub(crate) fn open_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if modal::dialog_open(window, cx) {
            return;
        }
        let Some(vault) = self.vault_or_flash(cx) else {
            return;
        };
        let source = Arc::new(FileFinderProvider::new(vault, self.open_note_dir()));
        self.open_note_picker(
            PickerKind::Finder,
            source,
            None,
            None,
            String::new(),
            window,
            cx,
        );
    }

    /// Open the link chooser: every note the link `target` names
    /// (`results`), to pick one, which opens where `at` says.
    /// Refused while a modal is open.
    pub(crate) fn open_link_chooser(
        &mut self,
        target: &str,
        results: Vec<(NoteEntryData, NoteContentData)>,
        at: OpenAt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if modal::dialog_open(window, cx) || self.active_state().notes.is_none() {
            return;
        }
        let title = format!("{} notes match \"{target}\"", results.len());
        let source = Arc::new(LinkResultsProvider::from_results(results));
        self.open_note_picker(
            PickerKind::Links { at },
            source,
            Some(title),
            None,
            String::new(),
            window,
            cx,
        );
    }

    /// The search browser over `source`, its query `query` (empty: the
    /// recent notes), `open` the note its variables resolve against.
    pub(super) fn open_search_picker(
        &mut self,
        source: Arc<dyn RowSource<FileListEntry>>,
        query: String,
        open: Option<VaultPath>,
        preview: Entity<SearchPreview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search = SearchParts {
            preview,
            context: QueryContext::with_note(open),
        };
        self.open_note_picker(
            PickerKind::Search,
            source,
            None,
            Some(search),
            query,
            window,
            cx,
        );
    }

    /// A note picker (finder, link chooser, search browser) in the modal
    /// slot.
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is distinct context; a parameter struct would only move the list"
    )]
    fn open_note_picker(
        &mut self,
        kind: PickerKind,
        source: Arc<dyn RowSource<FileListEntry>>,
        title: Option<String>,
        search: Option<SearchParts>,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(picker) = self.open_picker(kind, source, title, search, query, window, cx) {
            self.picker = Some(picker.downgrade());
        }
    }

    /// Open the picker `kind` over `source` in the modal slot, its query
    /// field focused on `query`. The caller keeps the returned view.
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is distinct context; a parameter struct would only move the list"
    )]
    pub(super) fn open_picker<R: PickerRow>(
        &mut self,
        kind: PickerKind,
        source: Arc<dyn RowSource<R>>,
        title: Option<String>,
        search: Option<SearchParts>,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<NotePicker<R>>> {
        let tx = self.tx.clone()?;
        let vault = self
            .active_state()
            .notes
            .as_ref()
            .map(|host| host.session.vault().clone());
        let workspace = cx.entity().downgrade();
        let picker = cx.new(|cx| {
            NotePicker::new(
                kind,
                source,
                query,
                search,
                redraw_callback(tx),
                vault,
                workspace,
                window,
                cx,
            )
        });
        let width_rems = match kind {
            PickerKind::Search => SEARCH_WIDTH_REMS,
            _ => WIDTH_REMS,
        };
        let modal = match kind {
            PickerKind::Finder => ModalKind::Finder,
            PickerKind::Links { .. } => ModalKind::LinkChooser,
            PickerKind::Search => ModalKind::Search,
            PickerKind::SavedSearches => ModalKind::SavedSearches,
            PickerKind::Ingest => ModalKind::IngestSource,
        };
        let busy = picker.downgrade();
        let on_cancel = move |_: &ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
            !busy.upgrade().is_some_and(|p| p.read(cx).is_busy())
        };
        let input = picker.read(cx).input.clone();
        let opened = picker.clone();
        self.show_modal(
            Slot::Own(modal),
            width_rems,
            // Focused with the caret after any query it opened on (a
            // followed label), so typing narrows it.
            move |window, cx| {
                input.update(cx, |input, cx| {
                    input.set_cursor_position(Position::new(0, u32::MAX), window, cx)
                })
            },
            move |dialog, _, _| {
                dialog
                    .when_some(title.clone(), |dialog, title| dialog.title(title))
                    .on_cancel(on_cancel.clone())
                    .child(picker.clone())
            },
            window,
            cx,
        );
        Some(opened)
    }

    /// The picker's rows have news (the app channel's redraw).
    pub(super) fn poll_picker(&mut self, cx: &mut Context<Self>) {
        if let Some(picker) = self.picker.as_ref().and_then(|p| p.upgrade()) {
            picker.update(cx, |picker, cx| picker.poll(cx));
        }
        if let Some(picker) = self.saved_searches.as_ref().and_then(|p| p.upgrade()) {
            picker.update(cx, |picker, cx| picker.poll(cx));
        }
    }

    /// A picker row was chosen: open it (the picker closes first, the note
    /// takes the keyboard), or, for the `Create:` row, close the picker and
    /// ask for the new note dialog holding the name it offered. Nothing is
    /// made here, so the picker never waits: always `false`.
    pub(crate) fn picker_chose(
        &mut self,
        open: PickerOpen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match open {
            PickerOpen::Open(path) => {
                self.close_modal(window, cx);
                self.open_chosen(path, None, window, cx);
                false
            }
            PickerOpen::Create(path) => {
                // The finder lists the whole vault, so the name is relative
                // to its root.
                self.close_modal(window, cx);
                let base = VaultPath::root();
                let initial = file_ops::new_note_initial_text(&base, &path);
                self.open_new_entry(NewEntryKind::Note, base, Some(initial), window, cx);
                false
            }
        }
    }

    /// Open `path`, chosen in a modal that has closed: a note opens in the
    /// editor, which takes the keyboard; anything else is shown in FILES, as
    /// the app channel's `OpenPath` does (the pickers list only notes).
    ///
    /// `emphasis`: the search needles a search result opens with
    /// ([`Self::open_note_with`]); `None` from every other modal.
    pub(crate) fn open_chosen(
        &mut self,
        path: VaultPath,
        emphasis: Option<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if path.is_note() {
            self.focus_panel(Panel::Editor, window, cx);
            self.open_note_with(path, emphasis, cx);
        } else {
            self.files_show_dir(path, cx);
        }
    }
}
