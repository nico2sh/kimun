# Facet viewport virtualization Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The facet view draws only the pieces near the viewport. A steady frame with 100 pieces drops from about 11.7 ms to about 1 ms.

**Architecture:** Each undrawn piece becomes a spacer of known height. A height table gives that height. The table is keyed by width, font size and the edit stamp of the piece. A drawn range follows the scroll offset plus one viewport of margin. The piece that holds the keyboard and a piece in a drag are pinned and always drawn at their real place.

**Tech Stack:** Rust, GPUI (`gpui-pre` 0.3.12) and `gpui-kit` 0.9.1, crate `kimun-gui`.

**Spec:** `plans/facet-virtualization-spike-report-2026-11-20.md`. It holds the measured table, the answers (a) to (j), the four owner decisions and the file estimate. Read it first. The isolated spike code lives in `gui/src/virtual_spike_tests.rs`. It shows a working height table, spacers and range.

## Owner decisions (settled)

- A screen reader sees only the drawn pieces. The summary and the shown count still give the totals.
- Tab enters the column at the first drawn piece. There is no plan-driven Tab.
- A column stop that takes the keyboard scrolls its piece into view.
- The piece with the keyboard and a piece in a drag are always drawn.

## Global Constraints

- At rest the facet view looks and scrolls as today. The column has the same total height as today in every frame.
- The note editor and every other view keep their exact behavior.
- The bar animation, `Stops`, `settle_focus`, `plan`, the measured pieces, `Show more` and the session keep their code.
- The session saves no scroll offset. Do not add one.
- A debug assertion compares the height table with each drawn item. A mismatch above 1 px fails in test builds.
- Only `gui/src/workspace/motion.rs` names the kit's motion types. This plan touches no motion type.
- Core owns vault logic and paths. This plan touches only the GUI crate.
- Each file stays under about 500 lines. New files get a module doc of 3 to 6 plain short lines.
- No new dependency.
- The user commits. Implementers never commit, never `git add`, never stash and never checkout.
- Every implementer runs `cargo fmt --check` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace` before reporting.
- Known red test: `core/tests/extraction_snapshot`. Known flaky tests: the session gone-flash test and a `query_builder` "no reactor" test. The baseline for `cargo test -p kimun-gui` is 1890 passed.
- Packages: `kimun-gui`, `kimun-notes`, `kimun_core`.

## Review Focus

- The column is exactly as tall as today in every frame. A pick, a reveal, a reload and a resize leave the scroll offset where today leaves it.
- A wrong or stale height never shifts the drawn pieces. A font size change or a width change clears the cache.
- Tab and Shift+Tab walk every stop in both directions. Each stop that takes the keyboard is in view with its ring not clipped.
- `j` and `k` land on the right piece for a piece that is far off screen.
- A drag that leaves the viewport keeps its piece drawn and ends at release. Ctrl or Cmd+C copies the selection of a piece that is far from the viewport.
- The empty message, `Show more` and the datelines stay right at the start, in the middle and at the end of a long collection.
- The bar animation keeps its rules while the range follows a moving column height.

---

### Task 1: The height table and the drawn range

**Files:**
- Create: `gui/src/workspace/facet/window.rs`
- Modify: `gui/src/workspace/facet.rs` (module line and new fields)
- Test: unit tests inside `window.rs`, or `gui/src/workspace/facet_window_tests.rs` (register it where the other facet tests are registered)

**Interfaces:**
- `Heights`: the table. It stores the rows of each piece with the width, the font size and the edit stamp that measured it. It stores the height of a dateline, a gap row and a crumbs row. A new width or a new font size clears it.
- `Heights::top_of(piece: usize) -> Pixels` and `Heights::total() -> Pixels`: the offsets and the column height from the table, the same sums the spacers use.
- `drawn_range(offset: Pixels, viewport: Pixels, heights: &Heights) -> Range<usize>`: the pieces that touch the viewport plus one viewport above and one below.
- `pinned(focused: Option<usize>, dragging: Option<usize>) -> SmallPins`: the pieces that must be drawn. Use a plain `Vec<usize>` of at most two entries.
- `Spacer`: an element that reports a known height and paints nothing.
- Add `heights: Rc<RefCell<Heights>>` and `drawn: Range<usize>` to `FacetView`. Add `#[cfg(test)] draw_all: bool`.

- [ ] **Step 1: Write the failing tests.**
  - `the_range_covers_the_viewport_and_one_viewport_each_side`
  - `the_range_follows_the_scroll_offset_and_clamps_at_both_ends`
  - `the_table_top_of_matches_the_sum_of_heights_and_gaps`
  - `a_width_change_or_a_font_size_change_clears_the_rows`
  - `a_changed_edit_stamp_replaces_only_that_piece`
  - `a_gap_with_nothing_hidden_adds_no_row_height`
  - `pins_hold_the_focused_and_the_dragged_piece_once_each`
- [ ] **Step 2: Run** `cargo test -p kimun-gui facet_window`. Expect the new tests to fail to compile or to fail.
- [ ] **Step 3: Implement** `window.rs`. Port the table and the range from `virtual_spike_tests.rs`. Key the cache by width, font size, rem and the edit stamp. Keep the module under 250 lines.
- [ ] **Step 4: Run** `cargo test -p kimun-gui facet_window`. Expect green.

### Task 2: Draw spacers and pinned pieces

**Files:**
- Modify: `gui/src/workspace/facet/render.rs`, `gui/src/workspace/facet.rs`, `gui/src/workspace/facet/test_seams.rs`, `gui/src/editor_view.rs`
- Modify: the facet tests that read every piece, as needed (`facet_size_tests.rs`, the cap tests, `collection_tests.rs`)

