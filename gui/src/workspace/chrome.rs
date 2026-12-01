//! Chrome the tab pill and the group header share: the close affordance,
//! the unsaved dot, and the `Label (chord)` tooltip text; and the menu row
//! with a hint that the slot menu and the Files New menu share.

use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::Icon;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, div, rems,
};
use kimun_notes::logic::actions::ActionShortcuts;

use crate::{keymap, theme};

/// `label`, followed by the chord bound to `action` in parentheses, or bare
/// `label` when `action` is unbound.
pub(crate) fn tooltip_with_chord(label: &str, action: &ActionShortcuts, cx: &App) -> SharedString {
    match keymap::chord_label(cx, action) {
        Some(chord) => format!("{label} ({chord})").into(),
        None => label.to_string().into(),
    }
}

/// An element id made of a `prefix` and a position, for the `at`-th of a
/// kind of element (a tab pill, a group). Tests look these up by the same
/// `(prefix, at)` pair.
pub(crate) fn indexed_id(prefix: &'static str, at: usize) -> ElementId {
    ElementId::NamedInteger(prefix.into(), at as u64)
}

/// The title of a tab or group as a screen reader says it: `title`, then
/// ", unsaved" when `dirty`.
pub(crate) fn spoken_label(title: &SharedString, dirty: bool) -> SharedString {
    if dirty {
        format!("{title}, unsaved").into()
    } else {
        title.clone()
    }
}

/// The left-press handler of a control inside a drag handle: a press here
/// is the control's, not its parent's drag handle, so it stops there.
pub(crate) fn stop_press(_: &gpui_kit::MouseDownEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

/// The close glyph: the kit's own close icon (its dialogs and toasts draw
/// it), carried by the default bundle. Lucide's `x` is not bundled.
pub(crate) const CLOSE_ICON: IconName = IconName::Close;

/// The facet view's glyph: the kit's funnel (a filter), the toggle button's
/// icon and the mark on a facet group's title and tab. The default bundle
/// leaves it out; the app's asset source adds it ([`crate::assets`]).
pub(crate) const FACET_ICON: IconName = IconName::Funnel;

/// A collection group's Refresh button glyph (in place of the funnel): the
/// kit's `refresh-cw`, carried by the default bundle.
pub(crate) const REFRESH_ICON: IconName = IconName::RefreshCw;

/// The facet mark: [`FACET_ICON`] drawn small and muted, an icon element
/// (never a text prefix), named for screen readers. The caller sets its id
/// and its colour.
pub(crate) fn facet_mark(id: ElementId) -> impl Styled + IntoElement {
    div()
        .id(id)
        .test_support()
        .role(Role::Image)
        .aria_label("Facet view")
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .child(Icon::new(FACET_ICON).size_3())
}

/// A close button: the close icon, the hover fill, a tooltip, and a click
/// that stops propagating (the host's own click does not follow) before
/// `on_close` runs. The caller sets the size, the rounding and whether it
/// shrinks: those differ between the tab pill and the group header.
pub(crate) fn close_button(
    id: ElementId,
    label: &'static str,
    tip: SharedString,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl Styled + IntoElement {
    let hover = theme::hover_background(&theme::current(cx));
    div()
        .id(id)
        .test_support()
        .role(Role::Button)
        .aria_label(label)
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(hover))
        .child(Icon::new(CLOSE_ICON).size_3())
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_mouse_down(gpui_kit::MouseButton::Left, stop_press)
        .on_click(move |event, window, cx| {
            cx.stop_propagation();
            on_close(event, window, cx);
        })
}

/// The small dot that marks unsaved text. The caller adds `flex_none` where
/// its row needs it.
pub(crate) fn unsaved_dot(id: ElementId, cx: &App) -> impl Styled + IntoElement {
    div()
        .id(id)
        .test_support()
        .size(rems(0.375))
        .rounded_full()
        .bg(theme::unsaved(&theme::current(cx)))
}

/// The id of a hinted menu row's hint, inside its row
/// ([`hinted_menu_item`]).
pub(crate) const MENU_HINT_ID: &str = "menu-hint";

/// A popup menu item with a hint: `label` at the left and, when `hint`
/// gives one (a chord, read as the menu draws), the hint small and muted at
/// the right, its own labelled text so a screen reader says it (the note
/// menu's form). The item is named by `label` and its row has the id `id`.
/// A `tip` (why the item is off) is the row's tooltip and description.
pub(crate) fn hinted_menu_item(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tip: Option<SharedString>,
    hint: impl Fn(&App) -> Option<SharedString> + 'static,
) -> PopupMenuItem {
    let id = id.into();
    let label = label.into();
    PopupMenuItem::element({
        let label = label.clone();
        move |_, cx| {
            let muted = theme::muted(&theme::current(cx));
            let hint = hint(cx).map(|hint| {
                div()
                    .id(MENU_HINT_ID)
                    .test_support()
                    .role(Role::Label)
                    .aria_label(hint.clone())
                    .text_xs()
                    .text_color(muted)
                    .child(hint)
            });
            div()
                .id(id.clone())
                .test_support()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .w_full()
                .child(label.clone())
                .children(hint)
                .when_some(tip.clone(), |row, tip| {
                    row.aria_description(tip.clone())
                        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                })
        }
    })
    .accessibility_label(label)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use gpui_kit::TestAppContext;

    use super::*;
    use crate::keymap::{Keymap, Platform};

    #[gpui_kit::test]
    fn the_tooltip_names_the_chord_only_when_bound(cx: &mut TestAppContext) {
        cx.update(|cx| keymap::init(cx, Keymap::defaults(Platform::LinuxWindows)));
        let bound = cx.read(|cx| tooltip_with_chord("New tab", &ActionShortcuts::NewTab, cx));
        let chord = cx
            .read(|cx| keymap::chord_label(cx, &ActionShortcuts::NewTab))
            .expect("NewTab is bound by default");
        assert_eq!(bound.as_ref(), format!("New tab ({chord})"));

        let unbind = BTreeMap::from([(String::from(ActionShortcuts::NewTab), Vec::new())]);
        let (keymap, errors) = Keymap::load(Platform::LinuxWindows, &unbind);
        assert!(errors.is_empty(), "{errors:?}");
        cx.update(|cx| keymap::init(cx, keymap));
        let bare = cx.read(|cx| tooltip_with_chord("New tab", &ActionShortcuts::NewTab, cx));
        assert_eq!(bare.as_ref(), "New tab");
    }
}
