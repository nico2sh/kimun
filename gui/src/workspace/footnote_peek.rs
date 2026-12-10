//! The **footnote peek** in the desktop app: the small read-only box that
//! shows a footnote's definition at its marker (see `CONTEXT.md`,
//! **Footnote peek**, and ADR-0075). What it shows, its size limits and its
//! copy are shared with the terminal app
//! ([`kimun_notes::logic::editor::footnote`]); this file draws it and routes
//! its input.
//!
//! **In the window.** The workspace holds at most one open peek
//! ([`OpenFootnotePeek`]), as it holds the Link menu. It is drawn as a
//! deferred box attached to the marker's cell: below it, or above it near
//! the window's bottom edge. It fits its content, at most 60 editor cells
//! wide and `PEEK_MAX_ROWS` lines high: a heading with the footnote number
//! and label, the definition, and the "Go to definition" row. A longer
//! definition scrolls inside it, under the heading.
//!
//! **The keyboard stays with the editor.** The peek never takes focus, and
//! a press in its body does not either. The workspace root routes the keys
//! the peek uses in a capture handler ([`Workspace::footnote_peek_key`]):
//! Esc closes it, Page Up and Page Down scroll it, and the `FollowLink`
//! chord goes on to the follow, which jumps to the definition. Every other
//! key closes the peek and then reaches the editor. A press outside the
//! peek and a wheel scroll outside it close it too, and go on. A caret
//! move, an edit, its group closing or showing another note close it.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ThemeStyled as _;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Bounds, ClickEvent, Context, DispatchPhase, Entity,
    EventEmitter, InteractiveElement as _, IntoElement, KeyDownEvent, MouseDownEvent,
    ParentElement as _, Pixels, Point, Render, Role, ScrollEvent, ScrollHandle, Size,
    StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, anchored,
    canvas, deferred, div, point, px, rems,
};
use kimun_core::nfs::VaultPath;
use kimun_notes::logic::actions::ActionShortcuts;
use kimun_notes::logic::editor::claim::FollowTarget;
use kimun_notes::logic::editor::footnote::follow::FootnoteFollow;
use kimun_notes::logic::editor::footnote::peek::{
    PeekHit, PeekInput, PeekKey, PeekNow, PeekOrigin, PeekOutcome, PeekRules,
};
use kimun_notes::logic::editor::footnote::{
    GO_TO_DEFINITION, PEEK_MAX_COLS, PeekContent, missing_message,
};
use kimun_notes::logic::input::{Key, KeyInput};
use kimun_notes::logic::layout_tree::GroupId;

use super::Workspace;
use crate::editor_view::{EditorEvent, EditorView, PANE_PAD_Y_REMS};
use crate::grid::CellMetrics;
use crate::{input, keymap, theme};

/// The peek's element id, for tests.
pub(crate) const FOOTNOTE_PEEK_ID: &str = "footnote-peek";

/// The first row: the footnote number and the label.
pub(crate) const FOOTNOTE_PEEK_HEADING_ID: &str = "footnote-peek-heading";

/// The scrolling container of the definition.
pub(crate) const FOOTNOTE_PEEK_BODY_ID: &str = "footnote-peek-body";

/// The "Go to definition" row.
pub(crate) const GO_TO_DEFINITION_ID: &str = "footnote-peek-go-to-definition";

/// What a peek on a broken marker says.
pub(crate) const FOOTNOTE_PEEK_MISSING_ID: &str = "footnote-peek-missing";

/// What the peek asks of the workspace that draws it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum FootnotePeekEvent {
    /// A click on "Go to definition".
    GoToDefinition,
    /// A click on a link or a label in the definition.
    Follow(FollowTarget),
    /// A selection appeared in the definition. The peek stays open.
    Selected,
}

/// The peek's view: the definition in a read-only editor that never takes
/// the keyboard, and the "Go to definition" row. A broken marker shows
/// [`missing_message`] and no row.
pub(crate) struct FootnotePeekView {
    content: PeekContent,
    /// The editor cells of the editor the peek opened from.
    cells: CellMetrics,
    /// The most lines the definition shows before it scrolls.
    body_rows: u16,
    body: Option<Entity<EditorView>>,
    scroll: ScrollHandle,
    _body_events: Option<Subscription>,
}

impl EventEmitter<FootnotePeekEvent> for FootnotePeekView {}

