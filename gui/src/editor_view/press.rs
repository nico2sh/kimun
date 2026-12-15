//! The **press classifier** of an `EditorView`: what a press, a drag and
//! a release do, in editable and read-only text alike. The view gathers the
//! facts of a press ([`PressFacts`]), asks [`PressState::press`], and
//! carries out the one [`PressOutcome`] it gets back. [`PressState`] is the
//! only owner of the press state: the count base, the follow guard, the
//! armed click-follow, the drag flag and the press point.
//!
//! The run rule is the platform's click count alone (ADR 0043, amendment of
//! 2026-12-10). Spec: `design/specs/2026-12-10-click-select-design.md`.

use gpui_kit::{Pixels, Point};
use kimun_notes::logic::editor::claim::FollowTarget;
use kimun_notes::logic::input::{Button, Mods};

use super::follow_map::Follow;
use super::remote::PlaceholderPress;

/// How far, in pixels, the pointer may move between the press and the
/// release of a read-only click before it is a drag and follows nothing.
const CLICK_SLOP: f32 = 4.0;

/// Whether `to` lies within [`CLICK_SLOP`] pixels of `from`, the edge
/// included: a press or a release there still belongs to the click at
/// `from`.
pub(crate) fn within_slop(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    let dx = f32::from(to.x - from.x);
    let dy = f32::from(to.y - from.y);
    dx.hypot(dy) <= CLICK_SLOP
}

/// Whether the pointer is the pointing hand over a follow target: where a
/// click there follows. The press follows by the same rule (rule 6 of
/// [`PressState::press`]), so the hand and the click agree. In read-only text a plain click follows. In an
/// editor that edits only the primary-modifier click does, and not while the
/// find bar is open, where it is an ordinary press.
pub(crate) fn hand_over_targets(read_only: bool, primary_held: bool, find_bar_open: bool) -> bool {
    read_only || (primary_held && !find_bar_open)
}

/// What the view knows about a press, gathered before it acts.
#[derive(Clone, Debug)]
pub(crate) struct PressFacts {
    /// `None`: a button the editor ignores.
    pub button: Option<Button>,
    pub mods: Mods,
    /// `keymap::is_primary(mods)`.
    pub primary: bool,
    /// The platform's click count.
    pub click_count: usize,
    pub at: Point<Pixels>,
    pub read_only: bool,
    pub find_bar_open: bool,
    pub has_selection: bool,
    /// A press on the find bar or the mode line: its row below the text.
    pub bar_row: Option<u16>,
    /// What a press does on a remote placeholder, when it lands on one.
    pub placeholder: Option<PlaceholderPress>,
    /// `FollowMap::at(at)`.
    pub follow: Option<Follow>,
    /// `FollowMap::link_at(at)`.
    pub link: Option<FollowTarget>,
    /// The task box under the press, when the view reads one: its buffer
    /// row and line.
    pub task_box: Option<(usize, String)>,
}

/// The one thing a press does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PressOutcome {
    /// Focus the find bar field on this row (a left press), or nothing.
    BarRow(Option<u16>),
    /// Run a placeholder button.
    PlaceholderButton(PlaceholderPress),
    /// A press that does nothing: a placeholder body in an editor that
    /// edits, or a read-only press that is neither left nor a Link menu.
    Swallowed,
    /// Open the Link menu for this target at the press point.
    LinkMenu(FollowTarget),
    /// Toggle the task box under the press (rule 4).
    TaskToggle { row: usize, line: String },
    /// Place the caret, then follow this, if any (a primary press).
    FollowNow(Option<Follow>),
    /// A plain left press: `press_with_count` with this count.
    Place { count: usize },
    /// Any other press: `feed_pointer`, with `settle` true for a left press.
    Feed { left: bool },
}

