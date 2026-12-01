# Facet rail animation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The top filter bar of the facet view eases to its new height as it grows or shrinks. The column below follows in one motion and does not jump.

**Architecture:** The bar tweens one measured height value at the Quick speed (120 ms, ease-out cubic). A small helper in `gui/src/workspace/motion.rs` wraps the kit's transition state. While a motion runs, the bar is drawn inside a clipping frame whose height follows the tween. At rest no frame exists and the bar is drawn as today. The bar snaps with no motion in five cases. The first-use hint collapses in step with the bar on the first pick.

**Tech Stack:** Rust, GPUI and `gpui-kit` 0.9.1 (`gpui-base` 0.9.1 motion types), crate `kimun-gui`.

**Spec:** `design/plans/facet-rail-animation-exploration-2026-11-20.md` is the spec of record. It holds the evidence, the rejected options and the reasons. Read it first. Also read ADR-0060 in `adr/` (the motion rules). The facet files were just split: the bar code now lives in `gui/src/workspace/facet/render.rs` and `facet/line.rs`, the view state in `gui/src/workspace/facet.rs`, and the test seams in `facet/test_seams.rs`. The line numbers in the exploration report are from before the split. Find the code by name.

## Global Constraints

- Motion is presentation only. No state, event or key depends on it (ADR-0060 decision 1).
- Only `gui/src/workspace/motion.rs` names the kit's motion types (ADR-0060 decision 10). Facet code uses the helper.
- At rest the bar is drawn exactly as today, to the pixel. No frame, no extra element. Every existing geometry test stays valid.
- Quick speed, 120 ms, ease-out cubic. No new speed and no new curve.
- A change during a motion retargets from the value on screen. Changes never queue.
- Reduced motion makes the bar jump to the end height at once. The app already honors `cx.reduce_motion()`.
- No new dependency.
- The user commits. Implementers never commit, never `git add`, never stash and never checkout.
- Docs and comments use plain short sentences. `docs/` stays end-user only, and this feature needs no user docs.
- Every implementer runs `cargo fmt --check` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace` before reporting.
- Known red test: `core/tests/extraction_snapshot`. Known flaky tests: the session gone-flash test and a `query_builder` "no reactor" test. The baseline for `cargo test -p kimun-gui` is 1808 passed.

## Review Focus

- A held Enter in an open list picks at key-repeat speed. The tween retargets from the sampled value and never queues. One motion ends after the last pick.
- A capped bar (its content is taller than 40 percent of the view) snaps and keeps its scroll offset. GPUI resets a clipped child's scroll offset to 0, so the moving frame must never wrap a capped bar.
- The width of the bar changes between frames, for example while the pane is resized. The bar snaps. It never animates a height that was measured at another width.
- Tab onto a pick in the last row of the bar. The ring is never clipped and the stop is visible. A stop that takes the keyboard makes the bar snap.
- The first frame, and a view restored from a session, show the bar at its natural height with no motion.
- No correcting frame is asked for while the bar moves (`painted()` and `resize_check` stay quiet).
- Reduced motion on: the end height at once and no frame element.

---

### Task 1: The height-follow helper

**Files:**
- Modify: `gui/src/workspace/motion.rs`

**Interfaces:**
- Produces `pub(crate) struct HeightFollow`. It wraps a `TransitionState<f32>` at `Speed::Quick`. Read how `gui/src/workspace/motion.rs` and the tab strip (`strip_frame_px` in `tab_strip.rs`) build their transitions and copy that style.
- `HeightFollow::new() -> Self`. The first `sample` adopts its target with no motion.
- `HeightFollow::sample(&mut self, target: f32, cx: &mut App) -> f32` returns the height to draw now. A new target retargets from the value on screen. It asks for the next frame only while a motion runs.
- `HeightFollow::snap(&mut self, target: f32)` jumps to `target` with no motion.
- `HeightFollow::moving(&self) -> bool` is true while a motion runs.
- Under `cx.reduce_motion()`, `sample` returns the target at once and `moving` is false.

- [ ] **Step 1: Write failing unit tests** in the motion test module that already exists (find it: `motion_tests.rs` steps time with `cx.executor().advance_clock`):
  - `follow_adopts_the_first_target`
  - `follow_eases_to_a_new_target_over_the_quick_duration`
  - `follow_retargets_from_the_sampled_value`
  - `follow_snaps_under_reduced_motion`
  - `snap_ends_a_motion_at_once`
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion`. Expect the new tests to fail because the helper is missing.
- [ ] **Step 3: Implement** `HeightFollow`. Reuse the kit transition. Do not hand-roll easing.
- [ ] **Step 4: Run** `cargo test -p kimun-gui motion`. Expect all green.

### Task 2: The moving frame, the snap rules and the hint