impl FootnotePeekView {
    pub(crate) fn new(
        content: PeekContent,
        cells: CellMetrics,
        body_rows: u16,
        cx: &mut Context<Self>,
    ) -> Self {
        let body = match &content {
            PeekContent::Definition { text, .. } => {
                Some(cx.new(|cx| EditorView::new_peek_body(text, cx)))
            }
            PeekContent::Missing { .. } => None,
        };
        let events = body.as_ref().map(|body| {
            cx.subscribe(body, |_, _, event: &EditorEvent, cx| match event {
                EditorEvent::ReadOnlyFollow { target } => {
                    cx.emit(FootnotePeekEvent::Follow(target.clone()))
                }
                EditorEvent::SelectionShown => cx.emit(FootnotePeekEvent::Selected),
                _ => {}
            })
        });
        Self {
            content,
            cells,
            body_rows,
            body,
            scroll: ScrollHandle::new(),
            _body_events: events,
        }
    }

    #[cfg(test)]
    pub(crate) fn content(&self) -> &PeekContent {
        &self.content
    }

    /// The definition's read-only editor; `None` for a broken marker.
    #[cfg(test)]
    pub(crate) fn body(&self) -> Option<&Entity<EditorView>> {
        self.body.as_ref()
    }

    /// The definition's selected text, for the copy chord. `None` when
    /// nothing is selected there.
    pub(crate) fn selected_text(&self, cx: &App) -> Option<String> {
        self.body.as_ref()?.read(cx).selected_text()
    }

    /// How far the definition is scrolled down, in pixels.
    #[cfg(test)]
    pub(crate) fn scrolled(&self) -> Pixels {
        -self.scroll.offset().y
    }

    /// Scroll the definition one page down, or up.
    pub(crate) fn page(&self, down: bool) {
        let page = self.scroll.bounds().size.height;
        let max = self.scroll.max_offset().y;
        let y = self.scroll.offset().y;
        let y = if down {
            (y - page).max(-max)
        } else {
            (y + page).min(px(0.))
        };
        self.scroll.set_offset(point(self.scroll.offset().x, y));
    }

    /// The tallest the definition gets: `body_rows` lines, the cap of the
    /// size rule (`PeekRules::size`), plus the editor pane's padding.
    fn body_max_height(&self, window: &Window) -> Pixels {
        let lines = f32::from(self.body_rows);
        px(self.cells.height() * lines) + rems(PANE_PAD_Y_REMS * 2.).to_pixels(window.rem_size())
    }
}

impl Render for FootnotePeekView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = theme::current(cx);
        let t = &*theme;
        // The heading draws in the sigil color: the label is a fact about
        // the marker, not part of the definition.
        let heading = self.content.heading();
        let peek = div().flex().flex_col().w_full().overflow_hidden().child(
            div()
                .id(FOOTNOTE_PEEK_HEADING_ID)
                .test_support()
                .aria_label(heading.clone())
                .px_2()
                .py_1()
                .text_sm()
                .text_color(theme::sigil_color(t))
                // One line: a long label cuts at the edge, as in the
                // terminal, so the peek keeps its height.
                .truncate()
                .child(heading),
        );
        match (&self.content, &self.body) {
            (PeekContent::Definition { .. }, Some(body)) => {
                let hover = theme::hover_background(t);
                peek.child(
                    div()
                        .id(FOOTNOTE_PEEK_BODY_ID)
                        .test_support()
                        .max_h(self.body_max_height(window))
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .child(body.clone()),
                )
                .child(
                    div()
                        .id(GO_TO_DEFINITION_ID)
                        .test_support()
                        .role(Role::Button)
                        .aria_label(GO_TO_DEFINITION)
                        .whitespace_nowrap()
                        .px_2()
                        .py_1()
                        .border_t_1()
                        .border_color(theme::divider(t))
                        .text_sm()
                        .text_color(theme::foreground(t))
                        .hover(move |style| style.bg(hover))
                        .child(GO_TO_DEFINITION)
                        .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                            cx.emit(FootnotePeekEvent::GoToDefinition);
                        })),
                )
            }
            (content, _) => peek.child(
                div()
                    .id(FOOTNOTE_PEEK_MISSING_ID)
                    .test_support()
                    .px_2()
                    .py_1()
                    .text_sm()
                    .text_color(theme::muted(t))
                    .child(missing_message(content.label())),
            ),
        }
    }
}

