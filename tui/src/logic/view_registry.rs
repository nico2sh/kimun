//! The static registry of built-in views: the lookup table the layout tree
//! uses for ids, titles, names, minimum sizes and availability. Toolkit-free.
//! Sizes are in units (1 unit = 1 rem in the GUI).

use crate::ask::availability::AgentState;
use crate::logic::nav::DrawerView;

/// What a view needs before it is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    Nothing,
    /// An AI provider for Ask (`Caps::ask`).
    Ask,
}

/// Which gated views are offered now. A UI rebuilds its rail when the value
/// changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Caps {
    /// ASK appears when the in-app agent is set up (`llm.toml` loads).
    pub ask: bool,
}

impl Caps {
    /// The capabilities that what `llm.toml` says grants: only a ready agent
    /// offers ASK.
    pub fn from_agent(agent: AgentState) -> Self {
        Self {
            ask: agent == AgentState::Ready,
        }
    }
}

/// View ids that older versions wrote and this one no longer has. A saved
/// layout that names one still loads: the view is skipped with a warning.
const REMOVED_IDS: [&str; 1] = ["semantic"];

/// Whether `id` names a view that an older version had and this one removed.
pub fn is_removed(id: &str) -> bool {
    REMOVED_IDS.contains(&id)
}

/// One built-in view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewSpec {
    pub id: &'static str,
    pub view: DrawerView,
    /// Slot header title.
    pub title: &'static str,
    /// Interface name (rail tooltip, accessible name).
    pub name: &'static str,
    pub needs: Needs,
    /// Minimum (width, height) in units.
    pub min: (f64, f64),
    /// Where an unplaced view first opens: true only for ASK (right side).
    pub home_right: bool,
}

const MIN: (f64, f64) = (10.0, 6.0);
const ASK_MIN: (f64, f64) = (18.0, 12.0);

// The one source of every view's slot-header title and interface name;
// the GUI reads them from here.
const fn s(
    id: &'static str,
    view: DrawerView,
    title: &'static str,
    name: &'static str,
    needs: Needs,
) -> ViewSpec {
    ViewSpec {
        id,
        view,
        title,
        name,
        needs,
        min: MIN,
        home_right: false,
    }
}

static TABLE: [ViewSpec; 7] = [
    s("files", DrawerView::Files, "Files", "Files", Needs::Nothing),
    s("find", DrawerView::Find, "Find", "Find", Needs::Nothing),
    ViewSpec {
        id: "ask",
        view: DrawerView::Ask,
        title: "Ask",
        name: "Ask",
        needs: Needs::Ask,
        min: ASK_MIN,
        home_right: true,
    },
    s("tags", DrawerView::Tags, "Tags", "Tags", Needs::Nothing),
    s("links", DrawerView::Links, "Links", "Links", Needs::Nothing),
    s(
        "outline",
        DrawerView::Outline,
        "Outline",
        "Outline",
        Needs::Nothing,
    ),
    s(
        "config",
        DrawerView::Config,
        "Settings",
        "Settings",
        Needs::Nothing,
    ),
];

/// Every built-in view, in rail order.
pub fn all() -> &'static [ViewSpec] {
    &TABLE
}

pub fn by_id(id: &str) -> Option<&'static ViewSpec> {
    TABLE.iter().find(|s| s.id == id)
}

pub fn spec(view: DrawerView) -> &'static ViewSpec {
    TABLE
        .iter()
        .find(|s| s.view == view)
        .expect("every DrawerView has a spec")
}

/// Whether `spec`'s view is offered with `caps`.
pub fn available(spec: &ViewSpec, caps: Caps) -> bool {
    match spec.needs {
        Needs::Nothing => true,
        Needs::Ask => caps.ask,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawer_view_has_exactly_one_spec() {
        for v in DrawerView::ALL {
            assert_eq!(all().iter().filter(|s| s.view == v).count(), 1, "{v:?}");
            assert_eq!(spec(v).view, v);
        }
        assert_eq!(all().len(), DrawerView::ALL.len());
    }

    #[test]
    fn ids_are_unique_and_round_trip_through_from_id() {
        for s in all() {
            assert_eq!(DrawerView::from_id(s.id), Some(s.view));
            assert_eq!(s.id, s.view.id());
            assert_eq!(by_id(s.id).map(|x| x.view), Some(s.view));
            assert_eq!(all().iter().filter(|o| o.id == s.id).count(), 1);
        }
        assert!(by_id("nope").is_none());
    }

    #[test]
    fn ask_needs_ask_and_files_needs_nothing() {
        let none = Caps::default();
        let ask = Caps { ask: true };
        assert!(available(spec(DrawerView::Files), none));
        assert!(!available(spec(DrawerView::Ask), none));
        assert!(available(spec(DrawerView::Ask), ask));
        assert_eq!(spec(DrawerView::Ask).needs, Needs::Ask);
        assert_eq!(spec(DrawerView::Files).needs, Needs::Nothing);
        assert!(spec(DrawerView::Ask).home_right);
        assert_eq!(all().iter().filter(|s| s.home_right).count(), 1);
    }

    #[test]
    fn only_a_ready_agent_offers_ask() {
        assert!(Caps::from_agent(AgentState::Ready).ask);
        assert!(!Caps::from_agent(AgentState::Missing).ask);
        assert!(!Caps::from_agent(AgentState::Broken("bad")).ask);
    }

    #[test]
    fn the_removed_semantic_view_is_known_as_removed() {
        assert!(is_removed("semantic"));
        assert!(by_id("semantic").is_none());
        assert!(!is_removed("files"));
        assert!(!is_removed("nope"));
    }

    #[test]
    fn minimums_are_positive() {
        for s in all() {
            assert!(s.min.0 > 0.0 && s.min.1 > 0.0, "{}", s.id);
        }
        assert_eq!(spec(DrawerView::Ask).min, (18.0, 12.0));
        assert_eq!(spec(DrawerView::Files).min, (10.0, 6.0));
    }
}
