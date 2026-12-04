//! The shell's toolkit-free half (ADR-0050): which views the rail offers,
//! the empty slot's hint and the sizing floors in rems. The round trip
//! between the layout tree and the `[gui]` table is [`crate::shell_tree`];
//! the views' titles and names are `logic::view_registry`'s. The workspace
//! view renders and routes; everything here is plain data and tested
//! without a window.

use kimun_notes::logic::nav::DrawerView;
use kimun_notes::logic::view_registry;
use kimun_notes::logic::view_registry::Caps;

/// The rail's width, in rems: one icon cell plus its inset.
pub const RAIL_REMS: f32 = 3.0;
/// The width of a slot showing no view, in rems (a slot showing a view takes
/// the view's minimum, `view_registry`); such a slot is not drawn.
pub const SLOT_MIN_REMS: f32 = 10.0;
/// An editor group's minimum width, in rems: a readable line of text. The
/// editor never collapses; the slots beside it do first.
pub const EDITOR_MIN_REMS: f32 = 20.0;

/// The views the rail offers with `caps`, top to bottom, in the TUI rail's
/// order; the last (settings) is pinned to the bottom, as in the TUI. ASK
/// (the Thread, ADR-0053) is offered only while an AI provider is set up
/// (`caps.ask`); the rail is rebuilt from this list whenever that flips. A
/// view shown in a slot stays there when its cell goes.
pub fn rail_views(caps: Caps) -> &'static [DrawerView] {
    use std::sync::OnceLock;
    // One list per capability, built once from the registry: the rail is
    // read on every frame and every rail key, and never needs to own its
    // views.
    static LISTS: OnceLock<[Vec<DrawerView>; 2]> = OnceLock::new();
    let lists = LISTS.get_or_init(|| {
        [false, true].map(|ask| {
            let caps = Caps { ask };
            view_registry::all()
                .iter()
                .filter(|spec| view_registry::available(spec, caps))
                .map(|spec| spec.view)
                .collect()
        })
    });
    &lists[usize::from(caps.ask)]
}

/// Whether the window hosts `view` as a slot view the leader may open:
/// every view the rail can offer, whether or not its cell shows right now.
pub fn hosts(view: DrawerView) -> bool {
    view_registry::all().iter().any(|spec| spec.view == view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rail_offers_ask_only_with_an_ai_provider() {
        use DrawerView::*;
        let without = [Files, Find, Tags, Links, Outline, Config];
        assert_eq!(rail_views(Caps { ask: false }), without);
        // The TUI's ITEMS order: ASK right after FIND.
        assert_eq!(
            rail_views(Caps { ask: true }),
            [Files, Find, Ask, Tags, Links, Outline, Config]
        );
        // Settings stays pinned last either way.
        assert_eq!(rail_views(Caps { ask: true }).last(), Some(&Config));
        // ASK is hosted with its cell gone.
        assert!(hosts(Ask));
    }
}