/// The open peek: its view, where it hangs, and what it belongs to.
pub(crate) struct OpenFootnotePeek {
    /// The group the peek opened in.
    pub(crate) group: GroupId,
    /// The note that holds the marker: links in the peek follow from it.
    pub(crate) note: VaultPath,
    pub(crate) view: Entity<FootnotePeekView>,
    /// The marker's cell, in window coordinates.
    pub(crate) anchor: Bounds<Pixels>,
    /// The content and the origin, which decide how the peek reacts to
    /// input, when it goes stale and its size (see `footnote::peek`). An
    /// editor origin holds the marker, the revision and the caret at open:
    /// the caret is on the marker after a follow, anywhere after the Link
    /// menu's `Peek footnote`. A facet origin holds the view's plan
    /// revision, and its jumps open the note in an editor.
    pub(crate) rules: PeekRules,
    /// Where the last frame drew the peek, in window coordinates.
    pub(crate) bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where the last press inside the peek landed, in window coordinates.
    pressed: Rc<Cell<Option<Point<Pixels>>>>,
    /// The window's size when the peek was first drawn. A resize reflows
    /// the text away from the anchor, so it closes the peek.
    viewport: Option<Size<Pixels>>,
    _events: Subscription,
}

/// What a peek opens on: its group, its note, the marker's cell and where
/// the marker is.
pub(crate) struct PeekAt {
    pub(crate) group: GroupId,
    pub(crate) note: VaultPath,
    pub(crate) anchor: Bounds<Pixels>,
    pub(crate) origin: PeekOrigin,
    pub(crate) cells: CellMetrics,
}

impl Workspace {
    /// Open the peek showing `content` where `at` says. An open peek gives
    /// way to it: at most one is open in the window. The keyboard stays
    /// where it is.
    pub(crate) fn open_footnote_peek(
        &mut self,
        at: PeekAt,
        content: PeekContent,
        cx: &mut Context<Self>,
    ) {
        let PeekAt {
            group,
            note,
            anchor,
            origin,
            cells,
        } = at;
        let rules = PeekRules::new(content.clone(), origin);
        let body_rows = rules.largest_size().body_rows;
        let view = cx.new(|cx| FootnotePeekView::new(content, cells, body_rows, cx));
        let events = cx.subscribe(&view, Self::on_footnote_peek_event);
        self.footnote_peek = Some(OpenFootnotePeek {
            group,
            note,
            view,
            anchor,
            rules,
            bounds: Rc::new(Cell::new(None)),
            pressed: Rc::new(Cell::new(None)),
            viewport: None,
            _events: events,
        });
        cx.notify();
    }

    /// Close the open peek, if any.
    pub(crate) fn close_footnote_peek(&mut self, cx: &mut Context<Self>) {
        if self.footnote_peek.take().is_some() {
            cx.notify();
        }
    }

    /// Close the peek when it opened in `group` (the group is going, or
    /// shows another note).
    pub(super) fn close_footnote_peek_of(&mut self, group: GroupId, cx: &mut Context<Self>) {
        if self
            .footnote_peek
            .as_ref()
            .is_some_and(|open| open.group == group)
        {
            self.close_footnote_peek(cx);
        }
    }

    /// Close the peek when its note is at or below `path` (renamed, moved
    /// or deleted): its links would follow from a stale path.
    pub(super) fn close_footnote_peek_under(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        if self
            .footnote_peek
            .as_ref()
            .is_some_and(|open| open.note.is_at_or_below(path))
        {
            self.close_footnote_peek(cx);
        }
    }

    /// Whether a peek is open in `group`.
    pub(super) fn footnote_peek_in(&self, group: GroupId) -> bool {
        self.footnote_peek
            .as_ref()
            .is_some_and(|open| open.group == group)
    }