/// The press state of one view.
#[derive(Debug, Default)]
pub(crate) struct PressState {
    /// The platform count of the last press that was not plain
    /// ([`count_after`]).
    count_base: usize,
    /// The last press followed, and the run it began goes on: a press the
    /// platform counts as 2 or more is a plain press.
    followed: bool,
    /// The read-only target a single plain press armed: its release on the
    /// same target follows.
    armed: Option<FollowTarget>,
    /// A left press is down, and its drag and release are ours.
    dragging: bool,
    /// Where the last press landed, in window points.
    at: Point<Pixels>,
}

impl PressState {
    /// Classify a press, and update the state for it. The rules, in order:
    ///
    /// 1. A press on the find bar or the mode line: [`PressOutcome::BarRow`].
    /// 2. A left press on a placeholder button runs it. In an editor that
    ///    edits, a press on a placeholder body does nothing.
    /// 3. A right press on a link, with nothing selected and the find bar
    ///    shut: the Link menu.
    /// 4. A left press on a task box toggles it. Read-only text toggles on a
    ///    plain press. An editor that edits toggles on a primary press with
    ///    the find bar shut.
    /// 5. A left press the platform counts as 2 or more right after a
    ///    press that followed: a plain press that follows nothing.
    /// 6. A primary left press with the find bar shut follows what the
    ///    follow map holds under it. Read-only text follows a text target
    ///    only.
    /// 7. A plain left press places the caret by the count. In read-only
    ///    text a single one on a text target arms a click-follow.
    /// 8. Any other press is fed to the editor. In read-only text a press
    ///    that is not left does nothing.
    ///
    /// A press of a button the editor ignores (back, forward) changes
    /// nothing and is [`PressOutcome::Swallowed`]. A press the platform
    /// counts as 1 begins a new run, and clears the
    /// guard of rule 5. Only a [`PressOutcome::Place`] counts as plain for
    /// the count base. A place, a follow and a left feed start a drag.
    pub(crate) fn press(&mut self, facts: &PressFacts) -> PressOutcome {
        // A button the editor ignores (back, forward) is no press at all: a
        // drag under way keeps its release, its armed click and the count.
        if facts.button.is_none() {
            return PressOutcome::Swallowed;
        }
        self.at = facts.at;
        self.armed = None;
        if facts.click_count <= 1 {
            self.followed = false;
        }
        let outcome = self.classify(facts);
        if !matches!(outcome, PressOutcome::Place { .. }) {
            count_after(&mut self.count_base, facts.click_count, false);
        }
        self.dragging = match outcome {
            PressOutcome::Place { .. } | PressOutcome::FollowNow(_) => true,
            PressOutcome::Feed { left } => left,
            _ => false,
        };
        outcome
    }

    /// Apply the rules of [`Self::press`]: it picks the outcome and changes
    /// the state the rule that matched sets (the count base of a plain
    /// press, the guard of a follow, the armed target).
    fn classify(&mut self, facts: &PressFacts) -> PressOutcome {
        let left = facts.button == Some(Button::Left);
        let right = facts.button == Some(Button::Right);
        if let Some(row) = facts.bar_row {
            return PressOutcome::BarRow(left.then_some(row));
        }
        match &facts.placeholder {
            Some(button @ PlaceholderPress::Button(..)) if left => {
                return PressOutcome::PlaceholderButton(button.clone());
            }
            Some(PlaceholderPress::Swallow) if !facts.read_only => return PressOutcome::Swallowed,
            _ => {}
        }
        if right
            && !facts.has_selection
            && !facts.find_bar_open
            && let Some(target) = &facts.link
        {
            return PressOutcome::LinkMenu(target.clone());
        }
        let plain = facts.mods == Mods::NONE;
        // Read-only text toggles on a plain press. An editor that edits
        // toggles on a primary press, where a plain press places the caret.
        let toggles = if facts.read_only {
            plain
        } else {
            facts.primary && !facts.find_bar_open
        };
        if left
            && toggles
            && let Some((row, line)) = &facts.task_box
        {
            return PressOutcome::TaskToggle {
                row: *row,
                line: line.clone(),
            };
        }
        if left && self.followed && facts.click_count >= 2 {
            return PressOutcome::Feed { left: true };
        }
        // The hand rule of an editor that edits: read-only text also
        // follows a plain click, at its release (rule 7).
        if left && hand_over_targets(false, facts.primary, facts.find_bar_open) {
            if !facts.read_only {
                self.followed = facts.follow.is_some();
                return PressOutcome::FollowNow(facts.follow.clone());
            }
            return match &facts.follow {
                Some(follow @ Follow::Target(_)) => {
                    self.followed = true;
                    PressOutcome::FollowNow(Some(follow.clone()))
                }
                _ => PressOutcome::Feed { left: true },
            };
        }
        if left && plain {
            let count = count_after(&mut self.count_base, facts.click_count, true);
            if facts.read_only
                && count < 2
                && let Some(Follow::Target(target)) = &facts.follow
            {
                self.armed = Some(target.clone());
            }
            return PressOutcome::Place { count };
        }
        if facts.read_only && !left {
            return PressOutcome::Swallowed;
        }
        PressOutcome::Feed { left }
    }

