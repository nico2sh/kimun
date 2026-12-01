# Facet measured pieces Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every piece of the facet view gets its height in the same frame that it gets its width. The correcting second frame goes away.

**Architecture:** The spike already added a text-sized read-only editor. It reports its own wrapped height through a measured layout, and prepaint reuses the columns that the measure chose. The facet view still wraps each piece in a fixed-height holder and still runs the second pass. This plan removes the holder height and the second pass, so the piece height comes from its own measure.

**Tech Stack:** Rust, GPUI (`gpui-pre` 0.3.12) and `gpui-kit` 0.9.1, crate `kimun-gui`.

**Spec:** `design/plans/facet-resize-check-review-2026-11-20.md` (the design, option A, and the task outline) and `plans/facet-measured-layout-spike-report-2026-11-20.md` (the evidence and the code that exists). Read both first. The spike code lives in `gui/src/editor_view/measure.rs`, `gui/src/editor_view.rs`, `gui/src/editor_element.rs` and `gui/src/measure_tests.rs`.

## Global Constraints

- The note editor and every other normal editor keep their exact behavior. Only a text-sized read-only editor uses the measured path.
- No visible change except the removal of the one wrong frame. At rest the facet view looks and scrolls as today.
- The bar animation keeps its rules. The four bar motion tests keep their intent. They assert that no next frame is asked instead of reading the old `resize_asked` flag.
- The guard that makes prepaint skip its own `prepare_frame` assumes nothing edits a piece between layout and prepaint. Document the assumption on the guard and add a debug assertion that catches an edit in that window.
- Only `gui/src/workspace/motion.rs` names the kit's motion types. This plan touches no motion type.
- Each file stays under about 500 lines. New files get a module doc of 3 to 6 plain short lines.
- No new dependency.
- The user commits. Implementers never commit, never `git add`, never stash and never checkout.
- Every implementer runs `cargo fmt --check` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace` before reporting.
- Known red test: `core/tests/extraction_snapshot`. Known flaky tests: the session gone-flash test and a `query_builder` "no reactor" test. The baseline for `cargo test -p kimun-gui` is 1881 passed.
- Packages: `kimun-gui`, `kimun-notes`, `kimun_core`.

## Review Focus

- A window resize sizes every piece correctly in the first frame at the new width. The last piece is at its right place. No frame draws a piece too short or too tall.
- New text in a piece (a reload, a pick that replans, a reveal) is sized by its own wrap in its first frame. The column below moves once.
- A click that unfolds a concealed link changes the rows of its piece. The piece gets its new height in the same frame.
- A large piece whose wrap lands from the background grows in the frame that the wrap lands.
- Tab, `j` and `k` scroll a piece into view with the right height. The ring is not clipped.
- The guard against a second `prepare_frame` never draws stale text. A caret move or a scroll inside prepaint is checked by a test or by the debug assertion.
- A 100-piece facet view is not slower than today in a steady frame and is faster on resize.

---

### Task 1: Remove the second pass from the facet view

**Files:**
- Modify: `gui/src/workspace/facet.rs`, `gui/src/workspace/facet/chunks.rs`, `gui/src/workspace/facet/render.rs`, `gui/src/workspace/facet/test_seams.rs`
- Modify: the facet tests that read the second pass.
- These are `gui/src/workspace/facet_tests.rs`, `facet_motion_tests.rs`, `facet_motion_edge_tests.rs` and `facet_motion_shape_tests.rs`.
- Also `collection_tests.rs`, `facet_line_tests.rs`, `facet_undo_tests.rs` and `facet_chrome_tests.rs`, as needed.

**Interfaces:**
- In `render_chunk` (`facet/render.rs`), the piece holder keeps `flex_none` and drops its fixed height. The text-sized editor inside gives the height.
- Remove from `FacetView`: `sized_rows`, `laid_out`, `frame_asked`. Remove the methods `rows_of`, `rows_changed` and `painted`, the `resize_check` canvas, and its mount in `render`. Grep first for every reader of `rows_of` and `sized_rows`. The review lists these places: chunks.rs 109-176 and facet.rs 195-201 and 269-271. It also lists render.rs 234-237, 436-438 and 478, and test_seams.rs 64-65 and 83-85. Report any reader outside that list before you remove it.
- Remove the test seams `sized_rows()` and `resize_asked()`.
- Where a test needs the piece row count, read it from the editor layout (`visual_line_count`) or from the drawn bounds.

- [ ] **Step 1: Write the failing tests** (they replace the second-pass tests):
  - `a_resize_sizes_every_piece_in_the_same_frame` replaces `a_frame_that_changes_the_rows_asks_for_one_more_and_then_settles`. Check geometry in the first frame, including the last piece (the last-row check at the end of `facet_tests.rs` shows the way).
  - `a_swapped_text_is_sized_by_its_own_wrap_in_its_first_frame` replaces `a_swapped_text_is_not_sized_by_the_old_layout`.
  - `a_large_chunk_grows_in_the_frame_its_background_layout_lands` replaces the large chunk test.
  - `a_revealed_block_moves_the_column_once`.
  - `a_click_that_unfolds_a_link_resizes_its_piece_in_the_same_frame`. Prove this one before you remove the second pass.
  - `no_next_frame_is_asked_for_sizing_after_any_change` (a resize, a pick, a reveal, a reload: each draws one frame, and the next frame asks for no correction).
- [ ] **Step 2: Run** `cargo test -p kimun-gui facet`. Expect the new tests to fail or not compile where they read the removed seams. Find out which tests fail only because they read a removed seam, and list them.
- [ ] **Step 3: Implement.** Drop the holder height first and run the facet tests with the second pass still present, to prove the measured height alone is right. Then remove the second pass and the seams. Rewrite the old tests for the new first-frame rules and keep their intent. Say in the report which tests you rewrote or deleted and why.
- [ ] **Step 4: Run** the full `cargo test -p kimun-gui`, `cargo test -p kimun-notes`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`. Expect green apart from the known red and flaky tests.

