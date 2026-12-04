//! **QueryListPanel** — the one body shared by every list-shaped drawer view
//! (TAGS, LINKS, OUTLINE): an optional filter input over a [`SearchList`],
//! with submit / right-click behavior injected through [`ListPanelSpec`].
//!
//! The views vary only in their row type, what Enter does, and whether rows
//! are real notes (right-click context menu); everything about key routing,
//! mouse hit-testing, and layout is identical — so it lives exactly once
//! here, and a new drawer view is a spec + a source, not a copied panel.

use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::{Constraint, Direction, Layout, Rect};

use crate::components::event_state::EventState;
use crate::components::events::InputEvent;
use crate::components::panel::panel_block;
use crate::components::search_list::{
    Filter, KeyReaction, RowSource, SearchList, SearchListBuilder, SearchMouse, SearchRow,
    StaticRowSource,
};
use crate::logic::message::{AppMessage, AppTx, redraw_callback};
use crate::settings::icons::Icons;
use crate::settings::themes::Theme;

/// What varies between list-shaped drawer views. The panel is the depth;
/// each view is a thin adapter of this seam.
pub trait ListPanelSpec {
    type Row: SearchRow + Clone + Send + Sync + 'static;

    /// Panel-block title.
    const TITLE: &'static str;
    /// Whether the top row is a typed filter input (`true`: every key goes
    /// to the list engine; `false`: only navigation keys reach the list —
    /// plain letters stay free for the host, e.g. LINKS' `b/o/u`).
    const HAS_FILTER: bool = true;

    /// What Enter / click-activate does with the selected row.
    fn submit(row: &Self::Row, tx: &AppTx);

    /// The event a right-click on a row fires (rows that are real notes
    /// open the file-ops menu). `None` = right-click selects only.
    fn context_event(_row: &Self::Row) -> Option<AppMessage> {
        None
    }

    fn hints() -> Vec<(String, String)>;
}

/// What the list engine handed back that only the host can act on: an
/// intercepted chord, or the wheel over the content region the host set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    Intercepted(crate::keys::key_combo::KeyCombo),
    ContentScrollUp,
    ContentScrollDown,
}

/// The shared panel body. Hosts that need extra chrome (LINKS' tab bar) draw
/// it themselves and hand the remaining body rect to [`Self::render_in`].
pub struct QueryListPanel<S: ListPanelSpec> {
    icons: Icons,
    /// Handed to every rebuilt list, so the drawer views honour a rebound yank
    /// chord like the other list surfaces.
    yank_combos: Vec<crate::keys::key_combo::KeyCombo>,
    list: Option<SearchList<S::Row>>,
    /// Chords the engine hands back to the host (see [`Self::set_intercept`]).
    intercept: Vec<crate::keys::key_combo::KeyCombo>,
    /// The last [`HostEvent`] of `handle_input`, until the host takes it.
    host_event: Option<HostEvent>,
}

impl<S: ListPanelSpec> QueryListPanel<S> {
    pub fn new(icons: Icons, yank_combos: Vec<crate::keys::key_combo::KeyCombo>) -> Self {
        Self {
            icons,
            yank_combos,
            list: None,
            intercept: Vec::new(),
            host_event: None,
        }
    }

    /// Chords the engine reports instead of acting on, in either focus, for
    /// every list built from now on. `handle_input` leaves them unconsumed
    /// and [`Self::take_host_event`] names the one pressed.
    pub fn set_intercept(&mut self, combos: Vec<crate::keys::key_combo::KeyCombo>) {
        self.intercept = combos;
    }

    /// The intercepted chord or content wheel of the last `handle_input`.
    pub fn take_host_event(&mut self) -> Option<HostEvent> {
        self.host_event.take()
    }

    /// (Re)build the list over a fresh source — the engine-per-context
    /// pattern every drawer view uses.
    pub fn set_source(&mut self, source: impl RowSource<S::Row> + 'static, tx: &AppTx) {
        self.list = Some(self.builder(source, tx).build());
    }

    /// (Re)build the list over rows already in hand — applied at once, no
    /// async load.
    pub fn set_rows(&mut self, rows: Vec<S::Row>, tx: &AppTx) {
        self.list = Some(self.builder(StaticRowSource, tx).build_with_rows(rows));
    }

    fn builder(
        &self,
        source: impl RowSource<S::Row> + 'static,
        tx: &AppTx,
    ) -> SearchListBuilder<S::Row> {
        let mut builder = SearchList::builder(source, redraw_callback(tx.clone()));
        if S::HAS_FILTER {
            builder = builder.filter(Filter::Fuzzy);
        }
        builder
            .intercept(self.intercept.clone())
            .yank_combos(self.yank_combos.clone())
            .icons(self.icons.clone())
    }

    pub fn is_loaded(&self) -> bool {
        self.list.is_some()
    }

    pub fn selected_row(&self) -> Option<&S::Row> {
        self.list.as_ref().and_then(|l| l.selected_row())
    }

