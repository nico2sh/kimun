# GUI Motion: Structure Refactors After the Holistic Review

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The motion code says each thing once. Presence and weights live in two stores. A split keeps its per-child motion data in the child. The frame code of the rail, slot, strip and tab lives in one place.

**Architecture:** Task 1 splits the one `Motion` map into a presence store and a weights store. Each store has its own key type, so the special cases in retain and snapshots disappear. Task 2 replaces the three parallel vectors of `Split` with data inside each child. Task 3 adds one `framed` method to `MotionBox` for the four frames. Task 4 takes the small items of the review.

**Tech Stack:** Rust, `gpui-kit` 0.9.1 motion, the headless window tests of the earlier slices.

**Spec:** `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md` (decision 10 changes). The source is the whole-branch code review of 2026-11-14. Read `gui/src/workspace/motion.rs`, `motion_box.rs`, `render_node`, `render_split` and `render_slot` in `tree_view.rs`, `render_tab_strip`, `render_tab` in `tab_strip.rs` and `render_rail` in `workspace.rs` first.

## Global Constraints

- No behavior change. Nothing on screen differs. No test of the earlier slices changes an assertion. A test that names a type or method this plan moves changes only to name the replacement.
- Nothing under `tui` or `core` changes. This includes `Ord` on `TabId`, `SlotId` and `Leaf`: order comes from `Entry::born`.
- Only the `workspace::motion` module (`motion.rs` and the files under `motion/`) names the kit's motion types. The boundary check is `grep -rn "gpui_kit::base::motion" gui/src | grep -v "gui/src/workspace/motion"`, and it must print nothing.
- Motion is presentation only. The layout tree, the focus and the saved layout change at once.
- A leaving element is drawn without input: no focus, no click, a cover over it.
- The user commits. Do not run `git commit`. End each task by reporting that its tests pass.
- Before the work is called done, run the seven gates in the `ci-gates-before-push` memory. Touch the sources with `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +` first, so clippy runs cold.

## Review Focus

- A tab closed together with another tab still leaves in the order the labels began.
- A snapping frame still drops every ghost. A ghost still decays when its cell had a hidden neighbor.
- A weight and a presence never share a key: no code path reads one store with a key of the other.
- A split of the editor's groups still draws with no weights, no ghosts and no finals.
- The rail, the slot, the strip and the tab label clip, anchor and cover exactly as before, at rest and while they move.

---

## File Structure

- Modify `gui/src/workspace/motion.rs`: keeps `MotionKey` (presence keys only), `Spec`, `Presence`, the presence store and the `Motion` facade. It declares `mod weights;`.
- Create `gui/src/workspace/motion/weights.rs`: `CellKey`, `ValueSpec`, `Siblings`, `Ghost`, and the `Weights` store with sampling, ghosts and values.
- Modify `gui/src/workspace/tree_view.rs`: `Split`, `render_node`, `render_node_cell`, `render_split`, `render_slot`.
- Modify `gui/src/workspace/motion_box.rs`: `Clip` and `framed`.
- Modify `gui/src/workspace.rs` (`render_rail`) and `gui/src/workspace/tab_strip.rs` (`render_tab_strip`, `render_tab`, `drawn_tabs`).
- Modify `gui/src/workspace/presets.rs`: the `forget` call.
- Modify the tests that name moved items: `motion_tests.rs` (29 uses), and any file the compiler names.
- Create `gui/src/workspace/motion_test_support.rs` (Task 4) for shared fixtures.

---

### Task 1: Two stores, two key types

**Files:**
- Modify: `gui/src/workspace/motion.rs`, `gui/src/workspace/tree_view.rs`, `gui/src/workspace/presets.rs`, `gui/src/workspace/motion_tests.rs`
- Create: `gui/src/workspace/motion/weights.rs`

