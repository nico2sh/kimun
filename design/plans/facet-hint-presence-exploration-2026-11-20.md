# Facet hint collapse: kit Presence and MotionReveal, a feasibility check

Date: 2026-11-20. Branch: facet-core-slice-1. Read only. No source file changed.

Kit versions read: gpui-base 0.9.1 (`src/motion.rs`, `src/motion/presence.rs`, `src/motion/reveal.rs`, `src/collapsible.rs`) and gpui-component 0.9.1 (`src/collapsible.rs`).

Baseline: `cargo test -p kimun-gui facet_motion` passes, 32 tests, 0 failures.

## Recommendation

KEEP AS IS. The kit primitives cannot meet requirements 1 and 3 together. Any version that meets them must keep a hold frame and a measure step of its own. That leaves no net simplification, and it adds a second kit primitive and keyed element state to `motion.rs`.

## What the current code does

- `bar_motion.rs:47-75` and `:182-265` hold the hint collapse. That is about 90 lines: `HintPhase`, `HintCollapse`, `HintDraw`, `hint_draw` and `framed_hint`.
- On the pick frame (frame N) the bar draws in its frame at its old height to measure the new height. It asks for a frame and starts to move on frame N+1 (`bar_motion.rs:149-167`). ADR-0060 decision 12 says this in its last sentence.
- On frame N the hint enters `Measure`. It is drawn in a frame at its own height, and the frame measures it (`bar_motion.rs:198-201`, `:248-265`).
- On frame N+1 the hint enters `Start`. Its `HeightFollow` snaps to the measured height and samples toward 0 (`bar_motion.rs:203-208`). So the bar and the hint start in the same frame, at the same clock time.
- Both use `HeightFollow` (`motion.rs:169-218`). That is `TransitionState` with `Transition::new(Speed::Quick.duration())`. The kit default curve is `ease_out_cubic` (`gpui-base motion.rs:134`). So the curve and the duration match by construction.
- Column top is bar height plus hint height. Both values move on one clock and one curve from the same frame. So the sum is one eased curve and is monotone.
- A snap of the bar sets `snapped`. The hint reads it and goes to `Idle`, so it is gone at once (`bar_motion.rs:193-195`). Reduced motion is one of the snap reasons (`bar_motion.rs:148`).
- At rest the hint is `HintDraw::Plain`, the bare element from `render.rs:335-347`. There is no wrapper.

## What the kit primitives do

### Presence (gpui-base 0.9.1, `motion/presence.rs`)

- It keeps its state in keyed element state (`presence.rs:52`, `window.use_keyed_state`). It needs an id and must be sampled in every frame, also while the hint shows at rest. If its first sample has `present` false, it starts at rest at 0 and the hint vanishes with no motion.
- It reads the clock from `cx.background_executor().now()`. That is the same clock as `TransitionState`. Test time works the same.
- When `present` flips, the motion starts in that same frame (`presence.rs:82-104`). The value is 1.0 in that frame, and it moves from the next frame on.
- Under reduced motion, or with a zero duration, it finishes at once (`presence.rs:61-71`). It reports `Absent`, and `should_render` is false. So requirement 4 holds. A bar snap can be passed on with `Transition::new(Duration::ZERO)`, so requirement 5 can hold too.
- It asks for frames only while it runs (`presence.rs:111-113`).
- It uses the same `Transition`, so the curve can match.

### MotionReveal (gpui-base 0.9.1, `motion/reveal.rs`)

