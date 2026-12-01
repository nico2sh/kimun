# Review: the facet view resize_check second pass

Date: 2026-11-20. Branch: facet-core-slice-1. Kit: gpui-kit 0.9.1, gpui-pre 0.3.12, gpui-base 0.9.1.

## Verdict

REPLACE, behind a short spike. Give the editor element of a facet piece a measured height. It reports its own height through `Window::request_measured_layout`. Then the piece is sized right in the same frame, and the second pass goes away. If the spike shows that Taffy measures one editor at more than one definite width per frame, fall back to CLEAN UP ONLY (section 6).

## 1. What the workaround does today

The parts:

- `FacetView::render` fills `sized_rows` from `rows_of(i)` for every piece (gui/src/workspace/facet/render.rs:436-438).
- `render_chunk` gives the editor holder a fixed height of `rows * line_height + rem + 1` pixels (render.rs:234-251).
- `rows_of` has two answers (gui/src/workspace/facet/chunks.rs:113-124). If `laid_out[i]` is true and `layout.row_count()` equals the written line count, it returns the editor visual row count. Else it returns the written line count.
- `laid_out[i]` goes false on new text or a new editor (chunks.rs:32, 43, 58). `painted` sets every flag true after a paint (chunks.rs:137-144).
- `resize_check` is a zero-size `canvas` mounted last in the column (render.rs:478). In its paint closure it calls `painted`. When a piece was sized for other rows, it asks `window.on_next_frame` for one notify (chunks.rs:153-176). `frame_asked` stops loops (facet.rs:200-201).

The editor learns its rows only in prepaint. `EditorElement::request_layout` asks for `relative(1.)` width and height (gui/src/editor_element.rs:360-370). Prepaint computes `cells.fit(width, height)` (editor_element.rs:400) and then calls `editor.prepare_frame(cols, rows)` (editor_element.rs:424). The wrap happens inside that call. So `render` always reads the layout of the previous frame.

### What the user sees in the wrong frame

The piece holder has `overflow_hidden` (render.rs:245). The editor pane fits `floor(height / line_height)` rows (gui/src/grid.rs:85-87).

- Narrower window, or new text that wraps more: the holder is too short. The editor draws its first rows and the last rows are cut off. The column below stays where it was. In the next frame the piece grows and everything below moves down once.
- Wider window, or new text that wraps less: the holder is too tall. Blank rows in the editor background show under the text. In the next frame the piece shrinks and the column below moves up once.
- New text in a piece (reveal, `Show all`, reload, a new plan, a new pick): the first frame sizes the piece by its written lines (chunks.rs:119-122). When the new lines also wrap, the column below moves twice. It moves by the written delta in frame one, then by the wrap delta in frame two. Reveal is the most common case, and this double move reads as a stutter.
- New pieces (open, `Show N more`, the 100-piece cap): every new editor starts at its written line count. Every wrapped paragraph is clipped for one frame.
- A large piece (1000 written lines or more) gets an unwrapped stub layout and a background wrap (tui/src/logic/editor/display.rs:385, 486-508). The result is installed by `jobs.pump` at the start of `prepare_frame` (tui/src/logic/editor/session.rs:135), so inside prepaint. That frame draws the wrapped text in the old height. The next frame grows the piece.
- A click in a piece moves its caret. The mask of the caret row depends on the caret column (display.rs:1036-1044, 970-974), so a link under the caret can unfold and rewrap. That also changes rows after `render` ran. This case is likely but no test covers it.

### How often

The check runs on every paint of the facet view, because the view is not cached (no `.cached(` call wraps it, see workspace.rs). If no row count changed, it asks for nothing. Rows change only after a change in the column count of an editor. The column count changes each time the width crosses one cell (about 8 px at 13 px mono). During a drag resize, every frame that crosses a cell boundary for a wrapping paragraph is one frame behind. `frame_asked` stops a backlog, and the extra notify frame mostly merges with the next resize frame. When the drag stops, one extra frame settles it.

The tests show this. `a_frame_that_changes_the_rows_asks_for_one_more_and_then_settles` (gui/src/workspace/facet_tests.rs:357-371) shows that one resize costs exactly one extra frame. `a_large_chunk_grows_when_its_background_layout_lands` (facet_tests.rs:296-336) and `a_swapped_text_is_not_sized_by_the_old_layout` (facet_tests.rs:387-410) pin the other cases. Four tests assert that the bar animation never asks for a frame: facet_tests.rs:1294, facet_motion_tests.rs:370-385, facet_motion_edge_tests.rs:196-211, facet_line_tests.rs:868-885. The `settle` helper (facet_tests.rs:338-345) runs three frame pairs and is called 28 times across the facet tests. I ran the four central tests: all pass in 0.21 s.

Cost of the workaround itself: one extra full window frame per change. That is cheap. The cost is visual, not CPU.

## 2. How the editor lays out soft wrap