**Interfaces:**
- Produces, in `gui/src/workspace/motion/weights.rs` (re-exported by `motion.rs`):
  - `pub(super) struct CellKey { pub leaf: Leaf, pub depth: u8, pub is_leaf: bool }` with `Debug, Clone, Copy, PartialEq, Eq, Hash`, and `CellKey::of(shape: &TreeShape, depth: u8) -> CellKey`. It replaces `MotionKey::cell`.
  - `ValueSpec { key: CellKey, target: f32, speed: Speed, seed_from: Vec<CellKey> }`.
  - `Siblings { prev: Option<CellKey>, next: Option<CellKey>, leaf: bool, px: f64, axis: Axis }` and `Ghost { key: CellKey, siblings: Siblings, weight: f32, from: f32 }`.
  - `pub(super) struct Weights` with: `sample(&mut self, specs: &[ValueSpec], snap: bool, window: &mut Window, cx: &mut App)`, `value(&self, key: CellKey) -> Option<f32>`, `ghosts(&self, depth: u8) -> Vec<Ghost>`, `remember(&mut self, key: CellKey, siblings: Siblings)`, `forget_all(&mut self)`, `keys(&self) -> Vec<CellKey>`. The `Siblings` of a cell is a typed field of its entry, not a `Box<dyn Any>`.
- Produces, in `gui/src/workspace/motion.rs`:
  - `MotionKey { Slot(SlotId), Rail, TabStrip, Tab(TabId) }`: no `Weight` variant.
  - `Motion { presence: HashMap<MotionKey, Entry>, weights: Weights, snap, snap_next, leaves, births, last_* }`. `Entry` holds only the presence fields, `born`, `left`, `speed` and the widget snapshot.
  - `Motion::sample_values` becomes `Motion::sample_weights(&mut self, specs: &[ValueSpec], window, cx)`, which calls `Weights::sample` with the frame's `snap`. `Motion::value`, `Motion::ghosts` and the `Siblings` use of `remember` forward to `weights`. `Motion::forget(drop)` takes a `MotionKey` predicate only. `Motion::forget_weights()` calls `Weights::forget_all`.
- `install_layout` in `presets.rs` calls `forget` for slots and `forget_weights` for weights.
- The `retain` in `sample_all` loses its `MotionKey::Weight` arm. The `retain` in `sample_weights` loses its filter on the key kind.