- It always has an element id (`reveal.rs`, `fn id`). Its width is `relative(1.0)` of the parent (`reveal.rs:63`).
- It does not put its child in the parent layout. It calls `request_layout(style, None)` (`reveal.rs:69`). Its height comes only from the height it stored in an earlier frame (`reveal.rs:64-67`).
- On its first frame it has no stored height. At progress above 0 it leaves the height on auto with no layout children (`reveal.rs:65`). So its box is 0 px tall in that frame. At progress 0 it is 0 px tall too (`reveal.rs:66`).
- It measures the child in prepaint with `layout_as_root`, at the definite width of its own bounds and at `MinContent` height (`reveal.rs:81-86`). Wrapped text wraps at that width, so the hint text measures right. A `relative` max height on the child has no definite parent there. The hint has none, so this does not matter for the hint. It matters for the bar, which has `max_h(relative(0.4))`.
- The measured height is used one frame late. When it changes, it asks for one more frame (`reveal.rs:97-100`).
- At progress 0 the child is not dropped. It is still laid out, prepainted and painted, clipped to a 0 px mask (`reveal.rs:101`, `:116`). The caller must drop it, for example on `Presence::should_render`.
- Its progress is a plain `f32` argument. It can come from any value, not only from `Presence`. So a `HeightFollow` value divided by the measured height can drive it.

### Collapsible

- gpui-base `Collapsible::reveal` wraps the content in `MotionReveal` in every frame, also at progress 1 (`gpui-base collapsible.rs:73-76`). That is a wrapper at rest.
- gpui-component `Collapsible::motion_id` drives the progress with a `spring` and the theme's `spring_control` (`gpui-component collapsible.rs:67-71`). That is not Quick ease-out. It breaks ADR-0060 decision 6 and the same-curve rule for the bar.

## Check against each requirement

### 1. One monotone motion of the column

- With `Presence` flipped on the pick frame, the hint starts to move on frame N. The bar starts on frame N+1. So the hint leads by one frame.
- In the app, frames are about 16 ms apart. On frame N+1 the hint has already shrunk and the bar has not moved yet. The column moves up first.
- On the first pick the bar grows by a row of picks and a summary line. When that growth is larger than the hint height, the column then moves down. That is a two-step motion, the regression to avoid.
- The test `the_bar_and_the_hint_move_the_column_one_way_on_the_first_pick` (`facet_motion_edge_tests.rs:216-231`) waits 20 ms between frames. So it sees the up and the down. If the bar grows more than the hint shrinks, the test fails.
- `the_hint_collapses_with_the_bar_on_the_first_pick` (`facet_motion_tests.rs:380-409`) takes two frames with no wait. So it still sees "nothing moved yet". It does not catch the one-frame lead.
- Also, `MotionReveal` has no stored height on its first frame. If it first wraps the hint on frame N, the hint draws 0 px tall on that frame. The column jumps up by the hint height for one frame, then comes back. The `held` assertion at `facet_motion_tests.rs:389-391` then fails.
- The fix for both problems is to keep `present` true for one more frame and to wrap the hint before the pick. That is the hold frame that `HintPhase::Measure` is today. So the state machine does not go away.

### 2. ADR-0060

- Only `motion.rs` can name the kit's motion types (`motion.rs:1-4`, decision 10). Today it imports only `MotionStatus`, `Transition` and `TransitionState` (`motion.rs:84`). `weights.rs:15` is inside the `motion` module. `bar_motion.rs` uses only `HeightFollow`.
- So `Presence` and `MotionReveal` need a new wrapper in `motion.rs`. Nothing there wraps them today. The slots, the rail, the tab strip and the tab labels use the crate's own `Presence` struct (`motion.rs:159-163`), built on two `TransitionState` values. They do not use the kit's `Presence` or `MotionReveal`. Their frames are drawn by `MotionBox`, not by `MotionReveal`.
- Quick 120 ms ease-out can be met by `Presence` with `Transition::new(Speed::Quick.duration())`. The gpui-component `Collapsible` cannot meet it, because it uses a spring.
- Retarget never queues. `Presence` meets this. It does not matter much for the hint, because the hint only goes one way.
- At rest an element fills its box to the pixel. `MotionReveal` at progress 1 sets its height to the stored height (`reveal.rs:67`). After a width change the stored height is one frame stale. The text can rewrap to a new height and be clipped or padded for a frame. Today the hint at rest has no frame, so this cannot happen.
- Decision 12 says the widget draws no extra element at rest. An always-wrapped hint breaks it.

### 3. The hint at rest is a plain element

- Not met by `MotionReveal` without a hold frame, for the reason in requirement 1. The only way to have a stored height before the pick is to wrap the hint at rest. That breaks `HintDraw::Plain` and decision 12.