    /// Apply any rows a load has delivered (render does this too). A host
    /// that reads the selection before rendering polls first, so it sees
    /// the rows this frame will draw.
    pub fn poll(&mut self) {
        if let Some(list) = &mut self.list {
            list.poll();
        }
    }

    /// See [`SearchList::set_list_rect`]: a host clears it when the list
    /// stops showing, so a click on its old rows hits nothing.
    pub fn set_list_rect(&mut self, rect: Rect) {
        if let Some(list) = &mut self.list {
            list.set_list_rect(rect);
        }
    }

    /// See [`SearchList::set_content_rect`]: the wheel inside it comes back
    /// as [`HostEvent::ContentScrollUp`] / [`HostEvent::ContentScrollDown`].
    pub fn set_content_rect(&mut self, rect: Rect) {
        if let Some(list) = &mut self.list {
            list.set_content_rect(rect);
        }
    }

    pub fn hint_shortcuts(&self) -> Vec<(String, String)> {
        S::hints()
    }

    fn submit_selected(&self, tx: &AppTx) {
        if let Some(row) = self.selected_row() {
            S::submit(row, tx);
        }
    }

    pub fn handle_input(&mut self, event: &InputEvent, tx: &AppTx) -> EventState {
        self.host_event = None;
        match event {
            InputEvent::Key(key) => {
                let Some(list) = &mut self.list else {
                    return EventState::NotConsumed;
                };
                if S::HAS_FILTER {
                    match list.handle_key(key) {
                        KeyReaction::Submit => {
                            self.submit_selected(tx);
                            EventState::Consumed
                        }
                        KeyReaction::Consumed | KeyReaction::Cancel => EventState::Consumed,
                        KeyReaction::Yank(target) => {
                            crate::components::yank_row(target, tx);
                            EventState::Consumed
                        }
                        KeyReaction::Intercepted(combo) => {
                            self.host_event = Some(HostEvent::Intercepted(combo));
                            EventState::NotConsumed
                        }
                        KeyReaction::ListVerb(_) | KeyReaction::Unhandled => {
                            EventState::NotConsumed
                        }
                    }
                } else {
                    // No filter input: only navigation keys reach the list,
                    // so plain letters stay available to the host. The yank
                    // chord is forwarded explicitly — it is a chord, never a
                    // host letter, and its rows do declare yank targets.
                    if list.is_yank_chord(key) {
                        let reaction = list.handle_key(key);
                        if let KeyReaction::Yank(target) = reaction {
                            crate::components::yank_row(target, tx);
                        }
                        return EventState::Consumed;
                    }
                    match key.code {
                        KeyCode::Up
                        | KeyCode::Down
                        | KeyCode::PageUp
                        | KeyCode::PageDown
                        | KeyCode::Home
                        | KeyCode::End => {
                            list.handle_key(key);
                            EventState::Consumed
                        }
                        KeyCode::Enter => {
                            self.submit_selected(tx);
                            EventState::Consumed
                        }
                        _ => EventState::NotConsumed,
                    }
                }
            }
            InputEvent::Mouse(mouse) => {
                let Some(list) = &mut self.list else {
                    return EventState::NotConsumed;
                };
                match list.handle_mouse(mouse) {
                    SearchMouse::Activated(_)
                    | SearchMouse::DoubleClicked { repeat: false, .. } => self.submit_selected(tx),
                    SearchMouse::Context(_) => {
                        if let Some(event) = list.selected_row().and_then(S::context_event) {
                            tx.send(event).ok();
                        }
                    }
                    SearchMouse::ContentScrollUp => {
                        self.host_event = Some(HostEvent::ContentScrollUp)
                    }
                    SearchMouse::ContentScrollDown => {
                        self.host_event = Some(HostEvent::ContentScrollDown)
                    }
                    _ => {}
                }
                EventState::Consumed
            }
            _ => EventState::NotConsumed,
        }
    }

