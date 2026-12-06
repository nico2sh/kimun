# One zoom-frame module: implementation plan

> For agentic workers: use superpowers:subagent-driven-development or superpowers:executing-plans to build this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking. Do not commit, stage or push. The owner commits.

Goal: one module owns the zoom key's life in each frame and gives the render code one `ZoomDraw` value. A leaf change during a zoom motion then starts from the rectangle on screen.

Architecture: a new module, `gui/src/workspace/zoom_frame.rs`, holds `ZoomFrame`, a plain state value with no window. `motion_frame` asks it twice per frame: once before the presence store samples, to learn whether the zoom key snaps. It asks again after the sample, to learn what is drawn. It stores the answer. The render code reads the stored `ZoomDraw` and never borrows the motion store for the zoom. The presence store keeps no zoom policy: `ZoomSnapshot`, its `remember` and `recall`, `FrameFacts.tab_changed` and `Motion::last_tab` go away.

Tech stack: Rust, GPUI through `gpui_kit`, the `kimun_notes` logic crate (read only).

Brief: the leader's handoff of 2026-12-06 22:21 (candidate 1 of the architecture review). No spec exists, because this is a refactor of accepted code. The records are `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md` (amendment of 2026-12-06, item 4, and its "As built" note) and `design/plans/2026-12-06-zoom-return-and-motion-plan.md` (planner decision 1, the presence key).

## Decisions

The owner settled these questions on 2026-12-06.

1. The plan fixes the one-frame jump. If the zoom's leaf changes while a zoom motion runs, the rectangle starts from where it is on screen and moves to the new end. ADR-0060 amendment item 4 asks for this.
2. At such a leaf change, the view inside the rectangle changes at once to the new leaf. A crossfade is not allowed, because it draws two views (ADR-0060 decision 9).
3. `ZoomDraw` is computed once per frame, in `motion_frame`, and stored. Every reader runs in the render pass after `motion_frame` (`render_body` calls `refit`, then `motion_frame`, then draws).
4. `FrameFacts.tab_changed` and `Motion::last_tab` move into the zoom module, because no other key uses them. `Motion::frame_facts` returns `SnapFacts` again.

The planner also decided these points:

5. The new module is `gui/src/workspace/zoom_frame.rs`. It holds state and rules only. `gui/src/workspace/zoom_motion.rs` keeps the drawing. Candidate 2 (a draw plan per frame) can grow from `ZoomDraw` in `zoom_frame.rs`. Candidate 3 (one builder for the zoomed view) can live in `zoom_motion.rs`. Neither is planned here.
6. The `MotionKey::Zoom` spec stays in `motion_specs`, because `sample_all` drops an entry that no spec asks for. The module builds it (`ZoomFrame::spec`), so the policy stays in one place.

## Global constraints

- Only the GUI crate (`gui/`) changes. The logic crate (`tui/src/logic/`) and the TUI do not change.
- Do not change the presence store's general mechanism (`Motion`, `sample_all`, `Motion::sample`, `Weights`) beyond what removing the zoom policy needs. If the plan needs more, stop and ask the owner.
- The behavior at rest and every zoom motion that has no leaf change stay the same. The integration tests in `gui/src/workspace/zoom_motion_tests.rs` and `zoom_tests.rs` stay green with no change to their assertions.
- Doc comments: plain English, short sentences, active voice, no semicolons, no em-dashes. No absolute local path in a record.

## Rules for developer and reviewer

These rules come from the leader's handoff, word for word.

- Do not commit, stage or push.
- Put agent reports, task briefs and diffs in `.superpowers/`, never in `design/`.
- Run GUI tests with `rtk proxy cargo test -p kimun-gui --bin kimun-gui <filter>`. The plan must not use `--lib`, because the GUI crate has no library target.
- Run the full gate set at the end, after `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +`, and run `cargo fmt --all -- --check` again last:

```bash
cargo fmt --all -- --check
python3 .github/scripts/check-host-fs.py
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
rtk proxy cargo test --workspace
```

- A GUI test sometimes fails under load. If a test fails that has no relation to the change, run it again before you debug it.
- Reviewer reports each finding with Likelihood, Impact, Cost and Verdict.

The developer hands each finished task to the reviewer, as in the last build.

## Review focus

These cases follow from the brief, but no current test covers them. Each has a test in the task that owns the code.