    /// Close the open peek and jump to its definition: the caret goes to
    /// where the definition text starts. A broken marker's peek only
    /// closes. False when no peek is open.
    pub(crate) fn footnote_peek_jump(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.footnote_peek.take() else {
            return false;
        };
        cx.notify();
        let PeekContent::Definition { label, line, .. } = open.rules.content().clone() else {
            return true;
        };
        match *open.rules.origin() {
            PeekOrigin::Editor { marker, .. } => {
                if let Some(state) = self.state(open.group) {
                    state.editor.update(cx, |view, cx| {
                        view.editor.jump_to_footnote_definition(&label, marker);
                        cx.notify();
                    });
                }
            }
            // A facet view has no caret: the note opens in an editor at
            // the definition, read from the whole note (rule 27). The
            // peek's own line is the same line, for a view that is gone.
            PeekOrigin::Facet { .. } => {
                let jump = self
                    .state(open.group)
                    .and_then(|state| state.facet.clone())
                    .and_then(|view| {
                        view.read(cx)
                            .footnote_jump_to_definition(&open.note, &label)
                    });
                let line = match jump {
                    Some(FootnoteFollow::Jump { to }) => to.0,
                    _ => line,
                };
                self.open_note_at_line(open.note, line, cx);
            }
        }
        true
    }

    /// A follow on a **footnote** in the editor of `group`, at `anchor`
    /// (the marker's cell). With a peek open in the group it jumps to the
    /// definition. On a marker it opens the peek; on a definition label
    /// it jumps back to the marker. False when nothing happened.
    pub(super) fn follow_footnote_in_editor(
        &mut self,
        group: GroupId,
        target: FollowTarget,
        anchor: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.footnote_peek_in(group) {
            return self.footnote_peek_jump(cx);
        }
        let Some(state) = self.state(group) else {
            return false;
        };
        let editor = state.editor.clone();
        // The follow decides (see `footnote::follow`). A jump back is done
        // in the editor already.
        let outcome = editor.update(cx, |view, _| view.editor.follow_footnote(&target));
        match outcome {
            Some(FootnoteFollow::Peek { content, marker }) => {
                let Some(note) = self.host_in(group).and_then(|host| host.note.clone()) else {
                    return false;
                };
                let view = editor.read(cx);
                let Some(anchor) = anchor.or_else(|| view.caret_bounds()) else {
                    return false;
                };
                // A frame was drawn: the marker was pressed or the caret
                // drawn there.
                let Some(cells) = view.painted.as_ref().map(|p| p.cells) else {
                    return false;
                };
                let revision = view.editor.content_revision();
                let caret = view.editor.cursor();
                self.open_footnote_peek(
                    PeekAt {
                        group,
                        note,
                        anchor,
                        origin: PeekOrigin::Editor {
                            marker,
                            revision,
                            caret,
                        },
                        cells,
                    },
                    content,
                    cx,
                );
                true
            }
            Some(FootnoteFollow::Jump { .. }) => {
                editor.update(cx, |_, cx| cx.notify());
                true
            }
            // A definition that no marker uses, a link or a label (the
            // callers follow those themselves), or a model of an older text.
            Some(FootnoteFollow::Nothing | FootnoteFollow::NotFootnote) | None => false,
        }
    }

    fn on_footnote_peek_event(
        &mut self,
        view: Entity<FootnotePeekView>,
        event: &FootnotePeekEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.footnote_peek.as_ref().filter(|open| open.view == view) else {
            return;
        };
        // A selection in the peek: the one below goes, so only one shows.
        // The peek stays open, so the press closed nothing, and the next
        // press is not swallowed.
        if *event == FootnotePeekEvent::Selected {
            let facet = matches!(open.rules.origin(), PeekOrigin::Facet { .. });
            if let Some(state) = self.state(open.group) {
                match (&state.facet, facet) {
                    (Some(view), true) => view.update(cx, |view, cx| view.clear_selections(cx)),
                    (_, false) => state.editor.update(cx, |view, cx| view.clear_selection(cx)),
                    (None, true) => {}
                }
            }
            return;
        }
        // A press in the peek acted and closes it. The press that follows
        // at the same spot (the second half of a double-click) must not
        // reach the text that the peek covered.
        self.footnote_peek_press = open.pressed.get();
        match event {
            FootnotePeekEvent::GoToDefinition => {
                self.footnote_peek_jump(cx);
            }
            // Handled above, before the press guard.
            FootnotePeekEvent::Selected => {}
            FootnotePeekEvent::Follow(target) => {
                let note = open.note.clone();
                let group = open.group;
                let facet = matches!(open.rules.origin(), PeekOrigin::Facet { .. });
                self.close_footnote_peek(cx);
                // An editor peek's follow goes through the footnote follow,
                // which forgets the jump back. The peek gives only links
                // and labels, so the outcome is `NotFootnote`.
                if !facet && let Some(state) = self.state(group) {
                    state
                        .editor
                        .update(cx, |view, _| view.editor.follow_footnote(target));
                }
                // A follow from a facet view opens in a new tab (ADR-0061).
                let at = if facet {
                    super::note::OpenAt::NewTab
                } else {
                    super::note::OpenAt::Here
                };
                match target.clone() {
                    FollowTarget::Link { target, kind } => {
                        self.follow_link_from(&note, target, kind, at, cx)
                    }
                    FollowTarget::Label(name) => self.follow_label(&name, cx),
                    // A footnote inside a definition: the peek shows one
                    // note's definitions only, so nothing to follow.
                    FollowTarget::FootnoteMarker { .. }
                    | FollowTarget::FootnoteDefinition { .. } => {}
                }
            }
        }
    }

