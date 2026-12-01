# Facet rail animation: feasibility (2026-11-20)

Question: can the top filter rail of the facet view (the bar) grow and shrink over time, so the column below does not jump? If the change is no performance risk and adds little complexity, the owner wants it.

## Verdict

IMPLEMENT A SMALLER VERSION. Tween the height of the bar only, with one value that follows the measured content height of the bar. Collapse the first-use hint in step with it. Add no per-row fade or slide. In these cases, snap: the bar is capped, the width changed, reduced motion is on, or a bar stop takes the keyboard.

The performance risk is low. An animation frame costs the same as any frame the app draws today, and a vertical shift does not lay out editor text again. The complexity is moderate, not small. It is about 130 lines of code, one ADR paragraph, a one-line change in the test setup and about 8 tests.

## What exists today

- ADR-0060 sets the rules. Motion is presentation only (decision 1). Two speeds: Quick 120 ms for small things, Standard 200 ms for panes (decision 6, `gui/src/motion.rs:21-28`). One curve, ease-out. A change during a motion retargets from the value on screen and never queues (decision 7). At rest an element fills its box to the pixel (decision 4). Only `gui/src/workspace/motion.rs` names the kit's motion types (decision 10, `motion.rs:84`).
- The kit is `gpui-kit` 0.9.1 (`gpui-base` 0.9.1). `Transition::new` uses ease-out cubic and `ReducedMotion::Finish` by default (`gpui-base-0.9.1/src/motion.rs:130-137`). `TransitionState::sample` reads the executor clock. It asks for the next frame only during a motion (`motion.rs:323-358`). Under `cx.reduce_motion()` it returns the target at once.
- The kit has no height-to-height transition. `MotionReveal` (`gpui-base-0.9.1/src/motion/reveal.rs`) reveals a child from 0 to its full height. It measures the child with `layout_as_root` at min-content height, one frame late. It cannot tween between two content heights. A child inside it loses a `relative` max height.
- GPUI `with_animation` honours reduce motion (`gpui-pre-0.3.12/src/elements/animation.rs:301,407`). But it runs once per element id. It does not fit rows that stay and change size.
- The tab strip tweens a known height (`tab_strip.rs:684-685`, `strip_frame_px`). A tab label tweens a constant max width (`tab_strip.rs:917-918`). No widget in the app tweens a content-dependent height yet.
- Tests step time with `cx.executor().advance_clock` (`motion_tests.rs:28`). The app has no fake clock of its own. Shell tests run with reduced motion on (`workspace/tests.rs:99-140`).

## How the facet view is built

- The view root is a flex column: the bar, the collection line, the hint, then the column (`facet.rs:1402-1443`).
- The bar is one flex-wrap div with `max_h(relative(0.4))`, `overflow_y_scroll` and `bar_scroll` (`facet.rs:997-1017`). Its children are row 1 (chips), each pill, then the summary row or the `Picks cleared` row (`facet.rs:1040-1096`).
- `reveal_arrived` scrolls the bar with `bar_scroll.scroll_to_item(ix)`, by child index (`facet/line.rs:206-223`). So the pills must stay direct children of the scroll container.
- The height of the collection line does not change with picks (`facet/collection.rs:546-560`). The hint goes away at the first pick, and it is outside the bar (`facet.rs:1345-1361`).
- The list popover is `deferred(anchored(..))` (`popup_layer.rs:87`). A clip on the bar does not clip it.

## Performance

- GPUI draws the whole window each frame. `request_animation_frame` notifies the current view (`gpui-pre-0.3.12/src/window.rs:2942-2945`). Chunk editors are not `.cached`. So every frame renders and prepaints all chunk editors today. A rail, slot or focus fade frame does the same work with a facet view on screen.
- A chunk editor sizes its text from its own bounds: `cells.fit(width, height)`, then `prepare_frame(cols, rows)` (`editor_element.rs:400-424`). Its height comes from `sized_rows` (`facet.rs:1210-1238`), not from the bar. Rows are cached by content (`row_cache.rs:1-13`). A change of bar height moves the column down. It does not change the width or height of an editor. So no text is laid out again.
- `rows_of` and `rows_changed` depend on width only (`facet.rs:807-826`). The column has no scrollbar that takes width. So `painted()` and `resize_check` (`facet.rs:1247-1270`) ask for no correcting frame during a bar motion.
- One motion is 120 ms: about 8 frames at 60 Hz, or 15 at 120 Hz.
- In an open list, a held Enter picks at key-repeat speed. Each pick replans and draws again today. The tween retargets from the sampled value, so nothing queues. It adds at most the frames of one motion after the last pick.
- Open gap: no profile of a facet view with 100 pieces exists. The last profile (20 tabs, typing) showed p99 bursts of 7 ms. If one facet frame costs more than 8 ms, the motion drops frames. The view is not slower than it is today in that case. After the change, profile once with the recipe in the perf memory note.

## The approaches

| | Look | Fit | Cost | Verdict |
|---|---|---|---|---|
| (a) tween `height` or `max_height` of a wrapper between measured heights | smooth, column follows | needs a measure, kit has none | normal frames | the base of the choice |
| (b) clip wrapper plus a slide or fade per new row | new row moves, column still jumps | partial | normal frames | no: the jump stays |
| (c) `with_animation` on the new row | fade only, column jumps | runs once per id, rows persist | normal frames | no |
| (d) tween the measured bar height in the view, column follows | smooth, one motion | one `TransitionState<f32>` and a measure | normal frames | yes, smaller form |
| (e) fade the new row only | column jumps | trivial | none | not worth it alone |

## The design