**Interfaces:**
- `render_body` in `render.rs` emits: a leading spacer, the drawn items in order, the pinned items at their real place between split spacers, a trailing spacer. `Show more` and the empty message come after the trailing spacer and are always drawn.
- A dateline belongs to the first piece of a member. A piece that is drawn draws its dateline, its gap row and its crumbs row. The table counts the same rows.
- Add a `pub(crate)` read of `EditorView::dragging` (3 lines).
- Remove `piece_items` from `FacetView`. Report every reader before you remove it.
- A debug assertion in the render path checks each drawn item. It compares the table top and height with the drawn bounds. The tolerance is 1 px.
- `test_seams.rs`: add `set_draw_all(bool)` and `drawn_range() -> Range<usize>`.

- [ ] **Step 1: Write the failing tests.**
  - `a_collection_of_100_pieces_draws_only_the_pieces_near_the_viewport`
  - `the_column_is_as_tall_as_the_sum_of_its_pieces_in_every_frame`
  - `scrolling_moves_the_drawn_range_and_keeps_the_total_height`
  - `a_pick_a_reveal_and_a_reload_keep_the_scroll_offset`
  - `the_focused_piece_is_drawn_even_when_it_is_far_from_the_viewport`
  - `a_piece_in_a_drag_stays_drawn_until_release`
  - `ctrl_c_copies_the_selection_of_a_far_pinned_piece`
  - `show_more_and_the_empty_message_are_drawn_after_the_trailing_spacer`
  - `a_font_size_change_clears_the_height_table_and_keeps_the_layout_right`
  - `the_height_table_matches_every_drawn_item_within_one_pixel` (the debug assertion has a test that trips it with a forged height)
- [ ] **Step 2: Run** `cargo test -p kimun-gui facet`. Expect the new tests to fail. List the old tests that fail only because a piece is undrawn.
- [ ] **Step 3: Implement.** First add the spacers and the range with `draw_all` true in every test, and prove that all tests pass. Then turn `draw_all` off by default in test builds. Set it only in the tests that read every piece. Say in the report which tests you changed and why.
- [ ] **Step 4: Run** `cargo test -p kimun-gui` and `cargo clippy --workspace --all-targets -- -D warnings`. Expect green apart from the known red and flaky tests.

### Task 3: Keys, Tab and the column reveal

**Files:**
- Modify: `gui/src/workspace/facet/keys.rs`, `gui/src/workspace/facet/render.rs` (as needed)
- Test: `gui/src/workspace/facet_tests.rs` or a new `facet_window_keys_tests.rs`

**Interfaces:**
- `step_piece` computes the top of the target piece from `Heights::top_of`. It sets the offset on the same `ScrollHandle`. `piece_offset` stays as it is.
- When a column stop arrives (`Stops::arrived`), the view scrolls the column so the piece of that stop is in view. The bar part of `reveal_arrived` does not change.
- Pins come from the focused stop, the focused editor and `dragging`. `Stops::end` never lets go of the focused stop. `settle_focus` never hands the keyboard back to the view because of a scroll.

- [ ] **Step 1: Write the failing tests.**
  - `j_and_k_land_on_the_right_piece_for_a_far_piece`
  - `tab_walks_every_stop_down_the_column_and_shift_tab_walks_back`
  - `a_stop_that_takes_the_keyboard_is_scrolled_into_view`
  - `the_focus_ring_of_a_scrolled_in_stop_is_not_clipped`
  - `tab_from_the_bar_enters_the_column_at_the_first_drawn_piece`
  - `reveal_arrived_still_scrolls_the_bar_for_a_bar_stop`
  - `settle_focus_keeps_the_keyboard_when_the_column_scrolls`
- [ ] **Step 2: Run** `cargo test -p kimun-gui facet`. Expect the new tests to fail.
- [ ] **Step 3: Implement** the three changes above. Keep the change in `keys.rs` under about 80 lines.
- [ ] **Step 4: Run** `cargo test -p kimun-gui` and `cargo test -p kimun-notes`. Expect green apart from the known red and flaky tests.

### Task 4: Bench, cleanup and final gates

**Files:**
- Modify: `gui/src/workspace/facet_size_tests.rs` (the 100-piece bench)
- Modify or delete: `gui/src/virtual_spike_tests.rs` and its line in `gui/src/main.rs`

- [ ] **Step 1:** Run the 100-piece facet bench in release with `cargo test --release -p kimun-gui <name> -- --ignored --nocapture`. Report the numbers for 20 steady frames, 20 scroll frames and 20 resize frames. The spike target is under 1.5 ms for a steady frame. The baseline of today is about 12 ms steady and 14 to 15 ms on resize.
- [ ] **Step 2:** Move the tests of the spike file that still prove something into the facet tests. Delete the rest of `virtual_spike_tests.rs` and its registration in `main.rs`. Say in the report what you kept.
- [ ] **Step 3:** Run the full gate set: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --profile bench --workspace --all-targets`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, `python3 .github/scripts/check-host-fs.py`, `bash .github/scripts/check-logic-layer.sh`, `cargo test -p kimun-gui`, `cargo test -p kimun-notes`. Report any gate you did not run.

## Manual check

Nobody tests the drawing. Open a collection of 100 pieces. Scroll fast with the wheel and with the scrollbar and check that no piece flashes or jumps. Press Tab from the bar and walk down 20 stops. Press `j` ten times and `k` ten times. Drag a text selection past the bottom edge and release. Click `Show more` and pick a tag while scrolled far down. Drag the window edge. Check that the bar animation stays smooth.
