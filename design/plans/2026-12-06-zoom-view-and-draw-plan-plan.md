# Zoomed-view builder and draw plan: implementation plan

> For agentic workers: use superpowers:subagent-driven-development or superpowers:executing-plans to build this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking. Do not commit, stage or push. The owner commits.

Goal: one builder draws the zoomed view at rest and in motion, with one footer rule. Then one draw plan per frame says how each leaf is drawn, and the render code reads it in place of six separate checks.

Architecture: slice 1 replaces `render_zoomed` (rest) and `render_zoom_layer` (motion) with one builder in `gui/src/workspace/zoom_motion.rs`. Rest is the builder's end case: the full area, the wide layout, opacity 1, and no arrangement under it. The view always sits under one wrapper id, so its element path does not change at the end of a motion. Slice 2 adds `gui/src/workspace/draw_plan.rs`, a plain value with no window. `motion_frame` builds it once per frame, after the zoom frame, and stores it. The render code reads it. Commands read the layout model.

Tech stack: Rust, GPUI through `gpui_kit`, the `kimun_notes` logic crate (read only).

Brief: the leader's handoff of 2026-12-06 22:52 (candidates 2 and 3 of the motion and zoom architecture review). No spec exists, because this is a refactor of accepted code. The records are `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md` (the 2026-12-06 amendment and both "As built" notes) and `design/plans/2026-12-06-zoom-frame-module-plan.md`. This work builds on that plan's module, `gui/src/workspace/zoom_frame.rs` (commit `fd2c15e1`).

## Decisions

The owner settled these questions on 2026-12-06.

1. Candidate 3 (the builder) goes first, as slice 1. It fixes the double zoom button, and it removes the rest path's detour through `render_node`, so slice 2 has one caller less.
2. The zoomed view keeps one element id path at rest and in motion, by construction. The builder always draws the view under one wrapper with the id `ZOOM_VIEW_ID`. Tests that used the old layer id as a "still moving" marker read `zoom_draw()` instead.
3. The draw plan covers all five states: absent, in the frame, leaving, zoom blank cell and zoomed. The ghost and weight mechanism does not change.
4. The draw plan is stored once per frame, like `ZoomDraw`, and only the render code reads it. Commands read the layout model. `divider_beside` (the keyboard resize step) changes to a model check. That check gives the same answer whenever a resize is allowed, because a resize is refused during a zoom.

The planner also decided these points:

5. The zoom segment of the footer (`ZOOM_ID`, `ZOOM_RESTORE_ID`) belongs only to the footer of the zoomed view in its wide layout. The arrangement's footer under a moving slot zoom still fades with the arrangement (ADR-0060 amendment item 3), but it carries no zoom segment.
6. One flag carries "drawn as the zoomed view, wide" into `render_editor`. It decides both the group-alone layout and the footer's zoom segment, so the two can never disagree.

## Global constraints

- Only the GUI crate (`gui/`) changes. The logic crate (`tui/src/logic/`) and the TUI do not change.
- At rest, zoom still draws the zoomed leaf alone, with no arrangement (ADR-0060 amendment item 2).
- Do not change the ghost cell or weight mechanism (`Weights`, `ghosts_among`, `SlotSnapshot`, `Motion::sample`). If the plan needs a change there, stop and ask the owner.
- The integration tests in `zoom_motion_tests.rs`, `zoom_tests.rs`, `zoom_return_tests.rs` and the `motion_*tests.rs` files keep their assertions, except where a task names the change.
- Doc comments: plain English, short sentences, active voice, no semicolons, no em-dashes. No absolute local path in a record.

## Rules for developer and reviewer

These rules come from the leader's handoff, word for word.

- Do not commit, stage or push.
- Put agent reports, task briefs and diffs in `.superpowers/`, never in `design/`.
- Run GUI tests with `rtk proxy cargo test -p kimun-gui --bin kimun-gui <filter>`. Do not use `--lib`, because the GUI crate has no library target.
- Run the full gate set at the end of each slice, after `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +`. Run `cargo fmt --all -- --check` again last:

```bash
cargo fmt --all -- --check
python3 .github/scripts/check-host-fs.py
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
rtk proxy cargo test --workspace
```

- A GUI test sometimes fails under load. If a test fails that has no relation to the change, run it again before you debug it.
- Make sure that each new test can fail: break the code on purpose once and see the test fail.
- Reviewer reports each finding with Likelihood, Impact, Cost and Verdict.

