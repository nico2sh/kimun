# Facet view frame overhead: profile (2026-11-20)

Goal: find where the time goes in a steady frame of the facet view with 100 pieces, and say what is worth fixing.
Branch `facet-core-slice-1` at `0b93f687`. Release builds. All instrumentation was temporary and is now removed. The tree is as it was.

## Summary

- The frame cost is linear in the number of pieces. It is about 0.11 ms per piece and close to zero fixed cost: 5 pieces take 0.54 ms, 25 take 2.4 ms, 50 take 5.1 ms, 100 take 11.4 to 12.2 ms.
- The view draws all 100 pieces every frame. The test window is 600 px tall, so only 3 or 4 pieces are on screen.
- About 64 percent of a frame is GPUI work on the facet's own elements (taffy layout, prepaint, paint, and dropping the frame's listeners). The facet's render code is only 7.5 percent. The editors are 29 percent.
- The gap rows are the largest single part: about 5 ms of the 7 ms overhead. The two chevron chips per gap are about half of that.
- Tab stops cost about 1 ms: GPUI inserts every tab stop focus handle into a persistent sum tree each frame.
- The brief lists render-side items: `theme::muted`, `menus`, `bar_shape`, bar motion, `reveal_arrived`, list building, datelines and the hint. Each is under 0.15 ms per frame. They are not worth a change for speed.

## 1. Reproduced numbers

