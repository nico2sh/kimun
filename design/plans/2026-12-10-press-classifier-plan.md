# One press classifier for the GUI editor view: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: one module decides what a press, a drag and a release do in a GUI `EditorView`, for editable and read-only text alike. The view gathers the facts, asks the module, and carries out the one outcome it gets back.

Architecture: a new module `gui/src/editor_view/press.rs` holds `PressState`, the only owner of the press state: the count base, the follow guard, the armed click-follow, the drag flag and the press point. `PressState::press` takes `PressFacts` and returns a `PressOutcome`. `moved` and `released` handle the rest of a click. The four pointer handlers become thin: facts in, one `match` on the outcome. The primary-modifier test moves into one function in `keymap.rs` (candidate 3). The read-only 400 ms clock goes, and the platform count is the only run rule (candidate 5).

Tech stack: Rust, GPUI through `gpui-kit` 0.12.

Spec: `design/specs/2026-12-10-click-select-design.md` (decisions 6 to 16, 27 to 31) and `design/adr/0043-mouse-follow-is-a-double-click.md` (amendment of 2026-12-10: the GUI uses the platform's click count).

Source: candidates 1, 3 and 5 of the architecture review of 2026-12-10, chosen by the user. Prerequisite: `design/plans/2026-12-10-follow-lookup-plan.md` (candidate 2) is built. This plan uses its `Follow` and `FollowMap`.

## Global constraints

- No behavior change except the one this plan names in "Named change". Every existing GUI pointer test passes, with only its helpers changed.
- The TUI and its `ClickRun` (`tui/src/app_screen/click_run.rs`) do not change. The list widgets (`files.rs`, `drawer_list.rs`, `chevron.rs`, `folder_chooser.rs`, `file_dialogs.rs`) do not change.
- The primary-modifier rule stays exact: the modifiers equal the platform's primary and nothing else, so Cmd+Shift is not primary.
- Run GUI tests with `--bin kimun-gui`, never `--lib`.
- A random GUI test fails in about one of three full runs under load. Run it again alone before you debug it.
- No absolute local paths in any file under `design/`.
- The user commits. Each task ends at a commit point, and the developer reports it. The developer does not run `git commit`.

## Named change

The read-only follow guard keeps only the platform's run rule. Today, a click follows, and then a press comes on the same cell within 400 ms. If the platform counts that press as 1, it is still a plain press today. After this plan, such a press is a new single click: it can arm and follow again. This matches the ADR 0043 amendment of 2026-12-10, which says that the GUI uses the platform's count and its double-click time. Task 2 names it in a test.

## Decisions this plan settles

1. The pointer is on the armed target while `FollowMap::at(position)` holds that same target. This replaces the caret test (`caret_on`). It reads the frame the hand came from, as candidate 2 does for the press.
2. The follow guard applies to every view: after any press that followed, a press that the platform counts as 2 or more in the same run is a plain press. In an editable view the count base already gives the same result, so nothing changes there.
3. One slop, `CLICK_SLOP` of 4 pixels, lives in `press.rs`. The footnote peek's `PRESS_SLOP` is the same value and uses it.
4. `EditorView::pressed_at()` and `EditorView::dragging()` keep their names and read `PressState`. Their callers in `facet.rs`, `facet/body.rs` and the tests do not change.

## Review focus

These cases can reach a user, and each one has a test in the task named.

1. A drag that starts on a read-only tag and leaves it, then comes back before the release, follows nothing. (Task 2)
2. The release happens outside the window (`pointer_move` sees no button). The armed follow and the drag both end, and the next press starts fresh. (Task 2)
3. A right press on a link with text selected copies, and opens no Link menu. (Task 2)
4. A press on the find bar row or the mode line row ends the count run. The next plain press is a single click. (Task 2)
5. New text arrives between the press and the release (`set_text_read_only`). The release follows nothing. (Task 3, the existing test `new_text_between_press_and_release_follows_nothing` must pass)

## File map

- Modify `gui/src/keymap.rs`: `Platform::is_primary` and `is_primary`.
- Modify the four primary-modifier sites: `gui/src/editor_view/pointer.rs`, `gui/src/editor_view/read_only.rs`, `gui/src/editor_element.rs` (near line 623), `gui/src/workspace.rs` (near line 3810).
- Create `gui/src/editor_view/press.rs`: `PressFacts`, `PressOutcome`, `PressState`, `CLICK_SLOP`, and `count_after` moved from `pointer.rs`. Pure, with unit tests. Also a test-only helper `press_counted` for the GUI tests.
- Modify `gui/src/editor_view/pointer.rs`: `pointer_down`, `pointer_move`, `pointer_up` become fact gathering and one `match`.
- Modify `gui/src/editor_view/read_only.rs`: `read_only_press`, `ReadOnlyClicks`, `PressedTarget`, `FOLLOW_GUARD`, `CLICK_SLOP`, `moved_past_slop`, `on_pressed_target` and `caret_on` go. What stays is the selection drop and the copy.
- Modify `gui/src/editor_view.rs`: the fields `dragging`, `pressed_at`, `count_base`, `clock` and `clicks_ro` become one `press: PressState`. `frozen_clock` and `set_clock` go.
- Modify `gui/src/workspace/footnote_peek.rs` (near line 686): use `press::CLICK_SLOP`.
- Modify the tests: `gui/src/workspace/facet_tests.rs`, `gui/src/workspace/follow_tests.rs`, `gui/src/workspace/footnote_peek_tests.rs`, `gui/src/ui_tests.rs`.

---

### Task 1: One primary-modifier test (candidate 3)

Files:
- Modify: `gui/src/keymap.rs`
- Modify: `gui/src/editor_view/pointer.rs`, `gui/src/editor_view/read_only.rs`, `gui/src/editor_element.rs`, `gui/src/workspace.rs`

Interfaces:
- Produces:
  - `pub(crate) fn is_primary(self, mods: Mods) -> bool` on `Platform`: `mods == self.primary()`.
  - `pub(crate) fn is_primary(mods: Mods, cx: &App) -> bool` in `keymap.rs`: the active platform's rule.
- Each of the four sites calls `keymap::is_primary`. `editor_element.rs` and `workspace.rs` convert with `crate::input::mods` first, as they do today.

- [ ] Step 1: Write the failing test in the `tests` module of `keymap.rs`.

```rust
#[test]
fn only_the_bare_primary_modifier_is_primary() {
    assert!(Platform::MacOs.is_primary(Mods::SUPER));
    assert!(!Platform::MacOs.is_primary(Mods::CTRL));
    assert!(!Platform::MacOs.is_primary(Mods { shift: true, ..Mods::SUPER }));
    assert!(Platform::LinuxWindows.is_primary(Mods::CTRL));
    assert!(!Platform::LinuxWindows.is_primary(Mods::SUPER));
    assert!(!Platform::LinuxWindows.is_primary(Mods::NONE));
}
```

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui keymap`. Expected: the build fails.
- [ ] Step 3: Add both functions, and change the four sites.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui keymap follow_tests facet_tests`. Expected: all pass.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `refactor(gui): one primary-modifier test`.

### Task 2: The press classifier

Files:
- Create: `gui/src/editor_view/press.rs`
- Modify: `gui/src/editor_view.rs` (declare the module)
- Modify: `gui/src/editor_view/pointer.rs` (move `count_after` and its three tests into `press.rs`)

Interfaces:
- Consumes: candidate 2's `Follow`, `PlaceholderPress` from `remote.rs`, `Button` and `Mods` from `kimun_notes::logic::input`.
- Produces, all `pub(crate)` in `press.rs`:

```rust
pub(crate) const CLICK_SLOP: f32 = 4.0;

pub(crate) struct PressFacts {
    pub button: Option<Button>,       // None: a button the editor ignores
    pub mods: Mods,
    pub primary: bool,                // keymap::is_primary(mods)
    pub click_count: usize,           // the platform's
    pub at: Point<Pixels>,
    pub read_only: bool,
    pub find_bar_open: bool,
    pub has_selection: bool,
    pub bar_row: Option<u16>,         // a press on the find bar or the mode line
    pub placeholder: Option<PlaceholderPress>,
    pub follow: Option<Follow>,       // FollowMap::at(at)
    pub link: Option<FollowTarget>,   // FollowMap::link_at(at)
    pub task_box: Option<(usize, String)>,
    pub on_drawn_image: bool,
}

pub(crate) enum PressOutcome {
    /// Focus the find bar field on this row (a left press), or nothing.
    BarRow(Option<u16>),
    /// Run a placeholder button.
    PlaceholderButton(PlaceholderPress),
    /// A press on a placeholder that does nothing.
    Swallowed,
    /// Open the Link menu for this target at the press point.
    LinkMenu(FollowTarget),
    /// Toggle the read-only task box.
    TaskToggle { row: usize, line: String },
    /// Place the caret, then follow this, if any (a primary press).
    FollowNow(Option<Follow>),
    /// A plain left press: `press_with_count` with this count.
    Place { count: usize },
    /// Any other press: `feed_pointer`, with `settle` true for a left press.
    Feed { left: bool },
}

#[derive(Default)]
pub(crate) struct PressState { /* count_base, followed, armed, dragging, at */ }

impl PressState {
    pub(crate) fn press(&mut self, facts: &PressFacts) -> PressOutcome;
    /// A drag step at `at`. `on_target` is whether `FollowMap::at(at)` is the armed target.
    pub(crate) fn moved(&mut self, at: Point<Pixels>, on_target: bool);
    /// The release, or `None` when it was not ours. Returns the target a
    /// read-only click follows. `on_target` as for `moved`.
    pub(crate) fn released(&mut self, on_target: bool) -> Option<FollowTarget>;
    /// The button went up where the view could not see it.
    pub(crate) fn lost(&mut self);
    /// New text: forget the armed target and the guard.
    pub(crate) fn reset(&mut self);
    pub(crate) fn dragging(&self) -> bool;
    pub(crate) fn pressed_at(&self) -> Point<Pixels>;
}
```

Rules of `press`, in this order. Each outcome also sets the count base (`count_after` with `plain` true only for `Place`), the drag flag and the armed target.
1. `bar_row` set: `BarRow(row if left)`. No drag.
2. A left press on a placeholder button: `PlaceholderButton`. In an editable view, a left or right press on a placeholder body: `Swallowed`. No drag.
3. A right press, `!has_selection`, `!find_bar_open`, and `link` set (in a read-only view also `!on_drawn_image`): `LinkMenu`. No drag.
4. Read-only, a plain left press on a `task_box`: `TaskToggle`. No drag.
5. A left press with `followed` set and `click_count >= 2`: `Feed { left: true }`, the guard kept. Drag. (candidate 5: no clock)
6. A primary left press with the find bar shut: `FollowNow(follow)`. In a read-only view, only a `Target` follows, and with no target it is `Feed { left: true }`. A follow sets `followed`. Drag.
7. A plain left press: `Place { count }`. In a read-only view with `count < 2` and a `Target` under it, arm that target. Drag.
8. Anything else: `Feed { left }`. Drag only for a left press.
- Any press with `click_count == 1` clears `followed` first.

Rules of `moved`: if `on_target` is false, the armed target is dropped. If `at` is more than `CLICK_SLOP` from the press point, it is dropped too. Rules of `released`: it ends the drag. If `on_target` is true, it returns the armed target, and that sets `followed`.

- [ ] Step 1: Write the failing unit tests in `press.rs`. Each test builds `PressFacts` with a small builder (`facts().left().count(2).read_only().on(target)`) and runs a sequence.

```rust
#[test] fn plain_presses_take_the_platform_count() {}             // moved count_after tests, all three
#[test] fn a_double_and_triple_plain_press_place_by_unit() {}     // Place { count: 2 }, Place { count: 3 }
#[test] fn a_primary_press_follows_now_and_ignores_the_count() {}
#[test] fn a_primary_press_with_the_find_bar_open_is_a_plain_press() {}
#[test] fn a_read_only_click_on_a_tag_follows_at_the_release() {}
#[test] fn a_read_only_double_click_on_a_tag_follows_once() {}     // press 1, release -> follow; press 2 -> Feed, no arm
#[test] fn a_press_counted_one_after_a_follow_arms_again() {}      // the named change
#[test] fn a_drag_past_the_slop_follows_nothing() {}
#[test] fn a_drag_that_leaves_the_target_and_comes_back_follows_nothing() {}   // Review focus 1
#[test] fn a_lost_release_ends_the_drag_and_the_armed_click() {}               // Review focus 2
#[test] fn a_right_press_with_a_selection_opens_no_link_menu() {}              // Review focus 3
#[test] fn a_bar_row_press_ends_the_count_run() {}                             // Review focus 4
#[test] fn a_right_press_on_a_drawn_image_in_read_only_opens_no_link_menu() {}
#[test] fn a_task_box_press_toggles_in_read_only_only() {}
#[test] fn a_placeholder_button_runs_and_starts_no_drag() {}
```

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui editor_view::press`. Expected: the build fails.
- [ ] Step 3: Write the module.
- [ ] Step 4: Run the same command. Expected: all pass.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `feat(gui): a press classifier for the editor view`.

### Task 3: The view carries out the outcome (candidates 1 and 5)

Files:
- Modify: `gui/src/editor_view/pointer.rs`, `gui/src/editor_view/read_only.rs`, `gui/src/editor_view.rs`
- Modify: `gui/src/workspace/footnote_peek.rs`
- Test: `gui/src/workspace/facet_tests.rs`, `gui/src/workspace/follow_tests.rs`, `gui/src/workspace/footnote_peek_tests.rs`, `gui/src/ui_tests.rs`

Interfaces:
- Consumes: Task 2's `PressState`, `PressFacts`, `PressOutcome`, Task 1's `keymap::is_primary`, candidate 2's `FollowMap` and `follow_at`.
- Produces: `#[cfg(test)] pub(crate) fn press_counted(window: &mut Window, at: Point<Pixels>, count: usize, mods: Modifiers, cx: &mut App)` in `press.rs`. It dispatches a `MouseDownEvent` and a `MouseUpEvent` with `click_count: count`.

Changes:
- `pointer_down` keeps the focus, the autocomplete close and the conversion. It builds `PressFacts`, calls `self.press.press(&facts)`, and runs one `match` on the outcome. Each arm does what the matching branch does today. `BarRow` focuses the row. `PlaceholderButton` runs the action. `LinkMenu` interrupts typing and emits `EditorEvent::LinkMenu`. `TaskToggle` emits `EditorEvent::TaskToggle`. `FollowNow` feeds the press and calls `follow_at`, or emits `EditorEvent::ReadOnlyFollow` in a read-only view. `Place` calls `press_with_count`. `Feed` calls `feed_pointer`. Then the view settles.
- `read_only_press` goes. Its rules are in `PressState`.
- `pointer_move` and `pointer_up` read `self.press.dragging()`, compute `on_target` from `self.follow_map`, and call `moved`, `lost` or `released`. A returned target emits `EditorEvent::ReadOnlyFollow`.
- `set_text_read_only` (near `editor_view.rs:408`) calls `self.press.reset()`.
- `frozen_clock`, `set_clock`, the `clock` field and every test use of them go. The test `a_slow_platform_double_click_on_a_tag_follows_once` keeps its presses and loses its stepping clock.
- The three `press_counted` copies (`facet_tests.rs:453`, `follow_tests.rs:72`, `footnote_peek_tests.rs:647`) call the shared helper.
- `footnote_peek.rs` uses `press::CLICK_SLOP` in place of `PRESS_SLOP`.

- [ ] Step 1: Change the tests first: the shared helper, no clock. Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui facet_tests follow_tests footnote_peek_tests ui_tests`. Expected: the build fails, because the helper does not exist yet.
- [ ] Step 2: Make the changes.
- [ ] Step 3: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui`. Expected: all pass. Run a failing test again alone before you debug it.
- [ ] Step 4: Count the sites. `rtk proxy grep -n "plain_count\|dragging =\|clicks_ro" gui/src/editor_view` must find nothing.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `refactor(gui): the editor view carries out one press outcome`.

### Task 4: Records and the full gate set

Files:
- Modify: `design/adr/0043-mouse-follow-is-a-double-click.md`: add one sentence at the end of the 2026-12-10 amendment: "The read-only follow guard also uses only the platform's count: the 400 ms same-cell rule is gone from the GUI."

- [ ] Step 1: Edit the ADR.
- [ ] Step 2: Run the full gate set from `.github/workflows/check.yml`. Read the file again first. Use `rtk proxy` for clippy and the tests. Expected: all pass.
- [ ] Step 3: Stop at a commit point and report it, with the gate results. Suggested message: `docs: the GUI follow guard uses the platform count`.

## Self-review record

- Candidate 1 is in Tasks 2 and 3. Candidate 3 is in Task 1. Candidate 5 is in Tasks 2, 3 and 4.
- Spec decisions 7, 8, 10, 12, 14 and 16 are rules 2, 3, 5, 6 and 7 of `press`. Decision 8 stays in the shared `press_with_count`.
- Names used across tasks: `is_primary`, `PressFacts`, `PressOutcome`, `PressState`, `CLICK_SLOP`, `press_counted`, `count_after`.

## Amendment, 2026-12-10: what Task 2 changed from the plan

- `PressFacts` has no `on_drawn_image`. The review of the follow-lookup plan removed `EditorView::on_drawn_image`, because the follow map holds no link under a drawn image or its note in a read-only view. Rule 3 reads `link` alone. The test `a_right_press_on_a_drawn_image_in_read_only_opens_no_link_menu` became `a_read_only_right_press_off_a_link_does_nothing`.
- Rule 8 gives `Swallowed` for a read-only press that is not left, not `Feed`. Today such a press (a middle press, a right press off any target) does nothing in read-only text, and is not fed to the editor.
- `PressState::armed()` is added. The view needs the armed target to tell `moved` and `released` whether the follow map still holds it (decision 1).
- `PlaceholderPress` derives `Clone, Debug, PartialEq` and is `pub(crate)`, because the outcome carries it.
- Named change, from decision 2. Decision 2 says that nothing changes in an editor that edits. That holds only for the second press of a run. In an editor that edits, every press of the run that a follow began, the platform counting it 2 or more, is now a plain press that follows and selects nothing:
  - The second press of a fast primary-modifier double-click no longer follows a second time, for example opening a web address twice. Test: `a_second_fast_primary_press_after_a_follow_follows_nothing`.
  - After a follow that keeps the view (a web link, a footnote peek, an image), two fast plain presses on the same spot no longer select a word. Before, the count base made them a single and a double click. Read-only text already behaved this way, so the editor now matches its sibling.
- A press of a button the editor ignores (`button: None`, back or forward) is `Swallowed` and changes no state, so a drag under way keeps its release. Test: `a_press_of_an_ignored_button_changes_nothing`.

## Amendment, 2026-12-10: what Task 3 changed from the plan

- `press.rs` also has `#[cfg(test)] press_down_counted`, the press without its release. `facet_tests.rs` needs it for its held presses (a drag follows). `press_counted` calls it, then sends the release.
- The Step 4 grep finds `self.dragging =` three times in `press.rs`. That file owns the press state, and the grep is for the view code. Outside `press.rs` the grep finds nothing.
- `EditorView::link_menu_target` is gone. Rule 3 of the classifier holds its rule, and nothing else called it.
- Step 1 and Step 2 ran as one edit, so the build failure of Step 1 was not seen on its own.
- Decision 1 reads the follow map of the last frame. If the map changes between the press and the release (a remote image finishes its load, a facet scrolls), or if the release lands outside the element within the slop, the click follows nothing. HEAD's caret test could follow there. Following nothing is the safe side, and the user clicks again.