The developer hands each finished task to the reviewer, as in the last build.

## Review focus

These cases follow from the brief, but no current test covers them. Each has a test in the task that owns the code.

1. The content stage of a slot zoom draws two zoom buttons today. After slice 1, `ZOOM_ID` and `ZOOM_RESTORE_ID` are drawn once on every frame of the motion (task 1, `a_moving_slot_zoom_draws_one_zoom_button`).
2. The zoomed editor in its frame stage. It keeps its groups at cell size and carries no zoom segment. From the content stage on, it shows the group alone with the zoom segment (task 1, `the_editor_shows_its_groups_until_the_content_stage`).
3. A zoomed slot hidden through the rail at rest. The builder no longer goes through `render_node`, which remembered the slot's snapshot. The exit must still snap with no stale frame (the existing test `a_zoom_snaps_when_the_zoomed_view_is_hidden_through_the_rail`, run after task 1).
4. A slot that leaves while a zoom moves (a rail click into another slot during an exit). The plan names it `Leaving`, and the arrangement draws its closing frame under the layer (task 3, `a_hidden_slot_during_a_moving_zoom_is_leaving`, plus the existing `an_exit_runs_with_a_slot_that_opens`).
5. The keyboard resize step right after a layout change, before a frame. It reads the model, not last frame's plan (task 4, `the_resize_step_reads_the_model`).

---

## File map

| File | Change |
|---|---|
| `gui/src/workspace/zoom_motion.rs` | Slice 1: `ZoomView`, `render_zoomed_view`, `ZOOM_VIEW_ID`. `render_zoom_layer` goes. Slice 2: `zoom_as_drawn` and `leaf_in_frame` go. Module doc. |
| `gui/src/workspace/tree_view.rs` | Slice 1: `render_tree` calls the builder, `render_zoomed` goes. Slice 2: `render_node`, `render_node_cell`, `min_px`, `shape_factor` read the plan. `leaf_present`, `slot_leaving`, `shape_visible`, `shape_present` go. `divider_beside` reads the model. Module doc. |
| `gui/src/workspace.rs` | Slice 1: `render_editor` and `render_footer` take the zoomed-view flag. Slice 2: field `draw_plan`, `mod draw_plan;`. |
| `gui/src/workspace/draw_plan.rs` | New in slice 2. `LeafDraw`, `LeafFacts`, `DrawPlan`, unit tests. |
| `gui/src/workspace/motion.rs` | Slice 2: `motion_frame` builds and stores the plan. |
| `gui/src/workspace/zoom_motion_tests.rs` | Slice 1: new tests. The marker change of decision 2. |
| `gui/src/workspace/motion_tests.rs` | Slice 2: two `leaf_present` reads become plan reads. |

---

## Slice 1: one builder for the zoomed view

### Task 1: the builder, the footer rule and the stable id path

Files:
- Modify: `gui/src/workspace/zoom_motion.rs` (`ZOOM_LAYER_ID`, `render_zoom_layer` near line 168, the module doc)
- Modify: `gui/src/workspace/tree_view.rs` (`render_tree` near line 711, `render_zoomed` near line 760, the zoom paragraph of the module doc)
- Modify: `gui/src/workspace.rs` (`render_editor` near line 3465, `render_footer` near line 3540, every caller of the two)
- Test: `gui/src/workspace/zoom_motion_tests.rs`

Interfaces:
- Consumes: `ZoomDraw`, `RectStart`, `zoom_rect` and `ZoomFrame::drew` from `zoom_frame.rs`.
- Produces:

```rust
/// The wrapper of the zoomed view, at rest and in motion. Replaces ZOOM_LAYER_ID.
pub(crate) const ZOOM_VIEW_ID: &str = "zoom-view";

/// How the builder draws the zoomed view in one frame.
pub(super) struct ZoomView {
    /// Where the view sits, from the tree area's origin.
    pub rect: Bounds<Pixels>,
    /// The size the view is laid out at: the cell's in the frame stage,
    /// the area's when wide.
    pub pinned: (f64, f64),
    /// The wide layout: group alone, side panes, the footer's zoom segment.
    pub wide: bool,
    /// The view's opacity.
    pub opacity: f32,
}

impl Workspace {
    /// The zoomed `leaf` for `view`. A slot draws the footer under it when
    /// wide. The editor carries its own footer. Always under ZOOM_VIEW_ID.
    pub(super) fn render_zoomed_view(
        &self,
        leaf: Leaf,
        view: ZoomView,
        window: &mut Window,
        rem: f64,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement>;
}

// gui/src/workspace.rs
pub(super) fn render_editor(&self, size: (f64, f64), zoomed_view: bool, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement;
pub(super) fn render_footer(&self, editor_shown: bool, zoomed_view: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement;
```