Command: `cargo test --release -p kimun-gui bench_ -- --ignored --nocapture --test-threads=1`, three runs. Each value is the mean of 20 frames (the bench's own `time_frames`).

| Run | Spike steady (r0, r1) | Spike resize (r0, r1) | Facet steady (r0, r1) | Facet resize (r0, r1) |
|---|---|---|---|---|
| 1 | 4.76, 4.43 | 6.72, 6.77 | 11.96, 12.11 | 14.41, 14.85 |
| 2 | 4.51, 4.44 | 6.93, 6.93 | 12.08, 12.00 | 13.87, 14.66 |
| 3 | n/a, 4.72 | n/a, 6.95 | 21.97, 16.10 | 20.01, 20.44 |

Run 3 of the facet bench was disturbed by other load on the machine. Runs 1 and 2 agree with the earlier review: about 12 ms steady and 14 to 15 ms per resize.

Per-frame spread, from a temporary bench that timed each steady frame on its own (40 frames per round, facet view, 100 pieces):

| Round | Min ms | Median ms | Max ms |
|---|---|---|---|
| 1 | 11.41 | 11.97 | 14.58 |
| 3 | 11.66 | 12.40 | 15.60 |
| 5 | 11.86 | 12.86 | 20.00 |
| 7 | 12.07 | 13.14 | 15.39 |
| Variant bench, baseline | 11.33 | 12.09 | 15.00 |

Read benches with these two facts in mind:

- The noise is about plus or minus 1 ms on a mean. Single experiments that change a frame by less than 0.5 ms cannot be told apart from noise.
- The minimum frame time rises slowly over a run at 150 paragraphs: from 11.2 ms to 12.1 ms over 320 frames. It does not rise at 5, 25 or 50 paragraphs. The cause was not found. Compare variants against a baseline taken in the same run, and run the baseline again at the end.

## 2. Breakdown of a steady frame

Baseline: facet view, 100 pieces, mean 12.24 ms over 40 frames. The timers were `Instant` scopes summed in thread-locals. "Ablation" means a test-only toggle removed the part and the frame was timed again in the same run.

| Part | ms per frame | Percent | How measured |
|---|---|---|---|
| Whole frame | 12.24 | 100 | Timer around `render_frame` |
| Editors: `EditorElement::prepaint` | 2.44 | 20 | Timer, 100 calls |
| Editors: measure callbacks | 0.49 | 4 | Timer, 300 calls (3 per piece) |
| Editors: paint | 0.40 | 3 | Timer, 100 calls |
| Editors: `EditorView::render` and `request_layout` | 0.21 | 2 | Timer |
| `FacetView::render` body | 0.92 | 7.5 | Timer |
| of which `render_gap` (101 calls) | 0.54 | 4.4 | Timer |
| of which `render_chunk` incl. crumbs (100 calls) | 0.23 | 1.9 | Timer |
| of which `render_crumbs` | 0.14 | 1.1 | Timer |
| of which `settle_focus` (`Stops::end`) | 0.11 | 0.9 | Timer |
| of which `theme::muted` (302 calls) | 0.11 | 0.9 | Timer |
| of which `render_bar` incl. `menus`, `bar_frame`, `reveal_arrived` | 0.02 | 0.2 | Timer |
| of which hint, collection line, `Show more`, datelines | under 0.01 | 0 | Timer |
| GPUI layout, prepaint, paint and teardown of the facet's own elements | 7.8 | 64 | Frame minus all timers above |

The 7.8 ms of GPUI work, split by ablation (mean steady frame with the part removed, same run):

| Removed | Frame ms | Saving ms | Note |
|---|---|---|---|
| Nothing (baseline) | 12.24 | 0 | |
| All 101 gap rows | 7.10 | 5.1 | Largest part |
| Only the two chevron chips per gap | 9.90 | 2.3 | 200 focusable chips with tooltip and icon |
| Gap rows down to the count text only | 8.50 | 3.7 | |
| Only `Show all` | 12.31 | 0 | Within noise |
| Only the count label | 12.65 | 0 | Within noise |
| The whole crumbs row of each piece | 11.57 | 0.7 | 11.2 in an earlier run |
| Only `Open note` | 12.53 | 0 | 11.6 in an earlier run |
| The bar | 13.95 | none | Run drift. The bar is small with one pick |
| `Stops::track` (no tab stop focus handles) | 11.64 | 0.6 | 10.9 in an earlier run |
| `test_support` on the facet's buttons | 12.06 | 0.2 | Test only. Free in the app |
| Tooltips, hover styles, or icon glyphs | 12.6 to 13.1 | 0 | Within noise |
| Test support, tooltips, hover and tracking together | 10.46 | 1.8 | |
| Gaps, crumbs row and bar | 5.29 | 7.0 | Close to the bare spike column |

The bare spike column is 4.4 to 4.7 ms in the official bench. The facet view with gaps, crumbs and bar removed is 5.1 to 5.3 ms. The rest (about 0.6 ms) is the kit `Root` and the different text of the pieces. It was not split further.

Counts per steady frame (baseline):

| Count | Per frame |
|---|---|
| `Stops::track` calls | 402 (100 `Open note`, 101 gaps with up to 3 buttons, 1 `Clear`) |
| New focus handles | 0 (handles are reused, no churn) |
| `theme::muted` calls | 302 |
| `mix_rgba` calls | 2114 |
| `render_bar`, `menus`, `summary` calls | 1 each |
| Heap allocations (counting allocator) | 36,400 facet view, 19,600 without gaps, 13,500 without gaps, crumbs and bar, 16,100 spike column |

### Sampling profile

`samply` 0.13 was used on the release test binary built with the memory note's recipe (line tables, no strip), 600 steady frames. Stacks were often cut short, so only self time is reliable. Self time by group, main thread:

| Group | Share of samples |
|---|---|
| malloc and free | 15 percent |
| taffy layout | 14 percent |
| Editor and markdown code (`visible_positions_raw`, `render_runs`, grapheme segmentation, row building) | 12 percent |
| GPUI tab stop map (`TabStopPath::clone`, sum tree push and drop) | 9 percent |
| GPUI div, style refine, element ids and element state | 12 percent |
| Drop glue (mostly the frame's mouse listener closures, dropped in `Window::draw`) | 5 percent |
| Facet view code | 2 percent |
| gpui-kit `test_support` | 2 percent |

Among the samples with a full stack, dropping the previous frame's mouse listeners (`Vec<Option<AnyMouseListener>>` in `Frame::clear`) took 14 percent. Each clickable element registers several boxed listeners per frame (click, hover, tooltip, focus). This is the cost of the facet's 400 or so clickable elements, not of any one feature.

## 3. Causes and fixes, ranked by saving per risk

| Rank | Fix | Saving per steady frame | Risk | Files | Effort |
|---|---|---|---|---|---|
| 1 | Draw only the pieces near the viewport (virtualize the column) | About 10 ms at 100 pieces. Frame becomes about 1 ms. Also helps resize and scroll | High | `facet/render.rs`, `facet/keys.rs`, `facet.rs`, facet tests | Large, several days |
| 2 | Make the gap row lighter | 2 to 3.5 ms | Medium | `facet/render.rs` (`render_gap`), `facet_ui.rs` (`icon_chip`), `facet/keys.rs` | Medium, about 1 day |
| 3 | Skip editor prepaint work for pieces outside the viewport | Up to 2 ms | Medium | `editor_element.rs` | Small to medium |
| 4 | Fewer tab stops per frame | 0.6 to 1.2 ms | Medium | `facet/keys.rs`, `facet/render.rs` | Medium |
| 5 | Cheaper `Stops` bookkeeping | 0.1 to 0.2 ms | Low | `facet/keys.rs` | Small |
| 6 | Compute theme colours once per frame | About 0.1 ms | Low | `facet/render.rs`, `facet_ui.rs`, `facet/collection.rs` | Small |
| Not advised | `.cached` piece views, precomputed crumb data in `plan` | Under 0.3 ms on scroll frames | Medium | | |

### 1. Virtualize the column

Cause: the column is one `overflow_y_scroll` div with every piece and every gap row as a child. GPUI lays out, prepaints and paints all of them every frame. The cost is linear: about 0.11 ms per piece with its gap. The window shows 3 or 4 pieces.

Fix: draw only the pieces in the viewport plus a margin. Two ways:

- GPUI's `list()` with `ListState`. It supports items of different heights and measures them lazily. It keeps the focused item drawn (`splice_focusable`). It has `scroll_to_reveal_item` and `bounds_for_item`. On a width change it forgets all heights. It measures each item again at its next draw. Until then the scrollbar size is an estimate. The option `measure_all` measures every item at once. That costs one full frame per width change.
- A hand-made scheme: keep the last measured height of each piece at a width, and draw pieces outside the viewport as plain spacers of that height. Pieces whose width changed need a measure without a paint.

What it breaks or touches: `j`/`k` use the tops of all pieces (`piece_offset`). Tab order walks stops that the view no longer draws. Several facet tests find off-screen pieces by id. A revealed block and `Show more` move the scroll anchor. The measured-layout work of today (one frame, no correction) has to hold inside the list too.

Saving estimate: from the scaling numbers, about 8 to 10 drawn pieces cost about 1 ms. So 11 ms saved at 100 pieces, and the saving grows with the cap.

### 2. A lighter gap row

Cause: each of the 101 gap rows has a row div, two bordered icon chips, a count label and a `Show all` text button. Each chip is a tab stop with a focus handle, a click listener, a hover style, a tooltip and an SVG icon. That is about 9 elements and 3 tab stops per gap. Removing the chips alone saved 2.3 ms. Removing all but the count saved 3.7 ms.

Fix: fewer elements and fewer stops per gap without losing a function. For example, one tab stop per gap with the reveal direction on keys, or chevrons that are clickable but not tab stops. This is a design and keyboard change, so it needs the design spec and ADR owner to agree.

### 3. Skip off-screen editor prepaint

Cause: `EditorElement::prepaint` builds every row of every piece (frame rows, placed lines, fills) each frame, also for pieces far outside the viewport. It is 2.4 ms of the 3.5 ms editor cost. The spike column pays it too, so it is not facet overhead. It is still a large share of the frame.

Fix: when the editor's bounds do not touch the content mask, insert the hitbox and record the painted geometry, but build no rows. Risk: tests and the measure guard read `painted` (rows and origin). They must still be right. Fix 1 makes this fix unnecessary.

### 4. Fewer tab stops

Cause: 402 tab stop focus handles per frame. GPUI's `TabStopMap::insert` clones the current path and inserts into a persistent `SumTree` for each one. That was 9 percent of samples. The no-tracking ablation saved 0.6 to 1.2 ms.

Fix: use one roving tab stop per piece. Tab enters the piece row and the arrows move inside it. Another way is no tab stop for the buttons of pieces far from the viewport. This changes the keyboard model in `facet/keys.rs`. Fixes 1 and 2 remove most of these stops anyway.

### 5. Cheaper `Stops`

Cause: `Stops::end` keeps handles with `drawn.contains(stop)` over a `Vec`, which is quadratic (402 by 402 compares). `track` clones the `Stop` twice and builds its id string. `Stop::eq` was 0.7 percent of samples. `settle_focus` is 0.11 ms.

Fix: keep `drawn` in a set, or mark kept handles with a frame number. Low risk. Small saving.

### 6. Theme colours once per frame

Cause: `theme::muted` recomputes up to 21 mixes and contrasts per call. It runs 302 times per frame (2114 `mix_rgba` calls). Total 0.11 ms.

Fix: compute `muted`, `divider` and `hover_background` once at the top of `render` and pass them down. Low risk. Do it only together with other work in these files.

### Not advised for speed

- `.cached` views for pieces. GPUI reuses a cached view only at the same bounds. Scrolling moves every piece, so scroll frames still pay in full. The earlier GUI perf review also found stale hover, caret and focus risks. It helps only frames with no scroll and no resize.
- Precomputing crumb and gap labels in `plan`, or avoiding `format!` for `N blocks hidden`. The whole render body is 0.9 ms and these strings are a small part of it.
- The bar, the bar motion code, `menus`, `bar_shape`, `summary`, `reveal_arrived`, datelines and the hint. All are under 0.03 ms per frame with one pick.

## 4. What could not be measured

- GPUI's own layout, prepaint and paint per element type. The timers can wrap only kimun code. The samply stacks were cut short in about 80 percent of samples, so inclusive times inside GPUI are not reliable. Self time and ablation were used instead.
- The real platform. The bench uses the test platform with no GPU work. The app adds scene upload and present, and has no `test_support` cost (0.2 to 0.5 ms here).
- `String` and `SharedString` allocations by type. Only the total allocation count per frame was measured.
- Calls of `kind_list` and `bar.picked`. `render_bar` as a whole is 0.02 ms, so it was not split further.
- The cause of the slow rise of frame time over a long run at 150 paragraphs.
- Effects under 0.5 ms per frame. They are within the noise of a 40-frame mean.

## 5. Recommended next step

Build a spike of fix 1 behind a test: draw only the pieces near the viewport. Check `j`/`k`, Tab order, reveal and the measured-layout guarantees against it. Fix 1 can be too large for now. Then do fix 2, a lighter gap row, after the design owner agrees. It alone removes about a third of the frame. Leave fixes 5 and 6 for a later change to those files.