**Files:**
- Modify: `gui/src/workspace/facet.rs`, `gui/src/workspace/facet/render.rs`, `gui/src/workspace/facet/chunks.rs`, `gui/src/workspace/facet/undo.rs` (only where a change mark is set), `gui/src/workspace/facet/test_seams.rs`, `gui/src/workspace/facet_tests.rs`, `gui/src/workspace/motion.rs` (the hint presence)
- Create: `gui/src/workspace/facet_motion_tests.rs` (register it where the other facet test modules are registered)

**Interfaces:**
- Consumes `HeightFollow` from Task 1.
- New state on `FacetView` has five parts. They are a `HeightFollow`, the last measured content height (`Rc<Cell<f32>>`), the bar width of the last frame, a flag `bar_changed`, and the hint presence for its collapse. Put the new state in one small struct in a new `facet/bar_motion.rs` file so `facet.rs` does not grow. Give the file a 3 to 6 line module doc.
- `bar_changed` is set wherever the picks or the rows of the bar change: `plan`, `clear`, `undo_clear`, the undo timeout that hides the `Picks cleared` row, and `toggle`. The flag clears at the end of the motion.
- In `render_bar`, after a change, the bar is drawn inside a frame until the motion ends. The frame has `max_h(relative(0.4))`, `h(px(displayed))` and `overflow_hidden`. The bar inside has no max height, so it lays out at its natural height. Read that height with `on_children_prepainted` on the frame and store it in the `Rc<Cell<f32>>`. Ask for one frame. Then tween from the height of the last frame to the new natural height.
- At rest no frame exists. The bar is as today, with its 40 percent cap and its scroll.
- The bar snaps and draws no frame in five cases. First, the bar is capped (`bar_scroll.max_offset().y > 0`). Second, the bar width differs from the width of the last frame. Third, it is the first frame. Fourth, reduced motion is on. Fifth, a bar stop arrived (`stops.arrived()`). `reveal_arrived` runs before the frame is built.
- The hint: the first pick removes the first-use hint. The hint then collapses to zero height at the same speed. Use the reveal helper that `motion.rs` already offers for panes. If the reveal does not fit, use a second `HeightFollow` and say which you chose. The bar and the hint move together.
- The facet test setup `open_with` calls `cx.set_reduce_motion(true)`. A new `open_animated` variant leaves motion on for the new tests.

- [ ] **Step 1: Make existing tests independent of motion.** In `facet_tests.rs`, make `open_with` call `cx.set_reduce_motion(true)`. Run `cargo test -p kimun-gui facet` and expect it green before any behavior change.
- [ ] **Step 2: Write the failing tests** in `facet_motion_tests.rs`, stepping time with `cx.executor().advance_clock`:
  - `the_bar_grows_over_time_when_the_first_pick_adds_rows`
  - `the_column_follows_the_bar_in_one_motion`
  - `the_bar_shrinks_over_time_on_clear`
  - `held_picks_retarget_and_end_one_motion_after_the_last`
  - `a_capped_bar_snaps_and_keeps_its_scroll`
  - `a_width_change_snaps_the_bar`
  - `the_first_frame_has_no_motion`
  - `a_stop_that_takes_the_keyboard_snaps_the_bar`
  - `reduced_motion_draws_the_end_height_at_once`
  - `at_rest_the_bar_has_no_frame_and_its_natural_height`
  - `no_correcting_frame_is_asked_while_the_bar_moves`
  - `the_hint_collapses_with_the_bar_on_the_first_pick`
- [ ] **Step 3: Run** `cargo test -p kimun-gui facet_motion`. Expect the new tests to fail.
- [ ] **Step 4: Implement** the state struct, the change marks, the frame, the snap rules and the hint collapse. Keep the call order of the stops in `render` exactly as it is. Tab order, `j`/`k` and the focus hand-back depend on it.
- [ ] **Step 5: Run** the full `cargo test -p kimun-gui`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`. Expect green apart from the known red and flaky tests, and the passed count equal to 1808 plus the new tests.

### Task 3: ADR note and a profile

**Files:**
- Modify: `design/adr/0060-*.md` (find the file in `adr/`)

- [ ] **Step 1:** Add one short paragraph to ADR-0060. A widget whose height follows its content tweens one measured value at the Quick speed. It draws no frame at rest. A capped widget, or a width change, makes it snap.
- [ ] **Step 2:** Profile a facet view with 100 pieces in a release build. Use the recipe in the perf memory note and watch the frame time while you hold Enter in an open list. If the machine cannot run the GUI, say so in the report and list the exact steps for the owner. Report any frame over 8 ms.

## Manual check

Nobody tests the drawing. Open the July journal in a facet view. Pick a tag and watch the bar grow once and the column move with it. Clear with Esc and watch it shrink. Hold Enter on a list row and check for stutter. Resize the pane while rows are picked. Turn animations off in the app settings and check the bar jumps.