    /// A drag step at `at`. `on_target` is whether the follow map holds the
    /// armed target at `at`. Off it, or past [`CLICK_SLOP`] from the press,
    /// the drag is no click: the armed target is dropped for good.
    pub(crate) fn moved(&mut self, at: Point<Pixels>, on_target: bool) {
        if !on_target || !within_slop(self.at, at) {
            self.armed = None;
        }
    }

    /// The release of the press: the drag ends. Returns the target a
    /// read-only click follows: the armed one, when the release is on it
    /// (`on_target`, as for [`Self::moved`]). That follow starts the guard.
    pub(crate) fn released(&mut self, on_target: bool) -> Option<FollowTarget> {
        self.dragging = false;
        let target = self.armed.take().filter(|_| on_target)?;
        self.followed = true;
        Some(target)
    }

    /// The button went up where the view could not see it: the drag and
    /// the armed click end.
    pub(crate) fn lost(&mut self) {
        self.dragging = false;
        self.armed = None;
    }

    /// New text: forget the armed target and the guard.
    pub(crate) fn reset(&mut self) {
        self.armed = None;
        self.followed = false;
    }

    /// The target a read-only press armed, if the click can still follow.
    pub(crate) fn armed(&self) -> Option<&FollowTarget> {
        self.armed.as_ref()
    }

    /// A left press is down, and its drag and release are ours.
    pub(crate) fn dragging(&self) -> bool {
        self.dragging
    }

    /// Where the last press landed, in window points.
    pub(crate) fn pressed_at(&self) -> Point<Pixels> {
        self.at
    }
}

/// The count of a press among the plain left presses, over `base`, the
/// platform count of the last press that was not plain. A press that is not
/// `plain` sets the base and keeps its count. A plain press counts from the
/// base. A plain press the platform counts at or below the base began a new
/// run, which drops the base. So a plain press right after a Cmd+click is a
/// single click.
pub(super) fn count_after(base: &mut usize, click_count: usize, plain: bool) -> usize {
    if !plain {
        *base = click_count;
        click_count
    } else if click_count > *base {
        click_count - *base
    } else {
        *base = 0;
        click_count
    }
}

/// A left press at `at`, with `mods` held, that the platform counts as
/// press number `count` of a run. The button stays down (tests).
#[cfg(test)]
pub(crate) fn press_down_counted(
    window: &mut gpui_kit::Window,
    at: Point<Pixels>,
    count: usize,
    mods: gpui_kit::Modifiers,
    cx: &mut gpui_kit::App,
) {
    use gpui_kit::InputEvent as _;
    window.dispatch_event(
        gpui_kit::MouseDownEvent {
            button: gpui_kit::MouseButton::Left,
            position: at,
            modifiers: mods,
            click_count: count,
            first_mouse: false,
        }
        .to_platform_input(),
        cx,
    );
}

