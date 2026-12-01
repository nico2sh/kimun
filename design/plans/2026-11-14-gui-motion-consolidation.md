# GUI Motion: Consolidation Before Slice Three

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One pattern for everything that opens and closes. A new widget in slice three adds a spec line and a snapshot type, and nothing else in the store.

**Architecture:** The store keeps a generic leaving snapshot per key, and `motion_frame` becomes a list of specs that one call samples, sweeps and prunes. A small trait holds the three pieces the rail, the strip, a label and a slot all repeat: the content fade, the clip while moving, and the leaving cover. The tab strip supplies its own labels, which removes the circular import.

**Tech Stack:** Rust, `gpui-kit` 0.9.1, the headless window tests of slices one and two.

**Spec:** `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`. This plan comes from the code review of slice two. The review found duplicated overlays, per-kind store fields, a sampling call repeated six times and a circular import. Read `gui/src/workspace/motion.rs`, `gui/src/motion.rs` and the use sites in `tree_view.rs`, `tab_strip.rs` and `workspace.rs` first.

## Global Constraints

- No behavior change. Nothing on screen differs, and no test of slices one or two changes its assertions. Test code that calls a store method this plan removes can change. It changes only to call the replacement.
- Nothing under `tui/src/logic` or `core` changes.
- Only `gui/src/workspace/motion.rs` names the kit's motion types.
- A leaving element is drawn without input, as before: no focus, no click, a cover over it.
- Speeds, timings and the snap list stay as they are.
- The user commits. Do not run `git commit`. End each task by reporting that its tests pass.
- Before the work is called done, run the seven gates in the `ci-gates-before-push` memory.

## Review Focus

- A closed tab's label still leaves over time and is dropped from the store once it is gone.
- A slot that leaves the layout tree is dropped from the store at once, so nothing leaks and nothing is drawn as a ghost.
- A snapshot of the wrong type under a key reads as `None`, and never panics.
- A new tab label still grows in only while the tab strip is at rest, as before.
- A tab closed while the strip is hidden or a zoom hides it draws no leaving label and does not panic.

---

## File Structure

- Modify `gui/src/workspace/motion.rs`: generic snapshots, `Spec`, `sample_all`, `Enter::AfterParent`, and the module guide for a new widget.
- Create `gui/src/workspace/motion_box.rs`: the `MotionBox` trait.
- Modify `tree_view.rs`, `tab_strip.rs` and `workspace.rs` in `gui/src/workspace`. In `workspace.rs` the changes are `render_rail` and the tab scroll flag. Also modify the motion tests that call a removed method.

---

### Task 1: A generic store and one sampling call

**Files:**
- Modify: `gui/src/workspace/motion.rs`, `gui/src/workspace/tree_view.rs`, `gui/src/workspace/tab_strip.rs`, `gui/src/workspace.rs`, `gui/src/workspace/motion_tests.rs`

**Interfaces:**
- Produces, in `gui/src/workspace/motion.rs`:
  - `pub(super) struct Spec { pub key: MotionKey, pub present: bool, pub speed: Speed, pub enter: Enter }`.
  - `Enter` gains `AfterParent(MotionKey)`. A key with no state starts from zero if the parent key's frame is 1. The parent was sampled earlier in the same call. Otherwise the key starts at rest. `FromZero` and `AtRest` stay.
  - `MotionKey::lingers(self) -> bool`: true for `Tab`. A lingering key that is not in a frame's specs is sampled toward false, at rest. It keeps the speed it last had. It is dropped once its frame is 0.
  - `Motion::sample_all(&mut self, specs: &[Spec], window: &mut Window, cx: &mut App)`: samples each spec in order and then sweeps the lingering keys. It then drops each key that is not in `specs` and either does not linger or has frame 0.
  - `Motion::remember<T: 'static>(&mut self, key: MotionKey, value: T)` and `Motion::recall<T: Clone + 'static>(&self, key: MotionKey) -> Option<T>`: one leaving snapshot per key, stored as `Box<dyn Any>`. A different type under the key reads as `None`.
  - `Motion::keys(&self) -> Vec<MotionKey>` and `Motion::forget(&mut self, drop: impl Fn(&MotionKey) -> bool)`.
  - `sample` keeps its signature and also handles `AfterParent`.
  - Removed: `remember(slot, ..)`, `last`, `remember_label`, `label`, `tabs`, `reset_slots`, `retain_slots`, `retain_tabs`.
- `SlotSnapshot { view: DrawerView, size: (f64, f64) }` is a private type in `tree_view.rs`. `LabelSnapshot { label: SharedString, at: usize }` is one in `tab_strip.rs`. The code that draws a thing remembers its snapshot: the slot in `render_node`, a label in `render_tab`.
- `replace_layout` calls `forget(|key| matches!(key, MotionKey::Slot(_)))`.
- `motion_frame` builds the `Vec<Spec>` in this order: rail, tab strip, each tab (`present` true, `Speed::Quick`, `Enter::AfterParent(TabStrip)`), each slot. It calls `frame_facts`, `begin_frame` and then `sample_all` once.