    /// Close the peek when what it shows went stale: its group is gone, the
    /// text changed, the caret moved, another tab shows, or the
    /// window was resized.
    pub(super) fn settle_footnote_peek(&mut self, window: &Window, cx: &mut Context<Self>) {
        let viewport = window.viewport_size();
        let Some(open) = self.footnote_peek.as_mut() else {
            return;
        };
        let resized = *open.viewport.get_or_insert(viewport) != viewport;
        let group = open.group;
        let region = self.layout.region();
        let shown = region.groups(region.shown()).contains(&group);
        // The group shows a facet view or an editor now. A peek of the
        // other kind is stale (`PeekRules::is_fresh`, D1).
        let now = self.state(group).map(|state| match &state.facet {
            Some(view) => PeekNow::Facet {
                plan: view.read(cx).plan_revision(),
            },
            None => {
                let editor = &state.editor.read(cx).editor;
                PeekNow::Editor {
                    revision: editor.content_revision(),
                    caret: editor.cursor(),
                }
            }
        });
        let Some(open) = self.footnote_peek.as_ref() else {
            return;
        };
        // The resize and the shown group are this app's own checks.
        let fresh = !resized && shown && now.is_some_and(|now| open.rules.is_fresh(&now));
        if !fresh {
            self.footnote_peek = None;
        }
    }

