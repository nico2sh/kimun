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
//! the window's bottom edge. It is 60 editor cells wide and at most
//! [`PEEK_MAX_ROWS`] lines high: a heading with the footnote number and
//! label, the definition, and the "Go to definition" row. A longer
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
use std::num::NonZeroU64;
use std::rc::Rc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ThemeStyled as _;
use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Bounds, ClickEvent, Context, DispatchPhase, Entity,
    EventEmitter, InteractiveElement as _, IntoElement, KeyDownEvent, MouseDownEvent,
    ParentElement as _, Pixels, Point, Render, Role, ScrollEvent, ScrollHandle, Size,
    StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, anchored,
    canvas, deferred, div, point, px, rems,
};
use kimun_core::nfs::VaultPath;
use kimun_notes::logic::actions::ActionShortcuts;
use kimun_notes::logic::editor::claim::FollowTarget;
use kimun_notes::logic::editor::footnote::{
    GO_TO_DEFINITION, PEEK_MAX_COLS, PEEK_MAX_ROWS, PeekContent, missing_message,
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
}

/// The peek's view: the definition in a read-only editor that never takes
/// the keyboard, and the "Go to definition" row. A broken marker shows
/// [`missing_message`] and no row.
pub(crate) struct FootnotePeekView {
    content: PeekContent,
    /// The editor cells of the editor the peek opened from.
    cells: CellMetrics,
    body: Option<Entity<EditorView>>,
    scroll: ScrollHandle,
    _body_events: Option<Subscription>,
}

impl EventEmitter<FootnotePeekEvent> for FootnotePeekView {}

impl FootnotePeekView {
    pub(crate) fn new(content: PeekContent, cells: CellMetrics, cx: &mut Context<Self>) -> Self {
        let body = match &content {
            PeekContent::Definition { text, .. } => {
                Some(cx.new(|cx| EditorView::new_peek_body(text, cx)))
            }
            PeekContent::Missing { .. } => None,
        };
        let events = body.as_ref().map(|body| {
            cx.subscribe(body, |_, _, event: &EditorEvent, cx| {
                if let EditorEvent::ReadOnlyFollow { target } = event {
                    cx.emit(FootnotePeekEvent::Follow(target.clone()));
                }
            })
        });
        Self {
            content,
            cells,
            body,
            scroll: ScrollHandle::new(),
            _body_events: events,
        }
    }

    pub(crate) fn content(&self) -> &PeekContent {
        &self.content
    }