The rest case is `ZoomView { rect: the whole tree area, pinned: drawn_tree_area, wide: true, opacity: 1.0 }`. The moving case takes `rect` from `zoom_rect` and reports it with `ZoomFrame::drew`. It sets `wide = content > 0`, `pinned` from the cell or the area, and `opacity = if wide { content } else { 1.0 }`. That is what `render_zoom_layer` does now.

- [ ] Step 1: write the failing tests in `zoom_motion_tests.rs`. Use the existing helpers (`four_sides`, `focus_side`, `settle`, `frame`, `wait`, `bounds`, `count`).
  - `a_moving_slot_zoom_draws_one_zoom_button`: zoom the left slot. At 60, 120, 160 ms and at rest, `count(ZOOM_ID) <= 1` and `count(ZOOM_RESTORE_ID) <= 1`. At 160 ms and at rest, both counts are 1.
  - `the_editor_shows_its_groups_until_the_content_stage`: open a second group, zoom the editor. At 60 ms both groups are drawn and `count(ZOOM_ID) == 0`. At rest one group and `count(ZOOM_ID) == 1`.
  - `the_zoomed_view_has_one_wrapper_at_rest_and_in_motion`: at 60 ms and at rest, `ZOOM_VIEW_ID` is drawn, and the view's bounds lie inside its bounds.