    /// The capture handler on the workspace root for keys, while a peek is
    /// open. Esc closes it. Page Up and Page Down scroll it. The
    /// `FollowLink` chord goes on: the follow jumps. Every other key closes
    /// the peek and goes on to the editor.
    pub(super) fn footnote_peek_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A key ends the double-click that a press in the peek began.
        self.footnote_peek_press = None;
        let Some(open) = self.footnote_peek.as_ref() else {
            return;
        };
        let Some(key) = input::key_down_input(event) else {
            return;
        };
        // The copy chord copies the peek's selection, and the peek stays.
        // With none there, it closes the peek and copies below, as any key.
        if key == KeyInput::new(Key::Char('c'), keymap::primary(cx))
            && let Some(text) = open.view.read(cx).selected_text(cx)
        {
            self.copy_to_clipboard(text, "copied", cx);
            cx.stop_propagation();
            return;
        }
        let peek_key = if key == KeyInput::plain(Key::Esc) {
            PeekKey::Esc
        } else if key == KeyInput::plain(Key::PageUp) {
            PeekKey::PageUp
        } else if key == KeyInput::plain(Key::PageDown) {
            PeekKey::PageDown
        } else if keymap::active(cx).resolve(key, self.key_ctx(cx))
            == Some(&ActionShortcuts::FollowLink)
        {
            PeekKey::Follow
        } else {
            PeekKey::Other
        };
        match open.rules.input(PeekInput::Key(peek_key)) {
            PeekOutcome::Close => {
                self.close_footnote_peek(cx);
                cx.stop_propagation();
            }
            PeekOutcome::Page { down } => {
                open.view.read(cx).page(down);
                cx.stop_propagation();
                cx.notify();
            }
            // The chord goes on: the follow handler does the jump.
            PeekOutcome::Jump => {}
            _ => self.close_footnote_peek(cx),
        }
    }

    /// A press or a wheel step outside the open peek, through the peek
    /// rules: it closes the peek and goes on to what is under it. A wheel
    /// step over the peek scrolls its body by itself.
    fn footnote_peek_outside(&mut self, input: PeekInput, cx: &mut Context<Self>) {
        let pass = self
            .footnote_peek
            .as_ref()
            .is_some_and(|open| open.rules.input(input) == PeekOutcome::CloseAndPass);
        if pass {
            self.close_footnote_peek(cx);
        }
    }

    /// The open peek, attached to its marker's cell: below it, or above it
    /// when it does not fit below. It does not take presses from outside
    /// itself: a press or a wheel scroll outside closes it and goes on.
    /// After a press in the peek closed it, the element only swallows the
    /// next press at the same spot ([`Self::footnote_peek_press`]).
    pub(super) fn render_footnote_peek(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let workspace = cx.entity().downgrade();
        let Some(open) = self.footnote_peek.as_ref() else {
            return self
                .footnote_peek_press
                .map(|at| swallow_press_at(at, workspace).into_any_element());
        };
        // D3: it fits its content, at most 60 editor cells.
        let size = open.rules.largest_size();
        let cell = open.view.read(cx).cells.width();
        // The heading and the action row draw in the UI font, which the
        // cell count does not measure: the box can grow past its content
        // width, up to 60 cells, so the action row stays on one line.
        let (width, max_width) = (
            px(cell * f32::from(size.cols)),
            px(cell * f32::from(PEEK_MAX_COLS)),
        );
        // Records where the peek is, and closes it on a wheel step outside
        // it. GPUI has no outside variant of the wheel handler.
        let (probe_bounds, wheel_bounds) = (open.bounds.clone(), open.bounds.clone());
        let wheel = workspace.clone();
        let probe = canvas(
            move |rect, _, _| probe_bounds.set(Some(rect)),
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture
                        && !wheel_bounds
                            .get()
                            .is_some_and(|b| b.contains(&event.position))
                    {
                        wheel
                            .update(cx, |this, cx| {
                                this.footnote_peek_outside(
                                    PeekInput::Wheel { over_peek: false },
                                    cx,
                                )
                            })
                            .ok();
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let pressed = open.pressed.clone();
        let peek = div()
            .id(FOOTNOTE_PEEK_ID)
            .test_support()
            .role(Role::Group)
            .aria_label("Footnote")
            .occlude()
            .relative()
            .min_w(width)
            .max_w(max_width)
            .popover_style(cx)
            .capture_any_mouse_down(move |event, _, _| pressed.set(Some(event.position)))
            // A press outside closes the peek and goes on to what is under
            // it.
            .on_mouse_down_out(move |_, _, cx| {
                workspace
                    .update(cx, |this, cx| {
                        this.footnote_peek_outside(PeekInput::Press(PeekHit::Outside), cx)
                    })
                    .ok();
            })
            .child(open.view.clone())
            .child(probe);
        Some(
            deferred(
                anchored()
                    .attach(open.anchor, Anchor::BottomLeft)
                    .anchor(Anchor::TopLeft)
                    .snap_to_window_with_margin(
                        rems(super::menu_overlay::EDGE_MARGIN_REMS).to_pixels(window.rem_size()),
                    )
                    .child(peek),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY)
            .into_any_element(),
        )
    }
}

/// An invisible element that swallows the next press near `at` when it is
/// the second press of a double-click whose first press acted in the peek.
/// Any press ends the wait. A later single click there is not swallowed.
fn swallow_press_at(at: Point<Pixels>, workspace: WeakEntity<Workspace>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let workspace = workspace.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                // The platform counts a double-click's second press as 2.
                if event.click_count >= 2
                    && crate::editor_view::press::within_slop(at, event.position)
                {
                    cx.stop_propagation();
                }
                workspace
                    .update(cx, |this, cx| {
                        this.footnote_peek_press = None;
                        cx.notify();
                    })
                    .ok();
            });
        },
    )
    .absolute()
}