1. A leaf change during an exit (leave a zoom on ASK, zoom the editor at once). The layer must not jump, and the view is drawn once (task 1 `a_leaf_change_captures_the_rectangle_on_screen`, task 3 integration test).
2. A reverse after a leaf change (zoom the editor in mid-exit of ASK, then leave zoom at once). The rectangle must move from the screen to the editor's cell, not to ASK's cell (task 1 `a_reverse_after_a_leaf_change_captures_again`).
3. A snap during a captured motion (another tab shows). The capture must go, so the next zoom starts from its cell (task 1 `a_snap_drops_the_capture`).
4. A frame before the first paint, with no drawn rectangle to capture. The module falls back to the cell rule with no panic (task 1 `a_leaf_change_with_nothing_drawn_uses_the_cell`).
5. A zoom moved by a view move at rest (`close_if_vacated` sets a new zoomed leaf with presence at 1). It stays `Rest` on the new leaf with no motion and no capture (task 1 `a_leaf_change_at_rest_stays_at_rest`).

---

## File map

| File | Change |
|---|---|
| `gui/src/workspace/zoom_frame.rs` | New. `ZoomDraw` (moved here), `RectStart`, `ZoomFrame`, `zoom_rect`. Unit tests in a `#[cfg(test)] mod tests` at its end. |
| `gui/src/workspace/zoom_motion.rs` | `zoom_draw` reads the stored value. `zoom_rect` and `render_zoom_layer` use `zoom_frame::zoom_rect` and report the drawn rectangle. The module doc changes. |
| `gui/src/workspace/motion.rs` | Remove `ZoomSnapshot`, `FrameFacts`, `last_tab`. `frame_facts` returns `SnapFacts`. `motion_frame` calls the module. `motion_specs` takes the zoom spec from the module. Module doc. |
| `gui/src/workspace.rs` | Field `zoom_frame: RefCell<ZoomFrame>`, `mod zoom_frame;`. |
| `gui/src/workspace/tree_view.rs` | The `ZoomDraw` import path. No logic change. |
| `gui/src/workspace/motion_tests.rs` | `the_frame_facts_name_what_changed` loses the tab lines. |
| `gui/src/workspace/zoom_motion_tests.rs` | One new integration test. |
| `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md` | A dated note under the amendment. |

---

### Task 1: the `ZoomFrame` state and its unit tests

Files:
- Create: `gui/src/workspace/zoom_frame.rs`
- Modify: `gui/src/workspace.rs` (add `mod zoom_frame;` only)

Interfaces:
- Produces:

```rust
/// How the zoom is drawn this frame. Moved here from zoom_motion.rs.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) enum ZoomDraw {
    #[default]
    Idle,
    Rest(Leaf),
    Moving { leaf: Leaf, frame: f32, content: f32, entering: bool, start: RectStart },
}

/// Where the rectangle of a moving zoom starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum RectStart {
    /// The leaf's cell: the rectangle is lerp(cell, area, frame).
    Cell,
    /// The rectangle on screen when the leaf changed or the motion
    /// reversed after a capture, and the frame value then.
    Captured { rect: Bounds<Pixels>, at: f32 },
}

#[derive(Debug, Default)]
pub(super) struct ZoomFrame { /* leaf, last_tab, start, last_drawn, draw */ }

impl ZoomFrame {
    /// The spec of `MotionKey::Zoom` for this frame.
    pub(super) fn spec(model: Option<Leaf>) -> Spec;
    /// Before the store samples: whether the zoom key must snap alone.
    /// True when the shown tab changed, or when the zoom's leaf (the
    /// model's, else the last one) is not drawn in the arrangement.
    /// A snap also drops the capture. Remembers the tab.
    pub(super) fn before_sample(
        &mut self,
        model: Option<Leaf>,
        tab: TabId,
        visible: impl Fn(Leaf) -> bool,
    ) -> bool;
    /// After the store sampled: this frame's draw, from the model zoom and
    /// the zoom key's presence. Stores and returns it.
    pub(super) fn after_sample(
        &mut self,
        model: Option<Leaf>,
        presence: Presence,
        visible: impl Fn(Leaf) -> bool,
    ) -> ZoomDraw;
    /// This frame's draw.
    pub(super) fn draw(&self) -> ZoomDraw;
    /// The render code reports the rectangle it drew, for a later capture.
    pub(super) fn drew(&mut self, rect: Bounds<Pixels>);
}

/// The rectangle of a moving zoom between `cell` and `area`, both as
/// last painted.
pub(super) fn zoom_rect(
    frame: f32,
    entering: bool,
    start: RectStart,
    cell: Bounds<Pixels>,
    area: Bounds<Pixels>,
) -> Bounds<Pixels>;
```