- [ ] **Step 1: Write the failing tests** in `motion_tests.rs`, in the style of the existing weight tests:
  - `a_weight_key_and_a_presence_key_are_different_types`: `Motion::default()`, sample a `MotionKey::Slot` through `sample_all` and a `CellKey` through `sample_weights` in one frame. `keys()` of the presence store holds one key, and `Weights::keys()` holds one.
  - `forget_weights_drops_every_weight_and_no_presence`: after both are sampled, `forget_weights()` leaves the slot key and empties the weights.
  - `a_ghost_remembers_its_siblings_without_a_type_cast`: remember `Siblings` for a `CellKey`, let the key leave, and `ghosts(depth)` returns a ghost whose `siblings` equal what was remembered.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion`. Expected: FAIL to compile, `CellKey` and `Weights` do not exist.
- [ ] **Step 3: Implement** the interfaces above. Move the weight code of `Motion` (`sample_values`, `ghosts`, `value`, the weight fields of `Entry`) to `weights.rs` without changing its rules: the seed rule, the `standing` set, the decay on the frame stage, `born` order for ghosts. Each store keeps its own birth counter. The two orders are never compared.
- [ ] **Step 4: Migrate the callers**: `weight_specs`, `render_node`, `render_node_cell`, `render_split`, `ghosts_among`, and the 29 uses in `motion_tests.rs`. The compiler lists them. No assertion changes.
- [ ] **Step 5: Run** `cargo test -p kimun-gui`. Expected: all tests pass, the count is the old count plus 3.
- [ ] **Step 6: Mutation check.** In `weights.rs`, make `forget_all` do nothing. Run `cargo test -p kimun-gui -- applying_a_preset forget_weights`. Expected: the preset test and the new test FAIL. Restore it and run them again. Expected: they pass.
- [ ] **Step 7: Check the boundary** with the grep of Global Constraints. Expected: no output.

---

### Task 2: Per-child motion data in `Split`

**Files:**
- Modify: `gui/src/workspace/tree_view.rs`
- Test: `gui/src/workspace/motion_cells_tests.rs`

**Interfaces:**
- Consumes: Task 1's `CellKey`.
- Produces, in `tree_view.rs`:
  - `struct SplitChild<'a, C> { weight: f64, min: f64, child: &'a C, cell: Option<CellMotion>, ghost_before: f64 }`.
  - `struct CellMotion { key: CellKey, leaf: bool, fin: f64 }`. It holds the weight key of the child, whether the child is one leaf, and its size along the split after every motion ends. The editor's groups have no `CellMotion`.
  - `Split<'a, C> { axis, size, children: Vec<SplitChild<'a, C>>, ghost_after: f64, line }`. The fields `finals`, `ids` and `ghosts` are gone. `ghost_before` is the px of the ghosts that stood before the child, added up. `ghost_after` is the same for the end of the split.
  - `ghosts_among` returns `Vec<(usize, f64, Axis)>` as today. A new private function `Split::place_ghosts(&mut self, placed: Vec<(usize, f64)>)` adds each px to `ghost_before` of the child at that index. When the index is the child count, it adds to `ghost_after`.
  - The render callback of `render_split` is `FnMut(&'a C, CellPx, &mut Context<Self>) -> Option<AnyElement>` with `struct CellPx { size: (f64, f64), fin: (f64, f64) }`. The group caller reads `cell.size` and ignores `fin`.
- `render_split` draws one spacer per non-zero `ghost_before` before the child, and one for `ghost_after` at the end. The parallel spacer in the divider-handle layer stays.

- [ ] **Step 1: Write the failing test** in `motion_cells_tests.rs`: `two_ghosts_in_one_gap_hold_the_room_of_both`. Four columns FILES, FIND, LINKS and the editor. Close FIND and LINKS in one frame. On that frame the editor width differs from its old width by less than 1 px. At 400 ms the editor is wider by about the room of both slots. Expected before the refactor: this test passes, because two spacers hold the same room. Mark it a characterization test in the ledger. It guards the merge of adjacent spacers.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_cells`. Expected: the new test passes (characterization).
- [ ] **Step 3: Implement** the interfaces above. In `render_node_cell`, build each `SplitChild` with its `CellMotion`. In `render_node`, build the one-child virtual split. Update `render_split`. The editor-group caller passes `cell: None` and `ghost_before: 0.0`.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass. The ghost tests, the keyboard resize tests and the group tests keep their assertions.
- [ ] **Step 5: Mutation check.** In `render_split`, draw `ghost_after` before the last child instead of after it. Run `cargo test -p kimun-gui -- closing_a_slot closing_a_stacked closing_one_of_two`. Expected: at least one FAILS. Restore it and run them again. Expected: they pass.

---

### Task 3: One `framed` method for the four frames

**Files:**
- Modify: `gui/src/workspace/motion_box.rs`, `gui/src/workspace.rs` (`render_rail`), `gui/src/workspace/tab_strip.rs` (`render_tab_strip`, `render_tab`), `gui/src/workspace/tree_view.rs` (`render_slot`)
- Test: `gui/src/workspace/motion_box.rs`

**Interfaces:**
- Produces, in `motion_box.rs`:
  - `pub(super) enum Clip { Always, WhileMoving(bool) }`.
  - `MotionBox::framed(self, clip: Clip, anchor_end: bool) -> Self`. It sets `relative()` and `flex()`. It adds `overflow_hidden()` when the clip says so. It adds `justify_end()` when `anchor_end` is true. `Clip::Always` clips at all times. `Clip::WhileMoving(moving)` clips only while `moving`.
  - `clipped_while` stays for the strip and the tab, which size themselves inside the clip. The module doc names the two conventions in one place: `Always` for a frame that sizes itself (rail, slot), `WhileMoving` for a frame that is its content at rest (strip, tab).
- Built as: `framed(clip, anchor_end, size)` takes a sizing closure, and `clipped_while` is gone, because every frame clips and sizes by the same rule. A slot passes an identity closure: its cell sizes it.
- The rail uses `framed(Clip::Always, rail is Right or Bottom)`. The slot uses `framed(Clip::Always, slot side is Right)`. The strip and the tab use `framed(Clip::WhileMoving(moving), false)` and keep their own `clipped_while` for the size.

- [ ] **Step 1: Write the failing test** in `motion_box.rs`: `framed_clips_only_as_the_clip_says`. Render a `div()` with `framed(Clip::Always, false)` and one with `framed(Clip::WhileMoving(false), false)`, each with a child wider than the parent. Make sure that the first one clips the child's hit area and the second does not. Use the probe and `TestWindowExt` of the existing test in that file.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_box`. Expected: FAIL, `Clip` and `framed` do not exist.
- [ ] **Step 3: Implement** `Clip` and `framed`, and replace the repeated `.relative().flex().overflow_hidden().when(.., justify_end)` chains of the four frames. Keep each frame's own sizing and ids as they are.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass, including the click tests of the leaving rail, strip, label and slot, and `a_resting_rail_fills_its_frame_at_any_scale`.
- [ ] **Step 5: Judge the diff.** Run `git diff --stat -- gui/src/workspace.rs gui/src/workspace/tab_strip.rs gui/src/workspace/tree_view.rs gui/src/workspace/motion_box.rs`. If the four frames did not get shorter, report that to the user and revert this task: a helper that saves nothing is not worth a name.

---

### Task 4: The small items

**Files:**
- Modify: `gui/src/workspace/motion.rs`, `gui/src/workspace/motion/weights.rs`, `gui/src/workspace.rs`, `gui/src/workspace/tab_strip.rs`
- Create: `gui/src/workspace/motion_test_support.rs`
- Modify: `motion_tests.rs`, `motion_chrome_tests.rs`, `motion_cells_tests.rs`

**Interfaces:**
- `Workspace::rail_wanted(&self) -> bool` returns `!self.rail_hidden`. Three places use it: `motion_specs` for `present`, `render_rail` for `leaving` (as `!rail_wanted()`), and the line in `workspace.rs` that tests `!self.rail_hidden || frame > 0.0`.
- `weight_specs` builds `seed_from` only for a key the store does not hold: `weight_specs(&self, held: impl Fn(CellKey) -> bool)`. A held key gets an empty `seed_from`.
- `Weights::sample` builds the leaving list only when `snap` is false.
- `Motion::keys` and `Weights::keys` return `impl Iterator<Item = &Key>`, and `drawn_tabs` iterates without a copy.
- `motion_test_support.rs` holds the helpers that two or more of the three test files declare: opening a shell with motion on, toggling the left slot or the rail, the width of a slot, the rail and the strip, the stacked and the four-tab fixtures, and `the_model_changes_on_the_toggle_frame`. The three files import them. No test changes an assertion.

- [ ] **Step 1: Write the failing tests:**
  - `a_resting_frame_builds_no_seed_lists`: in `motion_tests.rs`, a `Motion` that holds every key of a three-cell layout. Call `weight_specs` with `held` always true. Every `seed_from` is empty.
  - `a_snapping_frame_scans_no_ghosts`: sample a removed cell on a frame with `divider_drag: true`. `ghosts(depth)` is empty and the call count of the leaving scan is 0. Count it with a `#[cfg(test)]` counter field on `Weights`.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion`. Expected: FAIL, the new signatures do not exist.
- [ ] **Step 3: Implement** the interfaces above, and move the shared test helpers.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 5: Gates and the ADR

**Files:**
- Modify: `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`, `CONTEXT.md`, `gui/src/workspace/motion.rs` (module doc)

- [ ] **Step 1: Run the seven gates** from the `ci-gates-before-push` memory, cold. Expected: all pass.
- [ ] **Step 2: Make sure that** `git diff --stat -- tui core` shows no change, and that the boundary grep of Global Constraints prints nothing.
- [ ] **Step 3: Amend ADR-0060 decision 10.** The store is two stores: presence keyed by `MotionKey`, weights keyed by `CellKey`. A split child carries its own motion data. `MotionBox` holds `framed`. Update the module doc of `motion.rs` and the five-step recipe to name `CellKey` and `Weights` where it named `MotionKey::Weight`.
- [ ] **Step 4: Run the app** with `cargo run -p kimun-gui`. Close a column, close a stacked slot, close two tabs at once, toggle the rail, toggle the sidebar. Report what looks different. Nothing should.
- [ ] **Step 5: Report** to the user that the refactors are green, name any task reverted, and name any finding left open.
