//! The footer under each answered turn, and the menu a right press on an
//! answer opens: the turn's own commands (Copy, Save as note, Save to the
//! wiki in a vault with a wiki, Regenerate, its sources). Each acts on its own turn, not on the selected one: the
//! handler selects the turn first, and the commands (which act on the
//! selected turn) follow.

use gpui_kit::base::TextSelection;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement as _, MouseButton,
    ParentElement as _, Styled as _, WeakEntity, Window, div,
};
use kimun_notes::ask::Turn;
use kimun_notes::logic::clipboard::Clipboard;

use super::{
    AskEvent, AskView, COPY_ANSWER, COPY_SELECTION, SELECTION_COPIED, footer_copy_id,
    footer_regenerate_id, footer_save_id, footer_save_wiki_id, has_sources, sources_label,
    sources_toggle_id,
};
use crate::clipboard::GpuiClipboard;
use crate::workspace::chrome::stop_press;

/// The sources button's tooltip: the key that does the same.
const SOURCES_TIP: &str = "Sources (s)";
const COPY_LABEL: &str = "Copy";
const SAVE_LABEL: &str = "Save as note";
pub(crate) const SAVE_WIKI_LABEL: &str = "Save to the wiki";
const REGENERATE_LABEL: &str = "Regenerate";

impl AskView {
    /// The footer of a done turn: Copy, Save as note, Save to the wiki (in
    /// a vault with a wiki), Regenerate and, with sources, the `N sources`
    /// toggle. Each button selects its turn first.
    pub(super) fn render_footer(&self, turn: &Turn, cx: &mut Context<Self>) -> AnyElement {
        let id = turn.id;
        let again = self.regenerate_check(id);
        let selected = self.selected_id() == Some(id);
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_1()
            // A press on a footer button must not reach the turn row, which
            // would select the turn before the button knows whether it was
            // the selected one (the sources button toggles only then).
            .on_mouse_down(MouseButton::Left, stop_press)
            .child(
                Button::new(footer_copy_id(id))
                    .ghost()
                    .small()
                    .label(COPY_LABEL)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.select_turn(id, cx);
                        cx.emit(AskEvent::Copy);
                    })),
            )
            .child(
                Button::new(footer_save_id(id))
                    .ghost()
                    .small()
                    .label(SAVE_LABEL)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.select_turn(id, cx);
                        cx.emit(AskEvent::Save);
                    })),
            )
            .when(self.offers_wiki_save(), |row| {
                row.child(
                    Button::new(footer_save_wiki_id(id))
                        .ghost()
                        .small()
                        .label(SAVE_WIKI_LABEL)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.select_turn(id, cx);
                            this.save_to_wiki();
                        })),
                )
            })
            .child(
                Button::new(footer_regenerate_id(id))
                    .ghost()
                    .small()
                    .label(REGENERATE_LABEL)
                    .disabled(again.is_err())
                    .when_some(again.err(), |b, why| b.tooltip(why))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.select_turn(id, cx);
                        this.regenerate(cx);
                    })),
            )
            .when(has_sources(turn), |row| {
                row.child(
                    Button::new(sources_toggle_id(id))
                        .ghost()
                        .small()
                        .label(sources_label(turn.sources.len()))
                        .tooltip(SOURCES_TIP)
                        .aria_expanded(self.sources_open && selected)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            // Another turn's button opens its sources (the part
                            // follows the selection); only the selected turn's
                            // button shuts them.
                            let was_selected = this.selected_id() == Some(id);
                            this.select_turn(id, cx);
                            if was_selected || !this.sources_open {
                                this.toggle_sources(window, cx);
                            }
                        })),
                )
            })
            .into_any_element()
    }
}

/// The menu a right press on the answer of turn `id` opens: Copy selection
/// (the text the mouse selected, off while nothing is), then the turn's
/// commands. The selection is read as the menu opens: a press on an item
/// would clear it before the item runs.
pub(super) fn answer_menu(
    view: WeakEntity<AskView>,
    id: u64,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, window, cx| {
        let selection = TextSelection::selected_text(window, cx).trim().to_string();
        let empty = selection.is_empty();
        let can_regenerate = view
            .read_with(cx, |this, _| this.regenerate_check(id).is_ok())
            .unwrap_or(false);
        let wiki = view
            .read_with(cx, |this, _| this.offers_wiki_save())
            .unwrap_or(false);
        let on_turn = |event: fn(&mut AskView, &mut Context<AskView>)| {
            let view = view.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
                view.update(cx, |this, cx| {
                    this.select_turn(id, cx);
                    event(this, cx);
                })
                .ok();
            }
        };
        menu.item(
            PopupMenuItem::new(COPY_SELECTION)
                .disabled(empty)
                .on_click({
                    let view = view.clone();
                    move |_, _, cx| {
                        let text = selection.clone();
                        view.update(cx, |_, cx| {
                            let clip: &mut dyn Clipboard = &mut GpuiClipboard::new(cx);
                            let notice = clip.copy(text, SELECTION_COPIED);
                            cx.emit(AskEvent::Notice(notice));
                        })
                        .ok();
                    }
                }),
        )
        .item(PopupMenuItem::new(COPY_ANSWER).on_click(on_turn(|_, cx| cx.emit(AskEvent::Copy))))
        .item(PopupMenuItem::new(SAVE_LABEL).on_click(on_turn(|_, cx| cx.emit(AskEvent::Save))))
        .when(wiki, |menu| {
            menu.item(
                PopupMenuItem::new(SAVE_WIKI_LABEL)
                    .on_click(on_turn(|this, _| this.save_to_wiki())),
            )
        })
        .item(
            PopupMenuItem::new(REGENERATE_LABEL)
                .disabled(!can_regenerate)
                .on_click(on_turn(|this, cx| this.regenerate(cx))),
        )
    }
}