- [ ] Step 2: run `rtk proxy cargo test -p kimun-gui --bin kimun-gui zoom_motion_tests` and make sure that the new tests fail.
- [ ] Step 3: build `render_zoomed_view`. For a slot, it calls `render_slot` with `SlotPaint { pinned, content: 1.0, pin: !wide, leaving: false, gone: false }`. If `wide` is true, it then draws the footer under the slot with `render_footer(false, true, ..)`. For the editor, it calls `render_editor(pinned, wide, ..)`. In both cases the wrapper is `div().id(ZOOM_VIEW_ID)`, absolutely placed at `rect`, clipped and faded.
- [ ] Step 4: in `render_tree`, `ZoomDraw::Rest` draws `tree_frame()` with the builder alone. `ZoomDraw::Moving` draws the arrangement under its cover, then the builder. Remove `render_zoomed` and `render_zoom_layer`.
- [ ] Step 5: in `render_editor`, the `zoomed_view` argument replaces `self.zoom_as_drawn() == Some(Leaf::Editor)`, and it passes the flag to its footer. In `render_footer`, `zoomed_view` alone decides the zoom segment. Every caller in the arrangement passes `false`. Keep the `Back to Ask` rule as it is.
- [ ] Step 6: replace `ZOOM_LAYER_ID` with `ZOOM_VIEW_ID` in the tests. Some tests used "the layer is drawn" to mean "the zoom moves", and "the layer is gone" to mean "the zoom rests". Add a helper `fn zoom_moving(cx, shell) -> bool` that reads `matches!(w.zoom_draw(), ZoomDraw::Moving { .. })`, and use it there. The `snapped` helper asserts `!zoom_moving` in place of "no layer".
- [ ] Step 7: run all of `zoom_motion_tests`, `zoom_tests`, `zoom_return_tests`, `footer_tests` and `ask_tests`. Run `a_zoom_snaps_when_the_zoomed_view_is_hidden_through_the_rail` by name and make sure that it passes. A stale slot snapshot can make it fail. In that case, remember the snapshot in the builder with the cell size from `zoom_bounds`, and say so in the report.
- [ ] Step 8: break the footer rule on purpose (pass `true` from the arrangement's footer) and make sure that `a_moving_slot_zoom_draws_one_zoom_button` fails. Undo it.

### Task 2: docs and gates for slice 1

- [ ] Step 1: update the module docs of `zoom_motion.rs` and `tree_view.rs`. One builder draws the zoomed view under `ZOOM_VIEW_ID`, rest is its end case, and only the zoomed view's footer carries the zoom segment.
- [ ] Step 2: run the full gate set. Hand the slice to the reviewer.

---

## Slice 2: a draw plan per frame

### Task 3: the `DrawPlan` value and its unit tests

Files:
- Create: `gui/src/workspace/draw_plan.rs` (unit tests in a `#[cfg(test)] mod tests` at its end)
- Modify: `gui/src/workspace.rs` (`mod draw_plan;` only)

Interfaces:
- Consumes: `ZoomDraw` from `zoom_frame.rs`.
- Produces:

```rust
/// How one leaf is drawn this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeafDraw {
    /// Not drawn.
    Absent,
    /// Drawn in the arrangement.
    InFrame,
    /// A slot that left the model and is drawn while its frame closes.
    Leaving,
    /// The zoomed leaf's cell in the arrangement while a zoom moves.
    ZoomBlank,
    /// Drawn by the zoomed-view builder at rest.
    Zoomed,
}

/// What the plan needs to know about one leaf, read from the model and
/// the presence store.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct LeafFacts {
    pub drawn: bool,        // Workspace::leaf_drawn
    pub collapsed: bool,    // in Workspace::collapsed
    pub frame: f32,         // the slot's presence frame value (1.0 for the editor)
    pub remembered: bool,   // a SlotSnapshot is remembered (false for the editor)
}

#[derive(Debug, Clone, Default)]
pub(super) struct DrawPlan { /* zoom: ZoomDraw, leaves: HashMap<Leaf, LeafDraw> */ }

impl DrawPlan {
    pub(super) fn build(zoom: ZoomDraw, leaves: impl IntoIterator<Item = (Leaf, LeafFacts)>) -> Self;
    /// `Absent` for a leaf the plan does not hold.
    pub(super) fn leaf(&self, leaf: Leaf) -> LeafDraw;
    pub(super) fn zoom(&self) -> ZoomDraw;
    /// The leaf drawn as the zoomed view in its wide layout: what
    /// `zoom_as_drawn` gave.
    pub(super) fn zoomed_view(&self) -> Option<Leaf>;
    /// Any leaf of `shape` is `InFrame` or `ZoomBlank`: what `shape_visible` gave.
    pub(super) fn shape_in_frame(&self, shape: &TreeShape) -> bool;
    /// Any leaf of `shape` is `InFrame`, `ZoomBlank` or `Leaving`: what `shape_present` gave.
    pub(super) fn shape_present(&self, shape: &TreeShape) -> bool;
}
```

The rules of `build`:

- With `ZoomDraw::Rest(z)`, a drawn `z` is `Zoomed`. Every other leaf is `Absent`, because the arrangement is not drawn at rest.
- With `Idle` or `Moving { leaf: z, .. }`, a leaf that is drawn and not collapsed is `InFrame`. The one exception is `z`, which is `ZoomBlank`. Otherwise a slot that is remembered and has a frame above 0 is `Leaving`. Otherwise the leaf is `Absent`. The editor is never `Leaving`.
- `zoomed_view` is `Some(z)` for `Rest(z)`, `Some(z)` for `Moving` with content above 0, else `None`.

- [ ] Step 1: write the failing unit tests. Get leaves from a real tree (`shell_tree::restore(&gui(TOML), shell_tree::RESTORE_CAPS)`, `gui` from `super::tests`), as `zoom_frame.rs` does. Tests:
  - `idle_draws_the_visible_leaves_in_the_frame`.
  - `a_collapsed_leaf_is_absent`.
  - `a_hidden_slot_with_a_closing_frame_is_leaving` and `a_hidden_slot_at_frame_zero_is_absent`.
  - `the_editor_is_never_leaving`.
  - `rest_draws_the_zoomed_leaf_alone`.
  - `a_moving_zoom_blanks_its_cell_and_keeps_the_arrangement`.
  - `a_hidden_slot_during_a_moving_zoom_is_leaving`.
  - `zoomed_view_follows_the_content_stage`: `None` for `Moving` with content 0, `Some` above 0 and at rest.
  - `shape_in_frame_and_shape_present_walk_the_shape`: a split with one `Leaving` child is present but not in the frame.
  - `an_unknown_leaf_is_absent`.
- [ ] Step 2: run `rtk proxy cargo test -p kimun-gui --bin kimun-gui draw_plan` and make sure that the tests fail.
- [ ] Step 3: build the module.
- [ ] Step 4: run the tests and make sure that they pass. Break one rule on purpose (make the editor `Leaving`) and see `the_editor_is_never_leaving` fail. Undo it.

### Task 4: build the plan in each frame, and read it in the render code

Files:
- Modify: `gui/src/workspace/motion.rs` (`motion_frame` near line 505)
- Modify: `gui/src/workspace.rs`: the field `draw_plan: RefCell<DrawPlan>` and its default, and the callers of `render_editor` and `render_footer` that read the zoom.
- Modify: `gui/src/workspace/tree_view.rs` (`render_node` near line 880, `render_node_cell` near line 947, `min_px` near line 677, `shape_factor` near line 1764, `divider_beside` near line 1675, and the removals)
- Modify: `gui/src/workspace/zoom_motion.rs` (remove `leaf_in_frame` and `zoom_as_drawn`)
- Modify: `gui/src/workspace/motion_tests.rs` (the two `leaf_present` reads near line 625)
- Test: `gui/src/workspace/tree_view.rs` tests or a new test in `zoom_tests.rs`

Interfaces:
- Consumes: `DrawPlan`, `LeafDraw`, `LeafFacts` from task 3.
- Produces: `Workspace::draw_plan: RefCell<DrawPlan>`. `fn shape_arrangement_visible(&self, shape: &TreeShape) -> bool` in `tree_view.rs`, the model walk over `arrangement_visible` for commands.

- [ ] Step 1: write the failing test `the_resize_step_reads_the_model`. In one update, with no frame between, hide the slot beside the focused slot and run the leader's grow step. The step moves the divider of the next drawn neighbor, as `fit` sees it, not of the slot that was hidden.
- [ ] Step 2: run it and make sure that it fails, or show that it passes already and say why in the report.
- [ ] Step 3: at the end of `motion_frame`, after the zoom frame's `after_sample`, build the plan. Its inputs are `zoom_draw()` and one `LeafFacts` for the editor and for each slot in `self.layout.slots()`. Store it in `self.draw_plan`.
- [ ] Step 4: replace the reads.
  - `render_node_cell`: one `match self.draw_plan.borrow().leaf(leaf)`. `ZoomBlank` draws the blank cell. `Absent` returns `None`. `Leaving` takes the snapshot path. `InFrame` takes the live path. `Zoomed` does not reach this function. Keep the `SlotSnapshot` remember and `view_moved` as they are.
  - `render_node`, `min_px`, `shape_factor` and the split code: `shape_present` and `shape_visible` become `plan.shape_present` and `plan.shape_in_frame`.
  - `render_tree` and the builder read `plan.zoom()`. `render_editor` and `render_footer` callers that used `zoom_as_drawn` read `plan.zoomed_view()`, where they still need it after slice 1.
  - `divider_beside`: `shape_visible` becomes `shape_arrangement_visible` (decision 4).
- [ ] Step 5: remove `leaf_present`, `slot_leaving`, `shape_visible`, `shape_present`, `leaf_in_frame` and `zoom_as_drawn`. Keep `slot_drawn`, `leaf_drawn`, `leaf_visible` and `arrangement_visible` for focus, fit, the slot specs and the zoom frame. The `motion_tests.rs` reads near line 625 become `plan.leaf(..) == LeafDraw::Leaving` and `LeafDraw::Absent`.
- [ ] Step 6: run `the_resize_step_reads_the_model`, then all of `zoom_motion_tests`, `zoom_tests`, `zoom_return_tests`, `drop_tests` and the `motion_*tests.rs` files.

### Task 5: docs and gates for slice 2

- [ ] Step 1: update the `tree_view.rs` module doc. Render code reads `DrawPlan`. Commands, focus and fit read the model (`leaf_visible`, `arrangement_visible`). Point to `draw_plan.rs` for the five states. In the `motion.rs` module doc, add one line: a new widget whose drawing depends on several facts adds a state to the plan, not a new check.
- [ ] Step 2: run the full gate set. Hand the slice to the reviewer.
- [ ] Step 3: report to the owner: what changed in each slice, the gate results, the findings and what was done with each. Name one hand check: zoom a left slot and watch the footer during the motion. One zoom button shows, and hover over it lights one button only.