### Task 2: Guard the skipped prepare_frame

**Files:**
- Modify: `gui/src/editor_element.rs`, `gui/src/editor_view/measure.rs`
- Test: `gui/src/measure_tests.rs`

**Interfaces:**
- The guard that makes prepaint skip its own `prepare_frame` gets a doc comment that states the assumption: nothing edits the editor between layout and prepaint of the same frame.
- A `debug_assert!` (active in test builds) checks the assumption: the editor revision (or text length and caret) that prepaint sees equals the one that the measure saw. If you find no cheap revision counter, add one small counter that the editor bumps on edit and on caret move.
- Remove the dead `take` function that the editor flags in `measure.rs`, or use it.

- [ ] **Step 1: Write the failing tests:**
  - `an_edit_between_measure_and_prepaint_trips_the_debug_assertion` (a `#[should_panic]` test that edits the editor from a callback that runs between layout and prepaint, or the closest honest simulation).
  - `a_caret_move_in_a_frame_is_drawn_with_current_rows` (a scroll-into-view or caret move that changes the rows still draws the right text in the next frame).
- [ ] **Step 2: Run** `cargo test -p kimun-gui measure`. Expect the new tests to fail.
- [ ] **Step 3: Implement** the revision check and the doc. Remove the dead function.
- [ ] **Step 4: Run** `cargo test -p kimun-gui measure` and the editor tests. Expect all green.

### Task 3: Bench in the facet view and final gates

**Files:**
- Modify: `gui/src/measure_tests.rs` (move or add the bench to a facet view with 100 pieces at the cap)

- [ ] **Step 1:** Add an `#[ignore]` bench. It opens a facet view with 100 wrapping pieces. It times 20 steady frames and 20 resize frames. Run it in release with `cargo test --release -p kimun-gui <name> -- --ignored --nocapture`. Report the numbers. The spike report has the baseline: steady 4.5 ms and resize 7.0 ms for the measured path. The fixed holders took 5.4 ms and 13.9 ms. The facet view must stay within 20 percent of the spike's measured path.
- [ ] **Step 2:** Run the full gate set: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --profile bench --workspace --all-targets`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, `python3 .github/scripts/check-host-fs.py`, `bash .github/scripts/check-logic-layer.sh`, `cargo test -p kimun-gui`, `cargo test -p kimun-notes`. Report any gate you did not run.

## Manual check

Nobody tests the drawing. Open a collection with long wrapping notes. Drag the window edge and check no piece flashes too short or too tall. Click a concealed link in a piece and check the piece grows with no flash. Click `Show more` and a gap reveal and check the column moves once. Pick a tag and check the bar and the pieces move together.
