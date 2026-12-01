//! The kit's scrollbar on kimün's scroll panes.
//!
//! A pane that scrolls goes through [`scroll_frame`]: it makes the pane
//! scroll vertically, ties it to a `ScrollHandle`, and sets it in a
//! positioned, non-scrolling box that lays the kit's overlay scrollbar for
//! that same handle over its right edge. One handle for both, so the
//! scrollbar always follows the pane. The scrollbar must not be a child of
//! the scrolled box itself, or it would scroll away with the content.
//!
//! The kit owns the scrollbar's behaviour (shown while scrolling or under the
//! pointer, as the platform does; dragged or clicked to scroll; still under
//! reduced motion). Its colours come from the theme (`theme::apply_to_kit`).

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    Div, IntoElement, ParentElement as _, ScrollHandle, StatefulInteractiveElement, Styled as _,
    div,
};

/// `pane`, scrolling vertically through `scroll`, in a box that lays the
/// kit's vertical scrollbar for `scroll` over its right edge. The caller
/// keeps `scroll` to scroll the pane from code (a key, a reveal).
///
/// The box is a flex column that may shrink (`min_h_0`), so `pane` keeps
/// its own sizing inside it. The caller sizes the box as `pane` was sized in
/// its parent: `.flex_1()` for a pane that fills its column, nothing for one
/// held to a `max_h`.
#[track_caller]
pub(crate) fn scroll_frame<E>(pane: E, scroll: &ScrollHandle) -> Div
where
    E: StatefulInteractiveElement + IntoElement,
{
    div()
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .min_w_0()
        .child(pane.overflow_y_scroll().track_scroll(scroll))
        .vertical_scrollbar(scroll)
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::scroll::ScrollbarMode;
    use gpui_kit::{
        Context, Entity, InteractiveElement as _, IntoElement, Modifiers, MouseButton,
        ParentElement as _, Render, ScrollHandle, Styled as _, TestAppContext, VisualTestContext,
        Window, div, point, px, size,
    };

    use gpui_kit::test::TestWindowExt as _;

    use super::scroll_frame;

    const ROWS: usize = 100;
    const ROW: f32 = 20.;

    /// A pane of [`ROWS`] rows, each [`ROW`] tall, filling its window in a
    /// scroll frame: the shape of the Preferences content or the Ask turns.
    struct Pane {
        scroll: ScrollHandle,
    }

    impl Render for Pane {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let pane = div()
                .id("pane")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .children((0..ROWS).map(|ix| div().h(px(ROW)).child(format!("row {ix}"))));
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(scroll_frame(pane, &self.scroll).flex_1())
        }
    }

    fn open(cx: &mut TestAppContext) -> (Entity<Pane>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            // Shown at all times, so a press on the track lands whatever the
            // platform's scrollbar convention.
            gpui_kit::component::Theme::set_scrollbar_mode(ScrollbarMode::Always, cx);
        });
        let (view, cx) = cx.add_window_view(|_, _| Pane {
            scroll: ScrollHandle::new(),
        });
        cx.simulate_resize(size(px(400.), px(300.)));
        cx.update(|window, cx| window.render_frame(cx));
        (view, cx)
    }

    /// The scrollbar lies over the pane, not inside its scrolled content: it
    /// covers the pane's box and stays there when the pane scrolls.
    #[gpui_kit::test]
    fn the_scrollbar_overlays_the_pane_and_stays_put(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let pane = cx.update(|_, cx| view.read(cx).scroll.bounds());
        let overlay = cx.debug_bounds("scrollbar-overlay").expect("a scrollbar");
        assert_eq!(overlay, pane);
        cx.update(|_, cx| view.read(cx).scroll.set_offset(point(px(0.), px(-200.))));
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(cx.debug_bounds("scrollbar-overlay"), Some(pane));
    }

    /// A press low on the track scrolls the pane down to it: the scrollbar
    /// drives the pane's own scroll handle.
    #[gpui_kit::test]
    fn a_press_on_the_track_scrolls_the_pane(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let pane = cx.update(|_, cx| view.read(cx).scroll.bounds());
        let at = point(pane.right() - px(6.), pane.bottom() - px(10.));
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        let offset = cx.update(|_, cx| view.read(cx).scroll.offset());
        assert!(
            offset.y < px(-ROW * ROWS as f32 / 2.),
            "the pane scrolled down: {offset:?}"
        );
    }
}