    /// Standard rendering: panel block + (filter input row) + list.
    pub fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, focused: bool) {
        let block = panel_block(S::TITLE, theme, focused);
        let inner = block.inner(rect);
        f.render_widget(block, rect);
        self.render_in(f, inner, rect, theme, focused);
    }

    /// Render the body into `body` (a host that drew extra chrome — LINKS'
    /// tab bar — passes what remains). `panel` is the full panel rect, for
    /// wheel hit-testing.
    pub fn render_in(
        &mut self,
        f: &mut Frame,
        body: Rect,
        panel: Rect,
        theme: &Theme,
        focused: bool,
    ) {
        let Some(list) = &mut self.list else {
            return;
        };
        if S::HAS_FILTER {
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(1), Constraint::Min(0)])
                .split(body);
            list.render_query(f, rows[0], theme, focused);
            list.render(f, rows[1], theme, focused);
            list.set_list_rect(rows[1]);
        } else {
            list.render(f, body, theme, focused);
            list.set_list_rect(body);
        }
        list.set_panel_rect(panel);
    }

    /// Test access to the underlying list.
    #[cfg(test)]
    pub(crate) fn list_mut(&mut self) -> Option<&mut SearchList<S::Row>> {
        self.list.as_mut()
    }

    #[cfg(test)]
    pub(crate) fn list(&self) -> Option<&SearchList<S::Row>> {
        self.list.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::search_list::{Emit, ListRow, SearchRow};
    use crate::settings::themes::Theme;
    use tokio::sync::mpsc::unbounded_channel;

    #[derive(Clone)]
    struct Row(String);
    impl ListRow for Row {
        fn match_text(&self) -> Option<&str> {
            Some(&self.0)
        }

        fn yank_target(&self) -> Option<crate::components::search_list::YankTarget> {
            Some(crate::components::search_list::YankTarget::path(
                self.0.clone(),
            ))
        }
    }

    impl SearchRow for Row {
        fn to_list_item(
            &self,
            _t: &Theme,
            _i: &Icons,
            _s: bool,
        ) -> ratatui::widgets::ListItem<'static> {
            ratatui::widgets::ListItem::new(self.0.clone())
        }

        fn visual_height(&self) -> u16 {
            1
        }
    }

    struct FilterSpec;
    impl ListPanelSpec for FilterSpec {
        type Row = Row;
        const TITLE: &'static str = "Filter";
        fn submit(_row: &Row, _tx: &AppTx) {}
        fn hints() -> Vec<(String, String)> {
            Vec::new()
        }
    }

    /// A source that returns the same three rows for any query.
    struct ThreeSource;
    #[async_trait::async_trait]
    impl RowSource<Row> for ThreeSource {
        async fn load(&self, _q: &str, emit: Emit<Row>) {
            emit.replace(vec![
                Row("alpha".into()),
                Row("beta".into()),
                Row("gamma".into()),
            ]);
        }
    }

    /// A no-filter spec (the LINKS drawer's shape), where plain letters are the
    /// host's sub-view keys and only recognised keys reach the list.
    struct NoInputSpec;
    impl ListPanelSpec for NoInputSpec {
        type Row = Row;
        const TITLE: &'static str = "Links";
        const HAS_FILTER: bool = false;
        fn submit(_row: &Row, _tx: &AppTx) {}
        fn hints() -> Vec<(String, String)> {
            Vec::new()
        }
    }

    /// A view with no filter input forwards only what it recognises, so the
    /// yank chord has to be forwarded on purpose. Without that, LINKS rows would
    /// declare a yank target the panel could never deliver.
    #[tokio::test]
    async fn yank_chord_reaches_a_view_that_has_no_filter_input() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let (tx, mut rx) = unbounded_channel();
        let mut panel = QueryListPanel::<NoInputSpec>::new(
            Icons::new(false),
            vec![crate::keys::default_yank_combo()],
        );
        panel.set_source(ThreeSource, &tx);
        panel.list_mut().unwrap().poll_until_idle().await;

        let ctrl_y = KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL);
        let state = panel.handle_input(&InputEvent::Key(ctrl_y), &tx);
        assert_eq!(state, EventState::Consumed);

        // The flash is the observable outcome: either the copy or a clipboard
        // error, but never silence.
        let flashed = std::iter::from_fn(|| rx.try_recv().ok()).any(|e| {
            matches!(e, AppMessage::FlashMessage(m)
                if m == "path copied" || m.starts_with("clipboard: "))
        });
        assert!(flashed, "the yank chord must reach the list and report");
    }

    /// A plain letter must still stay with the host in a no-filter view — the
    /// yank forwarding above must not open the floodgates.
    #[tokio::test]
    async fn no_filter_view_still_passes_plain_letters_to_the_host() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let (tx, _rx) = unbounded_channel();
        let mut panel = QueryListPanel::<NoInputSpec>::new(
            Icons::new(false),
            vec![crate::keys::default_yank_combo()],
        );
        panel.set_source(ThreeSource, &tx);
        panel.list_mut().unwrap().poll_until_idle().await;
        let b = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE);
        assert_eq!(
            panel.handle_input(&InputEvent::Key(b), &tx),
            EventState::NotConsumed,
            "`b` is LINKS' backlinks sub-view key, not the list's"
        );
    }

    /// A view with a filter input narrows its rows by the typed query, as
    /// TAGS/LINKS/OUTLINE rely on.
    #[tokio::test]
    async fn local_filter_narrows_rows_by_query() {
        let (tx, _rx) = unbounded_channel();
        let mut panel = QueryListPanel::<FilterSpec>::new(
            Icons::new(false),
            vec![crate::keys::default_yank_combo()],
        );
        panel.set_source(ThreeSource, &tx);
        {
            let list = panel.list_mut().unwrap();
            list.poll_until_idle().await;
            list.set_query("alpha");
            list.poll_until_idle().await;
        }
        assert_eq!(
            panel.list().unwrap().match_count(),
            1,
            "local fuzzy filter keeps only the matching row"
        );
    }
}