1. Add a small helper in `workspace/motion.rs`, for example `HeightFollow`. It wraps a `TransitionState<f32>` at `Speed::Quick` (120 ms, ease-out cubic, the kit default). It has `sample(target)`, `snap()`, and `may_move(cx)`. Under reduced motion, `may_move` is false. This keeps decision 10: facet code names no kit motion type.
2. Mark the bar as changed in each place that changes the picks or the summary: `plan`, `clear`, the undo timeout and `undo_clear`.
3. In `render_bar`, after a change, draw the bar inside a frame div until the motion ends. The frame has `max_h(relative(0.4))`, `h(px(displayed))` and `overflow_hidden`. The bar inside has no max height, so it lays out at its full content height. Read that height with `on_children_prepainted` on the frame (`gpui-pre-0.3.12/src/elements/div.rs:1866`). Ask for one frame. Then tween to the new height from the height of the last frame.
4. At rest, draw no frame. The bar is the same as today, with its 40 percent cap and its scroll. This keeps decision 4 to the pixel and keeps every geometry test valid.
5. Snap and draw no frame in each of these cases:
   - The bar was capped (`bar_scroll.max_offset().y > 0`). A capped bar keeps its visible height. Inside the frame the bar has no scroll room. GPUI then clamps its offset to 0 (`div.rs:2527-2543`), and the user loses the scroll position.
   - The width of the bar is not the width of the last frame.
   - It is the first frame.
   - Reduced motion is on.
   - A bar stop arrived (`stops.arrived()`).
6. If the first pick removes the hint, collapse the hint at the same speed and curve. Draw it until its presence is 0, inside a `MotionReveal` (named only in `motion.rs`). The bar grows and the hint shrinks together, so the column makes one motion. Without this step, the first pick moves the column twice.
7. Content inside the frame shows at once, and the growing frame clips it. No content fade. The reveal order of decision 5 is for panes, and a row of chips is small.

The measure is one frame late. On the frame of a pick, the bar keeps its old height and clips the new row. The motion starts on the next frame. That is about 8 to 16 ms and looks instant.

## Other concerns

- Focus ring: during a growth, the frame clips the 2 px ring of a stop in the last row. That lasts at most 120 ms. At rest nothing changes.
- Scroll into view: inside the frame, `scroll_to_item` has no room. Rule 5 snaps on an arrived stop, so Tab never lands on a hidden stop.
- Screen readers: ids, roles and the `Role::Status` summary stay the same. Only drawn heights change.
- ADR: add one paragraph to ADR-0060. A widget whose height follows its content tweens one measured value at Quick speed. It draws no frame at rest. A capped widget, or a width change, makes it snap.
- The design guides (`design-guides.md:716-726`) ask for short motion that explains expansion and reverses from the sampled value. This design does both.

## Test impact

The facet test setup opens its window with motion on (`facet_tests.rs:49-80`). A `TestAppContext` starts with motion on (`onboarding_tests.rs:473`), and no test advances the clock. After this change, the first frame after a pick clips new rows. For example, `shows(SUMMARY_ID)` and the bar bounds checks at `facet_line_tests.rs:232-330` fail. Fix: call `cx.set_reduce_motion(true)` in `open_with`. Add an `open_animated` variant for the new tests.

## Size

- `workspace/motion.rs`: about 35 lines (`HeightFollow` and the hint presence).
- `workspace/facet.rs`: about 70 lines (the moving frame in `render_bar`, the change mark, the snap rules, the hint reveal).
- `facet_tests.rs`: 1 line in `open_with`, plus about 15 for `open_animated`.
- New state on `FacetView`: the follow value, the measured height (`Rc<Cell<f32>>`), the last bar width, the change mark and the hint presence.
- New tests: about 250 lines in a new `facet_motion_tests.rs`.
- ADR-0060: one paragraph.

## Task outline

1. Add `HeightFollow` to `gui/src/workspace/motion.rs` with unit tests: `follow_adopts_the_first_target`, `follow_retargets_from_the_sampled_value`, `follow_snaps_under_reduced_motion`.
2. Set reduced motion in `open_with` (`facet_tests.rs:58`). Run `cargo test -p kimun-gui --lib facet` and make sure it is green before any change of behaviour.
3. Add the change mark and the moving frame in `render_bar` (`facet.rs:983-1018`). Keep `reveal_arrived` before the frame is built.
4. Add the snap rules (capped, width, first frame, reduced motion, arrived stop).
5. Add the hint collapse (`facet.rs:1345-1361`).
6. Add tests in `gui/src/workspace/facet_motion_tests.rs`, with time stepped by `advance_clock`:
   - `the_bar_grows_over_time_when_the_first_pick_adds_rows`
   - `the_column_follows_the_bar_in_one_motion`
   - `the_bar_shrinks_over_time_on_clear`
   - `held_picks_retarget_and_end_one_motion_after_the_last`
   - `a_capped_bar_snaps_and_keeps_its_scroll`
   - `a_width_change_snaps_the_bar`
   - `reduced_motion_draws_the_end_height_at_once`
   - `at_rest_the_bar_has_no_frame_and_its_natural_height`
   - `no_correcting_frame_is_asked_while_the_bar_moves` (reads `resize_asked`)
7. Add the paragraph to ADR-0060.
8. Profile a 100-piece facet view in a release build. Hold Enter in an open list and look for bursts over 8 ms.

## Risks

1. Frame cost of a large facet view. No profile of it exists. If a frame with 100 pieces takes more than 8 ms, the 120 ms motion stutters. The view is not slower than it is today.
2. Edge rules around the cap and the scroll. A wrong snap rule clamps the bar scroll to the top, or clips a stop that just took the keyboard. Test the capped snap and the arrived-stop snap first.