/// [`press_down_counted`], then its release at `at` (tests).
#[cfg(test)]
pub(crate) fn press_counted(
    window: &mut gpui_kit::Window,
    at: Point<Pixels>,
    count: usize,
    mods: gpui_kit::Modifiers,
    cx: &mut gpui_kit::App,
) {
    use gpui_kit::InputEvent as _;
    press_down_counted(window, at, count, mods, cx);
    window.dispatch_event(
        gpui_kit::MouseUpEvent {
            button: gpui_kit::MouseButton::Left,
            position: at,
            modifiers: mods,
            click_count: count,
        }
        .to_platform_input(),
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px};
    use kimun_core::toolkit::scan::LinkSpanKind;

    use crate::remote_placeholder::RemoteAction;

    fn tag() -> FollowTarget {
        FollowTarget::Label("idea".to_string())
    }

    fn link() -> FollowTarget {
        FollowTarget::Link {
            target: "bravo".to_string(),
            kind: LinkSpanKind::WikiLink,
        }
    }

    /// A plain left press with count 1 at (10, 10), in an editor that
    /// edits, on nothing.
    fn facts() -> PressFacts {
        PressFacts {
            button: Some(Button::Left),
            mods: Mods::NONE,
            primary: false,
            click_count: 1,
            at: point(px(10.), px(10.)),
            read_only: false,
            find_bar_open: false,
            has_selection: false,
            bar_row: None,
            placeholder: None,
            follow: None,
            link: None,
            task_box: None,
        }
    }

    impl PressFacts {
        fn count(mut self, n: usize) -> Self {
            self.click_count = n;
            self
        }
        fn right(mut self) -> Self {
            self.button = Some(Button::Right);
            self
        }
        fn middle(mut self) -> Self {
            self.button = Some(Button::Middle);
            self
        }
        fn primary(mut self) -> Self {
            self.mods = Mods::CTRL;
            self.primary = true;
            self
        }
        fn shift(mut self) -> Self {
            self.mods = Mods {
                shift: true,
                ..Mods::NONE
            };
            self
        }
        fn read_only(mut self) -> Self {
            self.read_only = true;
            self
        }
        fn on(mut self, target: FollowTarget) -> Self {
            self.link = Some(target.clone());
            self.follow = Some(Follow::Target(target));
            self
        }
        fn at(mut self, x: f32, y: f32) -> Self {
            self.at = point(px(x), px(y));
            self
        }
    }

    #[test]
    fn plain_presses_take_the_platform_count() {
        let mut base = 0;
        assert_eq!(count_after(&mut base, 1, true), 1);
        assert_eq!(count_after(&mut base, 2, true), 2);
        assert_eq!(count_after(&mut base, 3, true), 3);
    }

    #[test]
    fn a_plain_press_after_another_press_counts_from_one() {
        let mut base = 0;
        assert_eq!(count_after(&mut base, 1, false), 1, "a Cmd+click");
        assert_eq!(count_after(&mut base, 2, true), 1, "then a single click");
        assert_eq!(count_after(&mut base, 3, true), 2, "then a double click");
    }

    #[test]
    fn a_new_run_after_another_press_drops_the_base() {
        let mut base = 0;
        count_after(&mut base, 2, false);
        assert_eq!(count_after(&mut base, 1, true), 1, "a new run");
        assert_eq!(base, 0);
        assert_eq!(count_after(&mut base, 2, true), 2, "its double click");
    }

    #[test]
    fn a_press_of_an_ignored_button_changes_nothing() {
        // A back or forward button, during a read-only drag on a tag.
        let mut s = PressState::default();
        s.press(&facts().read_only().on(tag()));
        let mut side = facts().read_only().count(1);
        side.button = None;
        assert_eq!(s.press(&side), PressOutcome::Swallowed);
        assert!(s.dragging(), "the drag goes on");
        assert_eq!(s.armed(), Some(&tag()), "the click is still armed");
        assert_eq!(s.released(true), Some(tag()));
        // And the count base: a Cmd+click, a side press, a plain press.
        let mut s = PressState::default();
        s.press(&facts().primary());
        s.released(false);
        let mut side = facts().count(3);
        side.button = None;
        s.press(&side);
        assert_eq!(s.press(&facts().count(2)), PressOutcome::Place { count: 1 });
    }

    #[test]
    fn a_double_and_triple_plain_press_place_by_unit() {
        let mut s = PressState::default();
        assert_eq!(s.press(&facts()), PressOutcome::Place { count: 1 });
        assert_eq!(s.press(&facts().count(2)), PressOutcome::Place { count: 2 });
        assert_eq!(s.press(&facts().count(3)), PressOutcome::Place { count: 3 });
        assert!(s.dragging());
    }

    #[test]
    fn a_plain_press_after_a_modifier_press_counts_from_one() {
        let mut s = PressState::default();
        assert_eq!(s.press(&facts().shift()), PressOutcome::Feed { left: true });
        s.released(false);
        assert_eq!(s.press(&facts().count(2)), PressOutcome::Place { count: 1 });
    }

    #[test]
    fn a_primary_press_follows_now_and_ignores_the_count() {
        let mut s = PressState::default();
        assert_eq!(
            s.press(&facts().primary().on(link())),
            PressOutcome::FollowNow(Some(Follow::Target(link())))
        );
        assert!(s.dragging());
        s.released(false);
        // Off every target: it places the caret and follows nothing.
        assert_eq!(s.press(&facts().primary()), PressOutcome::FollowNow(None));
        s.released(false);
        // A plain press right after counts from one.
        assert_eq!(s.press(&facts().count(2)), PressOutcome::Place { count: 1 });
    }

    #[test]
    fn a_second_fast_primary_press_after_a_follow_follows_nothing() {
        // The guard covers an editor that edits too (decision 2 of the plan):
        // the second press of a fast Cmd double-click is a plain press.
        let mut s = PressState::default();
        let press = facts().primary().on(link());
        assert!(matches!(s.press(&press), PressOutcome::FollowNow(Some(_))));
        s.released(false);
        assert_eq!(
            s.press(&press.clone().count(2)),
            PressOutcome::Feed { left: true }
        );
    }

    #[test]
    fn a_primary_press_with_the_find_bar_open_is_a_plain_press() {
        let mut s = PressState::default();
        let mut press = facts().primary().on(link());
        press.find_bar_open = true;
        assert_eq!(s.press(&press), PressOutcome::Feed { left: true });
        assert!(s.dragging());
    }

    #[test]
    fn a_read_only_click_on_a_tag_follows_at_the_release() {
        let mut s = PressState::default();
        let press = facts().read_only().on(tag());
        assert_eq!(s.press(&press), PressOutcome::Place { count: 1 });
        assert_eq!(s.armed(), Some(&tag()));
        s.moved(press.at, true);
        assert_eq!(s.released(true), Some(tag()));
        assert!(!s.dragging());
        // An editor that edits never arms.
        let mut s = PressState::default();
        assert_eq!(
            s.press(&facts().on(tag())),
            PressOutcome::Place { count: 1 }
        );
        assert_eq!(s.released(true), None);
    }

    #[test]
    fn a_read_only_double_click_on_a_tag_follows_once() {
        let mut s = PressState::default();
        let press = facts().read_only().on(tag());
        s.press(&press);
        assert_eq!(s.released(true), Some(tag()));
        assert_eq!(
            s.press(&press.clone().count(2)),
            PressOutcome::Feed { left: true }
        );
        assert_eq!(s.armed(), None);
        assert_eq!(s.released(true), None, "follows once");
        assert_eq!(
            s.press(&press.clone().count(3)),
            PressOutcome::Feed { left: true }
        );
        assert_eq!(s.released(true), None);
    }

    #[test]
    fn a_read_only_primary_press_follows_a_target_only() {
        let mut s = PressState::default();
        assert_eq!(
            s.press(&facts().read_only().primary().on(tag())),
            PressOutcome::FollowNow(Some(Follow::Target(tag())))
        );
        s.released(false);
        let mut press = facts().read_only().primary().count(1);
        press.follow = Some(Follow::Remote {
            url: "https://example.com/a.png".to_string(),
            link: None,
        });
        assert_eq!(s.press(&press), PressOutcome::Feed { left: true });
    }

    #[test]
    fn a_press_counted_one_after_a_follow_arms_again() {
        // The named change: a press the platform counts as 1 is a new
        // click, even on the same cell right after a follow.
        let mut s = PressState::default();
        let press = facts().read_only().on(tag());
        s.press(&press);
        assert_eq!(s.released(true), Some(tag()));
        assert_eq!(s.press(&press), PressOutcome::Place { count: 1 });
        assert_eq!(s.armed(), Some(&tag()));
        assert_eq!(s.released(true), Some(tag()));
    }

    #[test]
    fn the_hand_shows_over_a_target_only_when_a_click_there_follows() {
        assert!(
            !hand_over_targets(false, false, false),
            "editable, no modifier"
        );
        assert!(
            hand_over_targets(false, true, false),
            "editable, modifier held"
        );
        assert!(!hand_over_targets(false, true, true), "find bar open");
        assert!(hand_over_targets(true, false, false), "read-only");
    }

    #[test]
    fn a_point_exactly_at_the_slop_is_within_it() {
        let from = point(px(10.), px(10.));
        assert!(within_slop(from, from));
        assert!(within_slop(from, point(px(14.), px(10.))), "4 px across");
        assert!(within_slop(from, point(px(10.), px(6.))), "4 px up");
        assert!(!within_slop(from, point(px(14.01), px(10.))), "just over");
        // The distance, not each axis: 3 px and 3 px is 4.24 px.
        assert!(!within_slop(from, point(px(13.), px(13.))));
    }

    #[test]
    fn a_drag_past_the_slop_follows_nothing() {
        let mut s = PressState::default();
        s.press(&facts().read_only().on(tag()).at(10., 10.));
        s.moved(point(px(12.), px(12.)), true);
        assert_eq!(s.armed(), Some(&tag()), "within the slop");
        s.moved(point(px(20.), px(10.)), true);
        assert_eq!(s.armed(), None);
        assert_eq!(s.released(true), None);
    }

    #[test]
    fn a_drag_that_leaves_the_target_and_comes_back_follows_nothing() {
        let mut s = PressState::default();
        s.press(&facts().read_only().on(tag()));
        s.moved(point(px(11.), px(10.)), false);
        s.moved(point(px(10.), px(10.)), true);
        assert_eq!(s.released(true), None);
    }

    #[test]
    fn a_lost_release_ends_the_drag_and_the_armed_click() {
        let mut s = PressState::default();
        s.press(&facts().read_only().on(tag()));
        s.lost();
        assert!(!s.dragging());
        assert_eq!(s.armed(), None);
        assert_eq!(
            s.press(&facts().read_only()),
            PressOutcome::Place { count: 1 }
        );
    }

    #[test]
    fn a_right_press_with_a_selection_opens_no_link_menu() {
        let mut s = PressState::default();
        assert_eq!(
            s.press(&facts().right().on(link())),
            PressOutcome::LinkMenu(link())
        );
        assert!(!s.dragging());
        let mut press = facts().right().on(link());
        press.has_selection = true;
        assert_eq!(s.press(&press), PressOutcome::Feed { left: false });
        let mut press = facts().right().on(link());
        press.find_bar_open = true;
        assert_eq!(s.press(&press), PressOutcome::Feed { left: false });
        assert!(!s.dragging());
    }

    #[test]
    fn a_bar_row_press_ends_the_count_run() {
        let mut s = PressState::default();
        let mut press = facts();
        press.bar_row = Some(1);
        assert_eq!(s.press(&press), PressOutcome::BarRow(Some(1)));
        assert!(!s.dragging());
        let mut right = facts().right();
        right.bar_row = Some(0);
        assert_eq!(s.press(&right), PressOutcome::BarRow(None));
        assert_eq!(s.press(&facts().count(2)), PressOutcome::Place { count: 1 });
    }

    #[test]
    fn a_read_only_right_press_off_a_link_does_nothing() {
        // The follow map holds no link under a drawn image, so a right press
        // there opens no Link menu, as off any target.
        let mut s = PressState::default();
        assert_eq!(
            s.press(&facts().read_only().right()),
            PressOutcome::Swallowed
        );
        assert_eq!(
            s.press(&facts().read_only().middle()),
            PressOutcome::Swallowed
        );
        assert!(!s.dragging());
        assert_eq!(
            s.press(&facts().read_only().right().on(tag())),
            PressOutcome::LinkMenu(tag())
        );
    }

    #[test]
    fn a_task_box_press_toggles_in_read_only_only() {
        let mut s = PressState::default();
        let mut press = facts().read_only();
        press.task_box = Some((2, "- [ ] a".to_string()));
        assert_eq!(
            s.press(&press),
            PressOutcome::TaskToggle {
                row: 2,
                line: "- [ ] a".to_string()
            }
        );
        assert!(!s.dragging());
        let mut press = facts();
        press.task_box = Some((2, "- [ ] a".to_string()));
        assert_eq!(s.press(&press), PressOutcome::Place { count: 1 });
        let mut press = facts().read_only().shift();
        press.task_box = Some((2, "- [ ] a".to_string()));
        assert_eq!(
            s.press(&press),
            PressOutcome::Feed { left: true },
            "a modifier"
        );
    }

    #[test]
    fn a_primary_press_on_a_task_box_toggles_in_an_editor_that_edits() {
        let mut s = PressState::default();
        let mut press = facts().primary();
        press.task_box = Some((2, "- [ ] a".to_string()));
        assert_eq!(
            s.press(&press),
            PressOutcome::TaskToggle {
                row: 2,
                line: "- [ ] a".to_string()
            }
        );
        assert!(!s.dragging());
        let mut press = facts().primary();
        press.task_box = Some((2, "- [ ] a".to_string()));
        press.find_bar_open = true;
        assert_ne!(
            s.press(&press),
            PressOutcome::TaskToggle {
                row: 2,
                line: "- [ ] a".to_string()
            },
            "the find bar is open: an ordinary press"
        );
        let mut press = facts().read_only().primary();
        press.task_box = Some((2, "- [ ] a".to_string()));
        assert!(
            !matches!(s.press(&press), PressOutcome::TaskToggle { .. }),
            "read-only text toggles on a plain press only"
        );
    }

    #[test]
    fn a_placeholder_button_runs_and_starts_no_drag() {
        let button = PlaceholderPress::Button(
            "https://example.com/a.png".to_string(),
            Some("example.com".to_string()),
            RemoteAction::Load,
        );
        for read_only in [false, true] {
            let mut s = PressState::default();
            let mut press = facts();
            press.read_only = read_only;
            press.placeholder = Some(button.clone());
            assert_eq!(
                s.press(&press),
                PressOutcome::PlaceholderButton(button.clone())
            );
            assert!(!s.dragging());
        }
        let mut s = PressState::default();
        let mut press = facts().right();
        press.placeholder = Some(PlaceholderPress::Swallow);
        assert_eq!(
            s.press(&press),
            PressOutcome::Swallowed,
            "a placeholder body"
        );
        assert!(!s.dragging());
    }

    #[test]
    fn reset_forgets_the_armed_click_and_the_guard() {
        let mut s = PressState::default();
        let press = facts().read_only().on(tag());
        s.press(&press);
        s.reset();
        assert_eq!(s.released(true), None);
        s.press(&press);
        s.released(true);
        s.reset();
        assert_eq!(
            s.press(&press.clone().count(2)),
            PressOutcome::Place { count: 2 }
        );
    }
}
