# Facet cleanup (slice 7) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove duplication and fragile spots in the facet bar motion and list code that a code review found. The behavior stays the same, except that fewer pointless frames are drawn.

**Architecture:** Five small refactors in `gui/src/workspace/facet/`. Only a change in the bar's shape marks the bar motion. One shared clip-frame helper builds both the bar frame and the hint frame. The bar frame logic splits into a pure decision function and its facts. The three list kinds get one set of name and mapping methods. One timed-note helper owns the timer rule for the undo offer and the refresh report.

**Tech Stack:** Rust, GPUI and `gpui-kit` 0.9.1, crate `kimun-gui`.

**Spec:** The code review in this session (findings 1, 2, 4, 6, 7 and 9). The motion rules are in `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`. Finding 3 (replace the hint collapse with kit `Presence` and `MotionReveal`) is out of scope here. A separate exploration decides it: `design/plans/facet-hint-presence-exploration-2026-11-20.md`. Do not touch the hint collapse logic beyond what Task 2 and Task 3 name.

## Global Constraints

- No behavior change that a user can see. At rest the bar and the hint are drawn exactly as today.
- The bar frame keeps no element id. The kit keys popover, field and chip state by element path. An id on the frame brought the list flicker back. The helper in Task 2 documents this once.
- The call order of tab stop recording in `render` does not change.
- Only `gui/src/workspace/motion.rs` names the kit's motion types.
- Existing tests keep their intent. A test changes only in a place that a task names. List every edit to an existing test in the report.
- Each file stays under about 500 lines. Each new file has a module doc of 3 to 6 plain short lines.
- No new dependency.
- The user commits. Implementers never commit, never `git add`, never stash and never checkout.
- Every implementer runs `cargo fmt --check` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace` before reporting.
- Known red test: `core/tests/extraction_snapshot`. Known flaky tests: the session gone-flash test and a `query_builder` "no reactor" test. The baseline for `cargo test -p kimun-gui` is 1845 passed.
- Packages: `kimun-gui`, `kimun-notes`, `kimun_core`.

## Review Focus

- A pick still animates the bar. Four actions leave the bar's rows unchanged: `Show more`, `Show all`, a gap reveal and a text reload. They ask for no measuring frame and no animation frame.
- The list flicker stays fixed. Picking in an open list keeps the list open through the bar motion, with the bar frame and the hint frame both id-less.
- Reduced motion, the first frame, a hidden then drawn bar, a capped bar, a width change and an arrived stop behave as before. A pure `decide` function covers each case in a unit test with no window.
- The undo offer ends after 8 seconds. The refresh report ends after 6 seconds. A second start replaces the first. Dropping the view cancels both.
- A renamed or added list kind needs one edit, not six.

---

### Task 1: Mark the bar only when its shape changes

**Files:**
- Modify: `gui/src/workspace/facet/bar_motion.rs`, `gui/src/workspace/facet/chunks.rs`, `gui/src/workspace/facet/undo.rs`
- Test: `gui/src/workspace/facet_motion_edge_tests.rs`

**Interfaces:**
- Produces `BarMotion::mark_if_shape_changed(&mut self, shape: BarShape)`. `BarShape` is a small `PartialEq` value. It holds what the bar draws: the picks, the chip counts (`KindCounts`), whether the summary row shows, and whether the `Picks cleared` row shows. Build it in one function `FacetView::bar_shape(&self) -> BarShape`.
- `plan` calls `mark_if_shape_changed(self.bar_shape())` instead of `mark()`. The undo timeout keeps a direct `mark()` because its shape change is the row going away. `mark()` stays for that use.
- The first shape seen is stored with no mark.

- [ ] **Step 1: Write failing tests** in `facet_motion_edge_tests.rs`:
  - `show_more_asks_for_no_measuring_frame`
  - `a_gap_reveal_asks_for_no_measuring_frame`
  - `a_text_reload_that_keeps_the_bar_shape_asks_for_no_measuring_frame`
  - `a_pick_still_marks_the_bar`
  - `a_count_change_without_a_pick_marks_the_bar` (new text changes a chip count)
- [ ] **Step 2: Run** `cargo test -p kimun-gui facet_motion`. Expect the first three tests to fail.
- [ ] **Step 3: Implement** `BarShape`, `bar_shape` and `mark_if_shape_changed`. Reuse the counts the view already caches. Do not recompute counts.
- [ ] **Step 4: Run** `cargo test -p kimun-gui facet` and `cargo test -p kimun-gui motion`. Expect all green.

### Task 2: One clip-frame helper and one identity rule

**Files:**
- Modify: `gui/src/workspace/facet/bar_motion.rs`, `gui/src/workspace/facet_motion_tests.rs`, `gui/src/workspace/facet_motion_edge_tests.rs`, `gui/src/workspace/facet/ids.rs`

**Interfaces:**
- Produces a private `fn clip_frame(child: impl IntoElement, measured: Rc<Cell<f32>>, selector: &'static str, height: Option<f32>, cap: bool) -> AnyElement` in `bar_motion.rs`. It builds an id-less flex column. The column has `overflow_hidden` and a debug selector. It measures its first child with `on_children_prepainted`. It takes an optional fixed height. It adds `max_h(relative(0.4))` in the case that `cap` is true.
- `framed_bar` and `framed_hint` become thin calls to `clip_frame`. Both frames are id-less and use a debug selector. Remove `HINT_FRAME_ID` as an element id. Keep a selector constant for tests.
- The doc comment on `clip_frame` states the identity rule once: no element id, because the kit keys state by element path.
- Tests find the hint frame by selector like the bar frame.

- [ ] **Step 1: Write failing tests:**
  - `the_hint_frame_has_no_element_id_and_keeps_its_children_path` (the path of the hint text does not change between rest and the motion frame)
  - `both_frames_are_found_by_selector`
- [ ] **Step 2: Run** `cargo test -p kimun-gui facet_motion`. Expect failures for the hint path test.
- [ ] **Step 3: Implement** `clip_frame` and the two thin wrappers. Update the tests that find the hint frame by id.
- [ ] **Step 4: Run** the full `cargo test -p kimun-gui facet` and `cargo test -p kimun-gui motion`. Expect all green. List every test you edited.

### Task 3: A pure decision for the bar frame

**Files:**
- Modify: `gui/src/workspace/facet/bar_motion.rs`
- Test: `gui/src/workspace/facet_motion_edge_tests.rs` (or a `#[cfg(test)] mod` inside `bar_motion.rs` for the pure function)

**Interfaces:**
- Produces `struct BarFacts` with the inputs of one frame: `painted: bool`, `first: bool`, `width_changed: bool`, `capped: bool`, `reduced: bool`, `changed: bool`, `measure: bool`, `moving: bool`, `arrived: bool`, `clips: bool`, `past_cap: bool`.
- Produces `enum Decision { Rest, Measure, Move, Snap }` and `fn decide(facts: &BarFacts) -> Decision`. It is a pure function with no window and no kit types.
- `bar_frame` gathers the facts, calls `decide`, then acts on the result. `motion.snapped` is assigned once from the decision. The hint reads it as before.
- The decision keeps today's rules exactly. Read the current `bar_frame` and write the table of cases first. The reduced motion fact stays, because a reduced motion bar draws no frame.

- [ ] **Step 1: Write failing unit tests** for the pure function, one per case, with no window:
  - `a_bar_that_never_painted_snaps`
  - `a_width_change_snaps`
  - `a_capped_bar_snaps`
  - `reduced_motion_snaps`
  - `an_unchanged_bar_rests`
  - `a_changed_bar_measures_first`
  - `a_measured_bar_moves_until_the_follow_ends`
  - `an_arrived_stop_snaps_only_when_the_frame_clips`
  - `a_height_past_the_cap_snaps_after_the_measuring_frame`
  - `the_first_painted_frame_seeds_and_does_not_collapse_to_zero`
- [ ] **Step 2: Run** the new tests and expect them to fail because `decide` is missing.
- [ ] **Step 3: Implement** `BarFacts`, `Decision` and `decide`. Rewrite `bar_frame` to use them. The existing `facet_motion` tests must pass unchanged.
- [ ] **Step 4: Run** `cargo test -p kimun-gui facet_motion` and the full facet tests. Expect all green.

### Task 4: One source for the list kind names and mappings

**Files:**
- Modify: `gui/src/workspace/facet.rs`, `gui/src/workspace/facet/line.rs` and `gui/src/workspace/facet/more.rs`.
- Modify: `gui/src/workspace/facet_list.rs`, in the case that it names kinds.

**Interfaces:**
- Add methods on `ListKind` in the file where it is defined: `name(self) -> &'static str` (Tags, Links, Sections, Find), `facet_kinds(self) -> &'static [FacetKind]` (the facet kinds the list holds), and `chip_order() -> [ListKind; 3]`.
- `render_chips`, `list_name`, `group_label`, `empty_text`, `list_holds` and `list_drawable` use these. `group_label(FacetKind)` becomes a method on `FacetKind`'s display helper or reuses `ListKind::name` through a mapping. `list_changed` uses `list_open`.
- No behavior change and no label change.

- [ ] **Step 1: Write failing tests** (a small unit test module):
  - `each_list_kind_has_one_name_used_by_chips_lists_and_groups`
  - `list_holds_and_list_drawable_agree_with_the_facet_kinds_of_each_list`
  - `list_changed_ignores_a_close_of_a_list_that_is_no_longer_open`
- [ ] **Step 2: Run** them and expect failures for the missing methods.
- [ ] **Step 3: Implement** the methods and replace the parallel matches and literals. Grep for `"Tags"`, `"Links"` and `"Sections"` and make sure each appears once.
- [ ] **Step 4: Run** the full `cargo test -p kimun-gui facet`. Expect all green and no label changes.

### Task 5: One timed-note helper

**Files:**
- Create: `gui/src/workspace/facet/timed.rs`
- Modify: `gui/src/workspace/facet/undo.rs`, `gui/src/workspace/facet/collection.rs`, `gui/src/workspace/facet.rs` (module registration)

**Interfaces:**
- Produces `pub(super) struct Timed { task: Option<Task<()>> }` with `start(&mut self, after: Duration, cx: &mut Context<FacetView>, expire: impl FnOnce(&mut FacetView, &mut Context<FacetView>) + 'static)`, `cancel(&mut self)` and `is_active(&self) -> bool`. A new `start` replaces the old task. Dropping the struct cancels the timer. The helper owns the spawn, the weak view update and the notify.
- `Undo` uses `Timed` with 8 seconds. Its expiry hides the offer and marks the bar (a direct `mark()` stays).
- The refresh report uses `Timed` with 6 seconds. Its expiry ends the report. It needs no bar mark because the collection line is outside the bar. Say so in a comment.

- [ ] **Step 1: Write failing tests:**
  - `a_second_start_replaces_the_first_timer`
  - `dropping_the_view_cancels_the_timer`
  - `the_undo_offer_ends_after_eight_seconds`
  - `the_refresh_report_ends_after_six_seconds`
  - `a_pick_ends_the_undo_offer_and_cancels_its_timer`
- [ ] **Step 2: Run** them and expect failures for the missing helper.
- [ ] **Step 3: Implement** `Timed`. Move both timers onto it. Keep the existing undo and refresh tests unchanged.
- [ ] **Step 4: Run** the full `cargo test -p kimun-gui`, `cargo test -p kimun-notes`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`. Expect green apart from the known red and flaky tests, and the passed count equal to 1845 plus the new tests.

## Manual check

Nobody tests the drawing. Open the July journal in a facet view. Click `Show more` and a gap reveal and check the bar does not twitch. Pick a tag and watch the bar grow once. Pick several rows in an open list and check the list stays open. Clear, wait 8 seconds and check the `Undo` offer goes away. Refresh a collection and check the report goes away after 6 seconds.