### 4. Reduced motion makes the hint vanish at once

- Met by `Presence` (`presence.rs:61-71`). Also met today through `snapped` (`bar_motion.rs:148`, `:193-195`).

### 5. A bar snap snaps the hint

- Possible with `Presence` by passing a zero-duration transition on a snap frame. The code must still read `snapped` from the bar, as today. No line is saved here.

### 6. The hint only goes from full height to 0

- This is the case where `MotionReveal` fits best. Its height is a fraction of one measured height, and the hint never grows back. The fit does not fix the first-frame height or the one-frame lead.
- Note: the note can lose all its entries with no pick. Then `hint_shows` (`facet.rs:376-378`) becomes false, and the hint collapses too. If entries return before any pick, the hint comes back as `Plain`. Both designs handle this in the same way.

### 7. Element identity

- The hint is a text `div` with `HINT_ID`, a role and a label (`render.rs:335-347`). It holds no popover, no input and no focus handle. So a new id on a wrapper drops no kit state.
- The collapsing hint already changes its path today, because `framed_hint` sets `.id(HINT_FRAME_ID)` (`bar_motion.rs:256`). A `MotionReveal` id does the same.
- `Presence` keys its state by element path (`presence.rs:49-52`). It must be sampled at one fixed place in the facet render, in every frame. If the facet view is not rendered for a frame, the keyed state is dropped. The next sample then starts at rest, and the hint vanishes with no motion.

## Designs considered

### A. Presence plus MotionReveal (or Collapsible::reveal)

- Fails requirement 1 (one-frame lead, 0 px first frame) and requirement 3 (wrapper at rest).
- To pass, it needs a hold flag for frame N and the hint wrapped before the pick. That is the current `Measure` phase plus a wrapper at rest.
- Lines: remove about 90 in `bar_motion.rs`. Add about 30 in `motion.rs` for a wrapper over `Presence`, `Transition` and `MotionReveal`. Add about 25 in `bar_motion.rs` for the hold flag, the snap pass-through and the draw choice. The saving is about 35 lines, and it breaks requirement 3. Not acceptable.

### B. Presence only, keep the measuring frame

- `Presence` gives a 0 to 1 progress. The hint frame height is the measured height times that progress.
- It still needs the measuring frame, the hold so that `present` flips on frame N+1, and the snap pass-through. `HintPhase` shrinks from four values to about two flags.
- It replaces one `HeightFollow` (already in `motion.rs`) with a new wrapper over the kit's `Presence` in `motion.rs`. The net change is close to zero lines, and it adds keyed element state that must be sampled in every frame.
- Not a net simplification.

### C. Drive the hint from the bar's progress

- In this design, the drawn hint height is the hint height times one minus the bar's progress. That syncs them by construction and removes the hint's `HeightFollow`.
- A second pick during the collapse retargets the bar. Its progress then jumps back toward 0, and the hint grows back. That breaks requirement 6. Rejected.

### D. PARTIAL: drop `Start`

- `Start` exists because the height is measured in the prepaint of frame N, after `hint_draw` ran. It must be read on frame N+1. A boolean can replace the enum value but not the logic. The saving is two or three lines. Not worth a change.

## Tests that change under design A or B

- `facet_motion_tests.rs:380-409` (`the_hint_collapses_with_the_bar_on_the_first_pick`) finds `HINT_FRAME_ID`. Under A it needs the `MotionReveal` id.
- `facet_motion_tests.rs:92`, `:332` and `facet_motion_edge_tests.rs:36`, `:223` use `HINT_FRAME_ID` to find the end of the motion. Under A the wrapper is present at rest, so these loop exits never fire.
- `facet_motion_edge_tests.rs:216-231` fails under a naive A or B with no hold frame.
- B needs a new test. The clock moves between frames N and N+1, and the hint keeps its full height on frame N+1. The current two-frame test does not wait between them.

## Biggest risk of a replacement

- The kit `Presence` starts on the pick frame, and the bar starts one frame later. In the app that one frame is about 16 ms, so the column makes a two-step motion on the first pick. The test with no wait between the first two frames does not catch it.