The rules of `after_sample`. They keep today's rules of `zoom_draw` and add the capture:

- The leaf is the model's zoomed leaf, else the last leaf the frame kept.
- With a model zoom, presence frame and content at 1 give `Rest(leaf)`. Otherwise `Moving` with `entering: true`.
- With no model zoom, a presence above 0 and a leaf that is `visible` give `Moving` with `entering: false`. Otherwise `Idle`, and the frame forgets its leaf.
- A capture needs a `Moving` result. It happens in two cases: the leaf differs from last frame's leaf, or a capture exists and `entering` differs from last frame's. The capture takes the last drawn rectangle and the current frame value. With no drawn rectangle, `start` stays `Cell`.
- `Rest` and `Idle` drop the capture and the last drawn rectangle.

The math of `zoom_rect`. With `Cell`, it is `lerp(cell, area, frame)`, as today. With `Captured { rect, at }` on an enter, the end is `area` and the target value is 1. On an exit, the end is `cell` and the target value is 0. The rectangle is `lerp(rect, end, t)` with `t = (frame - at) / (target - at)`, clamped to 0..=1. If `target == at`, `t` is 1.

- [ ] Step 1: write the failing unit tests in `zoom_frame.rs`. Get a `Leaf::Slot` and two `TabId` values from a real tree: `shell_tree::restore(&gui(TOML), shell_tree::RESTORE_CAPS)` (`gui` from `super::tests`) and `tree.region_mut().new_tab()`. Build `Presence { frame, content }` by hand. Tests:
  - `no_zoom_and_no_presence_is_idle`.
  - `a_zoom_at_full_presence_is_at_rest`.
  - `a_zoom_below_full_presence_enters`: `Moving` with `entering: true` and `start: Cell`.
  - `an_exit_keeps_the_last_leaf`: zoom a slot for one frame, then no model zoom and presence 0.5. `Moving` on that slot, `entering: false`.
  - `an_exit_whose_leaf_is_not_drawn_is_idle`.
  - `a_tab_change_snaps_the_zoom` and `a_leaf_not_drawn_snaps_the_zoom`, on `before_sample`. A first call with a new tab does not snap.
  - `a_leaf_change_captures_the_rectangle_on_screen`: exit a slot at frame 0.4, report a drawn rectangle, then the model zooms `Leaf::Editor`. `start` is `Captured` with that rectangle and `at: 0.4`.
  - `a_reverse_after_a_leaf_change_captures_again`: from the case above, report a new drawn rectangle, then no model zoom. `Captured` with the new rectangle, `entering: false`.
  - `a_plain_reverse_keeps_the_cell_rule`: enter, then leave with no leaf change. `start` stays `Cell` (today's reverse is already continuous).
  - `a_snap_drops_the_capture` and `rest_drops_the_capture`.
  - `a_leaf_change_with_nothing_drawn_uses_the_cell`.
  - `a_leaf_change_at_rest_stays_at_rest`.
  - `zoom_rect_follows_the_cell_rule` and `zoom_rect_moves_from_a_capture_to_the_end`: at `frame == at` the result is the captured rectangle. At the target it is the end. Halfway it is halfway, within 0.01 px.
- [ ] Step 2: run `rtk proxy cargo test -p kimun-gui --bin kimun-gui zoom_frame` and make sure that the tests fail.
- [ ] Step 3: build the module. Move `ZoomDraw` here as above. Until task 2, keep `zoom_motion.rs` compiling with a re-export or the old enum. Remove the old enum in task 2.
- [ ] Step 4: run the tests and make sure that they pass.

### Task 2: wire the module in, and take the zoom policy out of the store

Files:
- Modify: `gui/src/workspace/motion.rs`: `ZoomSnapshot` (near line 119), `FrameFacts` (127), `last_tab` (276) and `frame_facts` (295). Also `motion_frame` (522), `motion_specs` (653) and the module doc.
- Modify: `gui/src/workspace/zoom_motion.rs` (`zoom_draw`, `zoom_rect`, `render_zoom_layer`, the module doc)
- Modify: `gui/src/workspace.rs` (the field near line 454 and its default near line 835)
- Modify: `gui/src/workspace/tree_view.rs` (imports only)
- Modify: `gui/src/workspace/motion_tests.rs` (`the_frame_facts_name_what_changed`)

Interfaces:
- Consumes: `ZoomFrame`, `ZoomDraw`, `RectStart`, `zoom_rect` from task 1.
- Produces: `Workspace::zoom_frame: RefCell<ZoomFrame>`. `Workspace::zoom_draw(&self) -> ZoomDraw` keeps its name and returns `self.zoom_frame.borrow().draw()`. `Motion::frame_facts(viewport, divider_drag, rail) -> SnapFacts`.

- [ ] Step 1: change `the_frame_facts_name_what_changed`: drop the tab argument and the `tab_changed` lines. Assert on `SnapFacts` directly. Run it and make sure that it fails to compile.
- [ ] Step 2: in `motion.rs`, remove `ZoomSnapshot`, `FrameFacts` and `last_tab`. `frame_facts` returns `SnapFacts`. In `motion_frame`: call `self.zoom_frame.borrow_mut().before_sample(self.layout.zoomed(), self.layout.region().shown(), |leaf| self.arrangement_visible(leaf))`. If it returns true, call `motion.forget(|key| *key == MotionKey::Zoom)`. After `sample_all`, call `after_sample` with `motion.presence(MotionKey::Zoom)`. `motion_specs` pushes `ZoomFrame::spec(self.layout.zoomed())` where the zoom spec is now.
- [ ] Step 3: in `zoom_motion.rs`, `zoom_draw` returns the stored value. `zoom_rect` calls `zoom_frame::zoom_rect` with the draw's `frame`, `entering` and `start`. `render_zoom_layer` reports the rectangle it draws with `self.zoom_frame.borrow_mut().drew(rect)`. Update the matches on `ZoomDraw::Moving` in `tree_view.rs` and `zoom_motion.rs` with `..` for the new fields.
- [ ] Step 4: update the docs. The `MotionKey::Zoom` doc says that `zoom_frame` owns its life. In the `motion.rs` module doc, the recipe stays, and one line says that the zoom keeps its leaf in `ZoomFrame`, not in a snapshot. The `zoom_motion.rs` module doc points to `zoom_frame` for the rules.
- [ ] Step 5: run `rtk proxy cargo test -p kimun-gui --bin kimun-gui zoom` and `… motion`. Every test in `zoom_motion_tests.rs`, `zoom_tests.rs`, `zoom_return_tests.rs` and the `motion_*tests.rs` files must pass with no change to its assertions.

### Task 3: the leaf-change integration test and the ADR note

Files:
- Test: `gui/src/workspace/zoom_motion_tests.rs`
- Modify: `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`

- [ ] Step 1: write `a_leaf_change_mid_exit_starts_from_the_rectangle_on_screen` with the helpers in that file (`four_sides`, `focus_side`, `settle`, `frame`, `wait`, `bounds`, `count`, `same`). Zoom the left slot and settle. Leave zoom, wait 60 ms, draw a frame, and read the layer's bounds. Focus the editor and zoom it, then draw one frame. Assert that the layer's bounds equal the bounds before, within 1 px, and that the editor panel is drawn once. Settle, then assert that the editor is zoomed at rest and the layer is gone.
- [ ] Step 2: run it. It passes after task 2. Make sure that the test proves the fix. Set `start` to `Cell` for a moment in `after_sample`, see the test fail, and undo the change.
- [ ] Step 3: add a dated section under the ADR-0060 amendment, after its "As built" note: `### As built, YYYY-MM-DD: one zoom module`. It says that `gui/src/workspace/zoom_frame.rs` owns the zoom key's snaps and leaf. It also says that a leaf change in mid-motion now starts from the rectangle on screen, as item 4 asks. The view changes at once to the new leaf.

### Task 4: gates and review

- [ ] Step 1: run the full gate set from "Rules for developer and reviewer", with the touch first and `cargo fmt --all -- --check` again last.
- [ ] Step 2: have the reviewer review the whole change against this plan and the ADR-0060 amendment. Fix the findings with a "fix" verdict, and run the affected tests after each one.
- [ ] Step 3: report to the owner: what changed, the gate results, the findings and what was done with each. Name one hand check: zoom ASK, leave zoom, and zoom the editor at once. The rectangle must not jump.