- [ ] **Step 1: Write the failing tests** in `motion_tests.rs`, with the `Rig` probe:
  - `a_snapshot_round_trips_by_type`: `remember(key, 7_u32)`, then `recall::<u32>(key) == Some(7)` and `recall::<String>(key) == None`.
  - `an_unspecified_lingering_key_leaves_and_is_dropped`: sample a `Tab` key present, then `sample_all` with no specs. After `wait(60)` its frame is between 0 and 1 and `keys()` still holds it. After `wait(300)` more it is gone from `keys()`.
  - `an_unspecified_slot_is_dropped_at_once`: the same for a `Slot` key, gone from `keys()` after one `sample_all`.
  - `after_parent_starts_from_zero_only_when_the_parent_rests`: with the `TabStrip` parent at rest (frame 1), a new `Tab` with `AfterParent(TabStrip)` starts at 0. With the parent at 0, it adopts its target.
  - `forget_drops_what_the_predicate_names`: after `forget` of the `Slot` kind, `keys()` holds no slot.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion`. Expected: FAIL, the new items do not exist.
- [ ] **Step 3: Implement** the interfaces above and migrate every caller. The existing slice-one and slice-two tests keep their assertions.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 2: The tab strip supplies its own labels

**Files:**
- Modify: `gui/src/workspace/tab_strip.rs`, `gui/src/workspace/motion.rs`, `gui/src/workspace.rs`
- Test: `gui/src/workspace/motion_chrome_tests.rs`

**Interfaces:**
- Consumes: Task 1's `remember` and `recall`.
- Produces:
  - `render_tab` remembers `LabelSnapshot { label, at }` for a live tab while it draws. `drawn_tabs` reads leaving labels with `recall::<LabelSnapshot>`. `motion_frame` no longer imports `tab_label`, and no longer computes labels.
  - The tab scroll flag (`scrolling` in the store, `needs_scroll`) moves to the workspace: `tab_scroll_moving: Cell<bool>` beside `tab_scroll`, with a private helper `needs_scroll(&self, moving: bool) -> bool` in `tab_strip.rs`. The store has no strip-specific state left.
  - `workspace/motion.rs` does not import `tab_strip`, and `tab_strip.rs` imports only `MotionKey`, `Presence` and the snapshot helpers from it.

- [ ] **Step 1: Write the failing tests** in `motion_chrome_tests.rs`:
  - `a_tab_closed_while_the_strip_is_hidden_draws_no_leaving_label`: with one tab and a zoom on the editor, open a tab and close it in the same frame. Make sure that no panic happens and no `tab-box` is drawn.
  - `a_closed_label_still_leaves_with_its_own_text`: close the middle of three tabs. At 40 ms the leaving box exists and its label text equals the closed tab's label from before the close.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_chrome`. Expected: the second test FAILS or passes for the wrong reason, because the text is not yet read from the snapshot. If it passes at once, mark it a characterization test in the ledger.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass, including the label scroll test of slice two.

---

### Task 3: One `MotionBox` for the repeated pieces

**Files:**
- Create: `gui/src/workspace/motion_box.rs`
- Modify: `gui/src/workspace.rs` (`render_rail`, `mod motion_box;`), `gui/src/workspace/tab_strip.rs` (`render_tab_strip`, `render_tab`), `gui/src/workspace/tree_view.rs` (`render_slot`)

**Interfaces:**
- Produces in `motion_box.rs`: `pub(super) trait MotionBox: Styled + ParentElement + FluentBuilder + Sized` with a blanket impl for every such type, and three provided methods:
  - `fn faded(self, content: f32) -> Self`: if `content < 1.0`, the result has `.opacity(content)`.
  - `fn clipped_while(self, moving: bool, size: impl FnOnce(Self) -> Self) -> Self`: if `moving`, the result has `overflow_hidden()` and then `size`.
  - `fn covered_while(self, leaving: bool) -> Self`: if `leaving`, the result is `relative()` and has a last child. That child is an absolute, full-size, `occlude()` div. This is the only place that builds the cover.
- The rail frame, the strip wrapper, the label box and the slot frame use these three methods, in place of their own copies. The slot frame keeps its own sizing (it is the flex cell). Focus handling stays where it is: only the rail and the slot drop `track_focus` while leaving, as before.

- [ ] **Step 1: Write the failing test.** In `motion_box.rs`, a `#[cfg(test)]` test with a headless window: `covered_while_adds_one_last_child_only_when_leaving`. Render one `div()` with `covered_while(false)` and one with `covered_while(true)`. Make sure that the second has one more child, laid over its parent. If the test needs a window, use the kit's `TestWindowExt` as the motion tests do.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_box`. Expected: FAIL, the trait does not exist.
- [ ] **Step 3: Implement** the trait and replace the four copies of the cover, and the copies of the fade and the clip.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.
- [ ] **Step 5: Mutation check.** In `motion_box.rs`, remove `.occlude()` from the cover. Run `cargo test -p kimun-gui -- a_leaving`. Expected: the leaving slot, rail and strip click tests all FAIL. Put `.occlude()` back and run them again. Expected: they pass.

---

### Task 4: The recipe, the gates and the ADR

**Files:**
- Modify: `gui/src/workspace/motion.rs` (module doc), `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`

- [ ] **Step 1: Write the recipe** as the module doc of `workspace/motion.rs`, in plain English, as five steps for a new animated widget. First, add a `MotionKey` variant. Second, add a `Spec` line in `motion_frame`. Third, read `presence` where the widget draws. Fourth, build it with `MotionBox`. Fifth, remember a snapshot type if the widget must be drawn after the model dropped it.
- [ ] **Step 2: Run the seven gates** from the `ci-gates-before-push` memory, with the cold clippy run. Expected: all pass.
- [ ] **Step 3: Make sure that** `git diff --stat -- tui core` shows no change.
- [ ] **Step 4: Amend ADR-0060 decision 10.** Record that the store is generic over a leaving snapshot. Record that a widget supplies a spec and a snapshot type. Record that the shared pieces live in `MotionBox`.
- [ ] **Step 5: Report** to the user that the consolidation is green, and name any finding of the review that this plan left open.