- `Editor::prepare_frame(width, height)` builds a `FrameInput` and calls `EditorSession::prepare_frame` (tui/src/logic/editor/editor.rs:195-208).
- `EditorSession::prepare_frame` pumps finished background jobs, then calls `EditorDisplay::update_sized` (session.rs:124-189).
- If `height == 0`, `update_sized` returns early (display.rs:805-807). The height only sets the viewport. It does not change the wrap.
- Gate 1 parses the text (display.rs:817-942). Gate 2 rebuilds the layout on a change of one of five inputs (display.rs:970-974). These are the content revision, the width, the caret row, the expanded element under the caret, and the hidden front matter rows. A width change forces a full rebuild (display.rs:1120-1121).
- The wrap itself is `Layout::compute(text, width, metrics, hints)` (tui/src/ropetext/layout.rs:136). The hints are the rendered masks (concealed links and markup), the gutter insets (quote depth) and the hidden front matter rows (display.rs:2085-2097). `visual_line_count` and `row_count` are plain reads (layout.rs:248-256).

So the row count is a pure function of the text, the column count, the parse, the caret position and the front matter fold. It is not a function of the text and the column count alone. A second wrap function outside `prepare_frame` must copy Gate 1 and Gate 2. The right move is to call `prepare_frame` earlier, not to write a second wrap function.

Cost: when nothing changed, `prepare_frame` passes through the gates and does almost no work. A width change costs one `Layout::compute` per editor, which today already happens once per width in prepaint. A buffer of 1000 lines or more gets the stub and a background job. That path stays as it is.

Row cache: `crate::row_cache` caches shaped rows by run content and `RowKey` (editor_element.rs:107-129, 435-504). It is a paint cache. It plays no part in row counts.

## 3. GPUI measured layout

`Window::request_measured_layout(style, measure)` exists in gpui-pre 0.3.12 (gpui-pre-0.3.12/src/window.rs:5488-5501). The measure closure is `'static` and receives the known size, the available size, `&mut Window` and `&mut App` (taffy.rs:85-107, 235-278). So it can hold an `Entity<EditorView>` and update it. GPUI text does exactly this: it captures its own state and wraps at `known_dimensions.width` or the definite available width, with a cache keyed on the wrap width (gpui-pre-0.3.12/src/elements/text.rs:654-699).

A measured editor element needs these steps in the closure:

- the width: `known.width`, else a definite `available.width`, else no layout at all,
- the cell metrics: `CellMetrics::from_text_system` with the editor face, font size and line height, the same calls as prepaint (editor_element.rs:396-399),
- the columns: `cells.col_at(width).max(1)`, the same rule as `fit`,
- the rows: `editor.prepare_frame(cols, big)` then `layout.visual_line_count().max(1)`.

It returns `rows * line_height` plus the existing one pixel of slack.

Facts and risks found in the kit source:

- Phase. The closure runs inside `compute_layout`, which runs in the prepaint phase. `EditorElement::prepaint` already calls `view.update` and `prepare_frame` in that phase, so the threading and the tokio context are the same as today. The editor entity is not leased at that time, because `AnyView` renders the editor and then drops the lease before layout.
- Repeated calls. GPUI rebuilds the Taffy tree every frame, so the closure runs at least once per editor per frame. Taffy can call it more than once for one node, for example for an intrinsic size probe. A probe at a different definite width makes `prepare_frame` relayout the whole text. Then the final width relayouts it again. With 100 pieces that is up to 200 full wraps per frame. This is the biggest risk. The guard is: never lay out for `MinContent` or `MaxContent`, and the spike must count the distinct definite widths per editor per frame.
- Rounding. Measured sizes are rounded up to whole device pixels (taffy.rs:302-310). Final edges are snapped with `round_half_toward_zero`, so a box length can differ by one device pixel from the raw layout (taffy.rs:356-385). Prepaint then sees a width that can be one pixel off. Near a cell boundary, prepaint can compute other columns than the measure. Then the piece draws a wrap that does not match its height. Fix: the measure stores its columns on the view, and prepaint of a text-sized editor uses those columns. The height keeps the one pixel of slack, as render.rs:235-237 does today.
- Children. A measured node is a Taffy leaf and cannot have children. Today the read-only editor never opens the autocomplete popup, so the popup child of `request_layout` (editor_element.rs:367-370) is never built for it. The measured path must assert that.
- Large chunks. The measure reports the stub rows until the background wrap lands. The wake-up notifies the editor (gui/src/editor_view.rs:205-221, 313). In the next frame, the pump installs the result inside the measure. So the frame that first draws the wrap also sizes the piece right.
- Determinism. The measure and prepaint call the same `prepare_frame`. The second call in prepaint finds the gates closed and does not relayout.

## 4. Options

### A. Measured layout (recommended)

Design:

1. `EditorView` gets a flag `sized_to_text`, set by `new_read_only`. Only the facet view builds read-only editors today (grep of `new_read_only`: chunks.rs:47 only). A separate flag keeps a future full-pane read-only preview possible.
2. If the flag is set, `EditorView::render` uses `w_full()` instead of `size_full()` (editor_view.rs:397).
3. A new module `gui/src/editor_view/measure.rs` holds `EditorView::rows_at(width, window, cx)`. It computes the cell metrics and the columns, calls `prepare_frame`, stores the columns, and returns the visual rows.
4. `EditorElement::request_layout` calls `window.request_measured_layout` for a text-sized editor, with full width and auto height. The closure uses the width rule of section 3 and returns rows times line height plus one pixel.
5. `EditorElement::prepaint` uses the stored columns for a text-sized editor. All other drawing stays the same.
6. The facet view drops the fixed holder height and everything else of the second pass.

Effect on the code:

- Removed: chunks.rs:109-176 (about 68 lines), facet.rs:195-201 and 269-271 (about 10), render.rs:234-237, 436-438 and 478 (about 8), test_seams.rs:64-65 and 83-85 (about 8). About 95 lines in total.
- Added: about 40 lines in measure.rs, about 30 in editor_element.rs, about 5 in editor_view.rs.
- Files touched: facet.rs, facet/chunks.rs, facet/render.rs, facet/test_seams.rs, editor_view.rs, editor_view/measure.rs (new), editor_element.rs. No change in the tui crate or in core, so the CLAUDE.md layer rules are not affected.

Performance: one extra `prepare_frame` per piece per frame. With unchanged text and width it only passes the gates. That is 100 cheap calls per frame at the cap. The width probe risk above is the only way this gets expensive. A bench with 100 wrapping pieces is part of the spike.

Test impact: about 8 tests change. The `settle` helper can shrink to one frame, but it can stay as it is during the change.

Risk of subtle bugs: medium. The shared `EditorElement` changes, but only behind the flag, so the note editor keeps its exact path. The places to watch are the one pixel snapping, the probe widths, and the caret row in a read-only piece.

### B. Lay out in `render` at known columns

`render` calls `prepare_frame` on each piece with the columns of the previous paint, then reads the rows. This fixes new text at a stable width: reveal, reload, new picks and the cap. It does not fix a resize or the first open, because `render` cannot know the new width. The second pass must stay for those. It removes the `laid_out` flags. About 20 lines removed and 15 added in chunks.rs and render.rs. Performance is the same as today. The risk is low, but the view keeps two mechanisms for one job, and the size still lags during a drag resize.

### C. Clean up only

Move `sized_rows`, `laid_out` and `frame_asked` into one `SecondPass` type in `facet/second_pass.rs`. It owns `rows_of`, `rows_changed`, `painted` and the canvas. Its doc comment names the one wrong frame and lists the cases that cause it. `FacetView` keeps one field. About 10 lines move, almost none change. No behavior change, no test change beyond the two seams. No user benefit.

### D. Accept as is

The workaround is small, tested and cheap in CPU. The GUI has no users yet, so the visual cost reaches nobody today. Against it: the double move on reveal and the lag during a drag resize are flicker. Recent commits on this branch fixed the same kind of flicker elsewhere (17138d86, 16ccee14).

## 5. Recommendation and task outline

REPLACE with option A. Each step is test first.

1. Spike. Add a test counter in `rows_at` for the distinct widths seen per frame. Open a facet view with 100 wrapping pieces and assert one width per editor per frame. Test name: `a_piece_is_measured_at_one_width_per_frame`. If it fails, stop and do option C.
2. `EditorView` flag and `rows_at`. Test: `a_text_sized_editor_reports_its_wrapped_rows_for_a_width`.
3. The measured `request_layout` and the stored columns in prepaint. Tests: `a_text_sized_editor_is_as_tall_as_its_rows`, `the_note_editor_still_fills_its_pane`.
4. Facet view: drop the holder height, `sized_rows`, `laid_out`, `frame_asked`, `rows_of`, `rows_changed`, `painted` and `resize_check`. Rewrite the tests to check geometry in the first frame, with the last-row check of facet_tests.rs:285-293:
   - `a_resize_sizes_every_piece_in_the_same_frame` replaces `a_frame_that_changes_the_rows_asks_for_one_more_and_then_settles`.
   - `a_swapped_text_is_sized_by_its_own_wrap_in_its_first_frame` replaces `a_swapped_text_is_not_sized_by_the_old_layout`.
   - `a_large_chunk_grows_in_the_frame_its_background_layout_lands` replaces the large chunk test.
   - `a_revealed_block_moves_the_column_once`, new.
   - `a_click_that_unfolds_a_link_resizes_its_piece_in_the_same_frame`, new.
   - The four bar motion tests keep their intent. They assert `next_frame(cx) == 0` instead of `resize_asked`.
5. Bench. Run the bench profile gate with 100 pieces and compare the frame time before and after.
6. Run the full CI gate set before the user commits.

## 6. Biggest risk

Taffy can call the measure closure more than once per frame at different definite widths. Each call at a new width relayouts the whole piece, and at 100 pieces that turns a cheap frame into hundreds of full wraps. Step 1 proves or disproves this before any other change. A smaller second risk is the one pixel edge snapping, which step 3 handles with the stored columns.