impl Workspace {
    /// Run a footnote item of the Link menu that `pick` opened in an editor
    /// group: `Peek footnote` opens the peek under the menu's point, `Go to
    /// definition` and `Go to marker` jump. The caret stays where it was
    /// until a jump moves it.
    pub(super) fn run_footnote_item_in_editor(
        &mut self,
        pick: &super::link_menu::LinkMenuPick,
        item: super::link_menu::LinkItem,
        cx: &mut Context<Self>,
    ) {
        use super::link_menu::LinkItem;
        let Some(state) = self.state(pick.group) else {
            return;
        };
        let editor = state.editor.clone();
        match (item, pick.target.clone()) {
            (LinkItem::PeekFootnote, target @ FollowTarget::FootnoteMarker { .. }) => {
                // The marker's first cell, under the right-click: the peek
                // sits where a follow on the marker puts it.
                let Some(anchor) = editor.read(cx).target_start_bounds(pick.at, &target) else {
                    return;
                };
                self.follow_footnote_in_editor(pick.group, target, Some(anchor), cx);
            }
            (
                LinkItem::GoToDefinition,
                FollowTarget::FootnoteMarker {
                    label, row, col, ..
                },
            ) => {
                editor.update(cx, |view, cx| {
                    view.editor.jump_to_footnote_definition(&label, (row, col));
                    cx.notify();
                });
            }
            (LinkItem::GoToMarker, target @ FollowTarget::FootnoteDefinition { .. }) => {
                self.follow_footnote_in_editor(pick.group, target, None, cx);
            }
            _ => {}
        }
    }
}

impl Workspace {
    /// Open the footnote peek that a facet view in `group` describes.
    pub(super) fn open_facet_peek(
        &mut self,
        group: GroupId,
        peek: super::facet::FacetPeek,
        cx: &mut Context<Self>,
    ) {
        let super::facet::FacetPeek {
            note,
            content,
            anchor,
            cells,
            plan,
        } = peek;
        self.open_footnote_peek(
            PeekAt {
                group,
                note,
                anchor,
                origin: PeekOrigin::Facet { plan },
                cells,
            },
            content,
            cx,
        );
    }

    /// Run a footnote item of the Link menu that `pick` opened in a facet
    /// view: `Peek footnote` opens the peek as a click on the marker does,
    /// `Go to definition` opens the note at the definition line, and `Go to
    /// marker` at the first marker line. The lines come from the whole
    /// text of `pick.from`.
    pub(super) fn run_footnote_item_in_facet(
        &mut self,
        pick: &super::link_menu::LinkMenuPick,
        item: super::link_menu::LinkItem,
        cx: &mut Context<Self>,
    ) {
        use super::link_menu::LinkItem;
        let Some(view) = self.state(pick.group).and_then(|s| s.facet.clone()) else {
            return;
        };
        match item {
            LinkItem::PeekFootnote => {
                let peek = view
                    .read(cx)
                    .footnote_peek_at(&pick.from, pick.at, &pick.target, cx);
                if let Some(peek) = peek {
                    self.open_facet_peek(pick.group, peek, cx);
                }
            }
            LinkItem::GoToDefinition | LinkItem::GoToMarker => {
                let view = view.read(cx);
                let jump = match &pick.target {
                    FollowTarget::FootnoteMarker { label, .. } => {
                        view.footnote_jump_to_definition(&pick.from, label)
                    }
                    target => view.footnote_follow(&pick.from, target),
                };
                if let Some(FootnoteFollow::Jump { to }) = jump {
                    self.open_note_at_line(pick.from.clone(), to.0, cx);
                }
            }
            _ => {}
        }
    }
}

impl Workspace {
    /// Close the Link menu and the footnote peek, the keyboard back where
    /// it was: something else takes the window (a modal, Preferences, a
    /// chord).
    pub(crate) fn close_transient_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_link_menu(window, cx);
        self.close_footnote_peek(cx);
    }

    /// [`Self::close_transient_overlays`] where there is no window at hand
    /// (the layout was replaced, a drag started).
    pub(super) fn forget_transient_overlays(&mut self, cx: &mut Context<Self>) {
        self.forget_link_menu(cx);
        self.close_footnote_peek(cx);
    }

    /// Close the Link menu and the peek that opened in `group`: the group
    /// is going, or shows another note.
    pub(super) fn forget_transient_overlays_of(&mut self, group: GroupId, cx: &mut Context<Self>) {
        self.forget_link_menu_of(group, cx);
        self.close_footnote_peek_of(group, cx);
    }

    /// Close the Link menu and the peek whose note is at or below `path`
    /// (renamed, moved or deleted): their links would follow from a stale
    /// path.
    pub(super) fn forget_transient_overlays_under(
        &mut self,
        path: &VaultPath,
        cx: &mut Context<Self>,
    ) {
        self.forget_link_menu_under(path, cx);
        self.close_footnote_peek_under(path, cx);
    }
}