    /// The definition's read-only editor; `None` for a broken marker.
    #[cfg(test)]
    pub(crate) fn body(&self) -> Option<&Entity<EditorView>> {
        self.body.as_ref()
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

    /// The tallest the definition gets: [`PEEK_MAX_ROWS`] lines less the
    /// heading and the "Go to definition" row, plus the editor pane's
    /// padding.
    fn body_max_height(&self, window: &Window) -> Pixels {
        let lines = f32::from(PEEK_MAX_ROWS - 2);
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

/// Where a peek opened, which decides how it stays open and how it jumps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PeekSource {
    /// A marker in an editor group's editor, starting at `marker`
    /// (row, col). `caret` is where the caret was when the peek opened: on
    /// the marker after a follow, anywhere after the Link menu's `Peek
    /// footnote`. A caret move closes the peek.
    /// `revision` is the content revision of the text the peek was read
    /// from: an edit closes it.
    Editor {
        marker: (usize, usize),
        caret: (usize, usize),
        revision: NonZeroU64,
    },
    /// A marker in a facet view piece of the peek's note. The view has no
    /// caret: Esc, a press outside, a wheel step, a key and a new plan of
    /// the view close the peek. `plan` is the view's plan revision at open.
    /// Its jumps open the note in an editor.
    Facet { plan: u64 },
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
    pub(crate) source: PeekSource,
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
    pub(crate) source: PeekSource,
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
            source,
            cells,
        } = at;
        let view = cx.new(|cx| FootnotePeekView::new(content, cells, cx));
        let events = cx.subscribe(&view, Self::on_footnote_peek_event);
        self.footnote_peek = Some(OpenFootnotePeek {
            group,
            note,
            view,
            anchor,
            source,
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
        let content = open.view.read(cx).content().clone();
        let PeekContent::Definition { label, line, .. } = content else {
            return true;
        };
        match open.source {
            PeekSource::Editor { marker, .. } => {
                if let Some(state) = self.state(open.group) {
                    state.editor.update(cx, |view, cx| {
                        view.editor.jump_to_footnote_definition(&label, marker);
                        cx.notify();
                    });
                }
            }
            // A facet view has no caret: the note opens in an editor at
            // the definition (rule 27).
            PeekSource::Facet { .. } => self.open_note_at_line(open.note, line, cx),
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
        match target {
            FollowTarget::FootnoteMarker {
                label, row, col, ..
            } => {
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
                let Some(content) = view.editor.footnote_peek(&label) else {
                    return false;
                };
                let revision = view.editor.content_revision();
                let caret = view.editor.cursor();
                self.open_footnote_peek(
                    PeekAt {
                        group,
                        note,
                        anchor,
                        source: PeekSource::Editor {
                            marker: (row, col),
                            caret,
                            revision,
                        },
                        cells,
                    },
                    content,
                    cx,
                );
                true
            }
            FollowTarget::FootnoteDefinition { label, .. } => editor.update(cx, |view, cx| {
                let jumped = view.editor.jump_to_footnote_reference(&label);
                cx.notify();
                jumped
            }),
            FollowTarget::Link { .. } | FollowTarget::Label(_) => false,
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
        // A press in the peek acted and closes it. The press that follows
        // at the same spot (the second half of a double-click) must not
        // reach the text that the peek covered.
        self.footnote_peek_press = open.pressed.get();
        match event {
            FootnotePeekEvent::GoToDefinition => {
                self.footnote_peek_jump(cx);
            }
            FootnotePeekEvent::Follow(target) => {
                let note = open.note.clone();
                let group = open.group;
                let facet = matches!(open.source, PeekSource::Facet { .. });
                self.close_footnote_peek(cx);
                if !facet && let Some(state) = self.state(group) {
                    state
                        .editor
                        .update(cx, |view, _| view.editor.forget_footnote_trail());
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
        let (group, source) = (open.group, open.source.clone());
        let region = self.layout.region();
        let shown = region.groups(region.shown()).contains(&group);
        let fresh = !resized
            && shown
            && self.state(group).is_some_and(|state| match source {
                PeekSource::Editor {
                    caret, revision, ..
                } => {
                    let editor = &state.editor.read(cx).editor;
                    state.facet.is_none()
                        && editor.content_revision() == revision
                        && editor.cursor() == caret
                }
                PeekSource::Facet { plan } => state
                    .facet
                    .as_ref()
                    .is_some_and(|view| view.read(cx).plan_revision() == plan),
            });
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
        if key == KeyInput::plain(Key::Esc) {
            self.close_footnote_peek(cx);
            cx.stop_propagation();
            return;
        }
        if key == KeyInput::plain(Key::PageDown) || key == KeyInput::plain(Key::PageUp) {
            open.view.read(cx).page(key.key == Key::PageDown);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let ctx = self.key_ctx(cx);
        let follow = keymap::active(cx).resolve(key, ctx) == Some(&ActionShortcuts::FollowLink);
        if follow {
            return;
        }
        self.close_footnote_peek(cx);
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
        let width = px(open.view.read(cx).cells.width() * f32::from(PEEK_MAX_COLS));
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
                            .update(cx, |this, cx| this.close_footnote_peek(cx))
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
            .w(width)
            .popover_style(cx)
            .capture_any_mouse_down(move |event, _, _| pressed.set(Some(event.position)))
            // A press outside closes the peek and goes on to what is under
            // it.
            .on_mouse_down_out(move |_, _, cx| {
                workspace
                    .update(cx, |this, cx| this.close_footnote_peek(cx))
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

/// How far, in pixels, the press after one that acted in the peek may land
/// from it and still be its double-click's second half.
const PRESS_SLOP: f32 = 4.0;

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
                let dx = f32::from(event.position.x - at.x);
                let dy = f32::from(event.position.y - at.y);
                // The platform counts a double-click's second press as 2.
                if event.click_count >= 2 && dx.hypot(dy) <= PRESS_SLOP {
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
    /// definition` and `Go to reference` jump. The caret stays where it was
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
            (LinkItem::GoToReference, target @ FollowTarget::FootnoteDefinition { .. }) => {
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
                source: PeekSource::Facet { plan },
                cells,
            },
            content,
            cx,
        );
    }

    /// Run a footnote item of the Link menu that `pick` opened in a facet
    /// view: `Peek footnote` opens the peek as a click on the marker does,
    /// `Go to definition` opens the note at the definition line, and `Go to
    /// reference` at the first marker line. The lines come from the whole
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
            LinkItem::GoToDefinition | LinkItem::GoToReference => {
                let line = view.read(cx).footnote_jump_line(&pick.from, &pick.target);
                if let Some(line) = line {
                    self.open_note_at_line(pick.from.clone(), line, cx);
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
