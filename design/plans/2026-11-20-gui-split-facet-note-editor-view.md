# GUI Split of facet.rs, note.rs and editor_view.rs Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Split three long GUI files into smaller cohesive modules and simplify them, with no change in behavior.

**Architecture:** Each file stays as the root of its module. It gains a sibling directory of child modules, the `facet.rs` plus `facet/` pattern that the crate already uses. Child modules hold extra `impl FacetView`, `impl Workspace` or `impl EditorView` blocks. The root re-exports every item that outside code names today, so outside paths stay the same. State moves into a new struct only at three real boundaries: the facet `Undo` stack, the facet open list `More`, and the editor read-only click state `ReadOnlyClicks`.

**Tech Stack:** Rust 2024, GPUI through `gpui-kit` 0.9.1, crate `kimun-gui`. The crate is a binary only, and its tests run in the bin target.

**Spec:** None. The owner brief is the spec of record. It says: split each file into cohesive parts, simplify, keep behavior, and keep the tests compiling with minimal churn.

## Global Constraints

- No behavior change. Every existing test passes. Only `use` paths in test files can change, and this plan needs no such change.
- No new dependency.
- Each new file stays under about 500 lines.
- Each new module starts with a module doc of 3 to 6 short plain lines. The doc says what the module owns and what it does not own.
- No public name that code outside `gui/src/workspace` uses changes.
- Outside paths keep working through re-exports. Examples: `crate::editor_view::Painted`, `crate::editor_view::frozen_clock`, `super::note::Closing`, `super::facet::CLEAR_ID`.
- The CLAUDE.md rules hold. No filesystem call moves.
- `.github/scripts/check-logic-layer.sh` scans only `tui/src/logic`. `.github/scripts/check-host-fs.py` scans `gui/src` for host filesystem calls, not for file locations. Neither script constrains this split.
- The owner commits himself. A step ends with a green gate, never with a commit.
- Plans stay outside `docs/`. This file lives in `plans/`.

## Review Focus

1. Facet tab stop order. `Stops` records stops in the order that `button` and `track` run during `render`. Tab, `j`/`k`, and the focus hand back after `Undo` all depend on that order. Tests in `facet_tests` and `facet_chrome_tests` pin it through `drawn_stop_ids` and `ringed`.
2. The facet `Picks cleared` offer. It shows only while three things hold: the timer task is alive, the undo stack is not empty, and there are no picks. A pick, an unpick or an undo hides it. Tests in `facet_undo_tests` pin it.
3. The facet open list that new text empties. `plan` closes it and stores the focus handle of its field in `stranded`. The next frame then gives the keyboard to the view. The moved code must still run at the end of `plan`, before `cx.notify()`. Tests in `facet_line_tests` pin it.
4. Note close order. The shared `warn_unsaveable` helper must build the text, then arm the discard, then flash. The caller sets `closing` and restarts ticks before the call. Tests in `note_tests`, `tab_strip_tests` and `split_tests` pin it.
5. Editor read-only clicks. `ReadOnlyClicks` and `feed_pointer` must keep each `settle_pointer` flag as it is today. At release, `settle` must still run before the `ReadOnlyFollow` emit. Tests in `ui_tests`, `follow_tests` and `facet_tests` pin it with `frozen_clock`.

## Rules for every task

These rules decide visibility and paths for a method that moves from a root file into a child module. Every task uses them.

- R1. A private `fn` of the root that moves to a child becomes `pub(super)` in the child. In a child, `pub(super)` covers the root module and all its children. That is the reach that private had before.
- R2. A `pub(super)` item of `workspace/facet.rs` or `workspace/note.rs` that moves to a child becomes `pub(in crate::workspace)`. The crate already uses this form in `workspace/motion/focus.rs`.
- R3. In `editor_view.rs` the parent is the crate root. There, a moved `pub(super)` item becomes `pub(crate)`.
- R4. `pub(crate)` and `pub` stay as they are.
- R5. A child sees the private fields of its parent. Struct fields stay private while only the root and its children use them.
- R6. A struct that moves into a child gets `pub(super)` fields for each field that a sibling reads.
- R7. Inside moved code, `super::x` now names a sibling. Rewrite such code paths as `crate::workspace::x`.
- R8. `cargo doc` documents private items for a binary, and CI runs it with `-D warnings`. So every intra-doc link must resolve from its new module. `[`Self::x`]` links keep working.
- R9. For a sibling module link, write `[`mod@super::line`]` in place of `[`mod@line`]`. For a constant that the new file does not import, link the full path, for example `[`kimun_core::note::GAP_SHOW_ALL_MAX`]`.
- R10. Move code verbatim first. Make a simplification only in the step that names it. Comments inside moved bodies move with them unchanged.
- R11. If a move leaves an item unused, delete that item in the same step. Clippy runs with `-D warnings`, so no dead code exists today.

## The gate

Run this after every step. All of it must pass before the next step.

```bash
cd the repository root
cargo fmt --all
cargo clippy -p kimun-gui --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p kimun-gui
cargo test -p kimun-gui FILTER
```

Replace `FILTER` with each filter that the step names. Expected: clippy and doc print no warning. Each test run ends with `test result: ok.` and `0 failed`.

At the end of each task, run the full gate set once, cold:

```bash
rtk proxy find gui/src -name '*.rs' -exec touch {} +
cargo fmt --all -- --check
python3 .github/scripts/check-host-fs.py
cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test -p kimun-gui
```

Expected: every command exits 0. The count of passed tests equals the baseline N from Task 0.

## Order and parallel work

- Task 0 runs first.
- Tasks 1, 2 and 3 change disjoint files and do not depend on each other.
- Run them in parallel only in separate git worktrees. In one tree, a broken state of one task stops the whole crate from compiling.
- In one working tree, run them in sequence: Task 1, then Task 2, then Task 3.
- Inside each task the steps are sequential.

---

### Task 0: Baseline

**Files:** none change.

- [ ] **Step 1: Record the test count**

Run: `cargo test -p kimun-gui 2>&1 | grep 'test result'`
Expected: one line `test result: ok. N passed, 0 failed`. Write down N. Every later full run must show the same N.

- [ ] **Step 2: Record the line counts**

Run: `wc -l gui/src/workspace/facet.rs gui/src/workspace/note.rs gui/src/editor_view.rs`
Expected: 1444, 1574 and 1758.

---

### Task 1: Split `gui/src/workspace/facet.rs`

**Responsibility map of facet.rs today**

| Lines | Cluster |
|---|---|
| 1-73 | Module doc |
| 75-114 | Imports, child modules, test re-exports |
| 116-252 | Element id constants and id builders |
| 254-283 | `FacetEvent` and `ListKind` |
| 285-305 | `More`, the open list state |
| 307-376 | Undo constants, hint texts, the `FacetView` struct |
| 380-506 | Construction, source, text, corner room |
| 508-554, 840-868, 1098-1102 | Test-only accessors |
| 556-629, 777-874 | Chunk plan, reveals, show more, row sizing |
| 631-659, 876-976, 1104-1106 | Open list behavior |
| 661-775 | Picks, clear, undo, summary |
| 978-1238 | Drawing parts |
| 1241-1270 | The `resize_check` canvas |
| 1272-1444 | `Focusable` and one `render` of 165 lines |

**New layout**

| File | Lines |
|---|---|
| `workspace/facet.rs` | about 330 |
| `workspace/facet/ids.rs` | about 140 |
| `workspace/facet/test_seams.rs` | about 110 |
| `workspace/facet/more.rs` | about 190 |
| `workspace/facet/undo.rs` | about 130 |
| `workspace/facet/chunks.rs` | about 240 |
| `workspace/facet/render.rs` | about 390 |

What each file holds:

```text
facet.rs        module doc, imports, mod lines, re-exports, FacetEvent, ListKind,
                hint texts, FacetView struct, new, build, source, single, picks,
                set_text, member_text, members_changed, set_source,
                set_corner_room, toggle, remove_last_pick, after_pick,
                empty_text, hint_shows, summary, follow, chunk_source
facet/ids.rs    every element id constant and id builder, kind_slug
facet/test_seams.rs   one #[cfg(test)] impl FacetView with every test accessor
facet/more.rs   More and the open list behavior
facet/undo.rs   Undo, UNDO_MAX, UNDO_SHOWN, clear, undo_clear, render_cleared
facet/chunks.rs select, plan, reveal, reveal_all, show_more, show_more_label,
                show_more_count, rows_of, rows_changed, painted, resize_check
facet/render.rs render_bar, button, render_summary, render_gap, render_crumbs,
                render_chunk, the new render helpers, muted_note,
                Focusable, Render
```

The children `collection.rs`, `keys.rs`, `line.rs` and `members.rs` stay as they are.

**Files:**
- Modify: `gui/src/workspace/facet.rs`
- Create: `gui/src/workspace/facet/ids.rs`, `test_seams.rs`, `more.rs`, `undo.rs`, `chunks.rs`, `render.rs`
- Test, unchanged: `gui/src/workspace/facet_tests.rs`, `facet_line_tests.rs`, `facet_undo_tests.rs`, `facet_chrome_tests.rs`, `collection_tests.rs`

**Interfaces:**
- Consumes: nothing from other tasks.
- Produces: every item below stays reachable at its old path `crate::workspace::facet::X`.

```text
facet.rs
  pub(crate) use self::ids::*          (a glob, so cfg(test) builders keep their cfg)
  field undo: Undo                     (replaces the fields undo and undo_shown)
  fn after_pick(&mut self, cx: &mut Context<Self>)

facet/more.rs
  pub(super) struct More
    pub(super) kind, input, order, highlight, scroll, reveal, up
    _events stays private
  pub(super) fn list_holds(&self, kind: ListKind) -> bool
  pub(super) fn list_drawable(&self, kind: ListKind) -> bool
  pub(super) fn list_open(&self, kind: ListKind) -> bool
  pub(crate) fn open_list(&mut self, kind: ListKind, window: &mut Window, cx: &mut Context<Self>)
  pub(crate) fn close_list(&mut self, window: &mut Window, cx: &mut Context<Self>)
  pub(super) fn list_changed(&mut self, kind: ListKind, open: bool, window: &mut Window, cx: &mut Context<Self>)
  pub(super) fn sort_list(&mut self, cx: &App)
  pub(in crate::workspace) fn toggle_row(&mut self, facet: Facet, window: &mut Window, cx: &mut Context<Self>)
  pub(super) fn close_list_if_gone(&mut self, cx: &mut Context<Self>)

facet/undo.rs
  #[derive(Default)] pub(super) struct Undo
    sets: Vec<Vec<Facet>>
    shown: Option<gpui_kit::Task<()>>
  pub(super) fn push(&mut self, picks: Vec<Facet>)
  pub(super) fn pop(&mut self) -> Option<Vec<Facet>>
  pub(super) fn sets(&self) -> &[Vec<Facet>]
  pub(super) fn offered(&self) -> bool
  pub(super) fn show(&mut self, task: gpui_kit::Task<()>)
  pub(super) fn hide(&mut self)
  FacetView:
  pub(super) fn clear(&mut self, cx: &mut Context<Self>)
  pub(in crate::workspace) fn undo_clear(&mut self, cx: &mut Context<Self>) -> bool
  pub(super) fn render_cleared(&self, t: &Theme, cx: &mut Context<Self>) -> Div

facet/chunks.rs
  pub(super) fn select(&mut self, cx: &mut Context<Self>)
  pub(super) fn plan(&mut self, cx: &mut Context<Self>)
  pub(super) fn reveal(&mut self, g: usize, dir: Reveal, cx: &mut Context<Self>)
  pub(super) fn reveal_all(&mut self, g: usize, cx: &mut Context<Self>)
  pub(super) fn show_more(&mut self, cx: &mut Context<Self>)
  pub(crate) fn show_more_label(&self) -> Option<String>
  pub(super) fn show_more_count(&self) -> Option<String>
  pub(crate) fn rows_of(&self, i: usize, cx: &App) -> usize
  pub(super) fn rows_changed(&self, cx: &App) -> bool
  pub(super) fn painted(&mut self, cx: &App) -> bool
  pub(super) fn resize_check(view: WeakEntity<FacetView>) -> impl IntoElement

facet/render.rs
  pub(super) fn render_bar, button, render_summary, render_gap, render_crumbs, render_chunk
  fn render_body(&mut self, line_height: f32, rem: f32, title_size: Pixels, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement>
  fn render_empty(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement
  fn render_hint(&self, t: &Theme) -> Option<Stateful<Div>>
  fn render_show_more(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div>
  fn settle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>)
  fn muted_note(id: impl Into<ElementId>, role: Role, text: SharedString, t: &Theme) -> Stateful<Div>
```

- [ ] **Step 1: Move the element ids to `facet/ids.rs`**

Move lines 116-252 into `facet/ids.rs`. That is `FACET_VIEW_ID` through `crumb_id`, with `kind_slug`. In `facet.rs`, add `mod ids` and `pub(crate) use self::ids::*`. In `ids.rs`, import `super::ListKind`, `Facet`, `FacetKind` and `SharedString`. The test-only builders now call `crate::workspace::facet_ui::pill_count` and its siblings (R7).

Rewrite these doc links (R9):

```text
[`line::LIST_CAP`]      ->  [`super::line::LIST_CAP`]
[`mod@members`]         ->  [`mod@super::members`]
[`mod@collection`]      ->  [`mod@super::collection`]
[`GAP_SHOW_ALL_MAX`]    ->  [`kimun_core::note::GAP_SHOW_ALL_MAX`]
```

Module doc: it owns the element ids that drawing and tests share. It draws nothing.

Run the gate with the filter `facet`.
Expected: green. No test file changes.

- [ ] **Step 2: Move the test accessors to `facet/test_seams.rs`**

In `facet.rs`, declare `#[cfg(test)] mod test_seams`. Move every `#[cfg(test)]` method of `FacetView` into one `impl FacetView` in that file. The list:

```text
text, chunks, more_input, list_results, list_row_pills, drawn_stop_ids,
ringed, undo_depth, undo_sets, sized_rows, chip_drawn_open,
chips_drawn_dimmed, plans_run, resize_asked, list_is_open
```

Remove the `#[cfg(test)]` attribute on each method, because the module carries it. Keep each name and keep `pub(crate)`. The test-only fields `plans_run`, `open_chip` and `dimmed_chips` stay on the struct.

Module doc: it owns read-only views into the facet view for tests. Only test builds compile it.

Run the gate with the filter `facet`, then with the filter `collection`.
Expected: green.

- [ ] **Step 3: Move the open list to `facet/more.rs`**

Move `More` (lines 285-305) and the methods `list_holds`, `list_drawable`, `open_list`, `close_list`, `list_changed`, `sort_list`, `toggle_row` and `list_open`. Use the visibilities in Interfaces.

Add `close_list_if_gone`. Its body is the tail of `plan` at lines 617-627: the `gone` check and the `stranded` store. In `plan`, replace that tail with one call to `self.close_list_if_gone(cx)`. Keep the call at the same place, before `cx.notify()`.

In the doc of `sort_list`, write `[`mod@super::line`]` (R9).

Module doc: it owns the open list state, and opening, closing and sorting the list. It does not draw the list. `line.rs` draws it.

Run the gate with the filter `facet`.
Expected: green.

- [ ] **Step 4: Make `Undo` a struct in `facet/undo.rs`**

Create `Undo` with the API in Interfaces. `push` appends the set. Then, while the length is over `UNDO_MAX`, it removes index 0. `offered` returns true while `shown` holds a task and the stack is not empty.

Move `UNDO_MAX`, `UNDO_SHOWN`, `clear`, `undo_clear` and `render_cleared` to `undo.rs`. `push_undo` becomes `Undo::push`. In the struct, the field `undo: Undo` replaces the fields `undo` and `undo_shown`. `build` sets it to `Undo::default()`.

Rewrite each use:

```text
self.undo_shown = None        ->  self.undo.hide()
   (in toggle, in undo_clear, and in the timer closure of clear,
    which keeps its cx.notify())
self.undo_shown = Some(task)   ->  self.undo.show(task)
render_summary condition      ->  self.undo.offered() && self.bar.picks().is_empty()
undo_depth                    ->  self.undo.sets().len()
undo_sets                     ->  self.undo.sets()
```

Module doc: it owns the stack of cleared pick sets and the timed `Undo` offer. It does not save to the session.

Run the gate with the filter `facet_undo`, then with the filter `facet`.
Expected: green.

- [ ] **Step 5: Share the tail of a pick change**

In `facet.rs`, add `after_pick`. It does five things in this order: it sets `hint_done` to true, calls `self.undo.hide()`, calls `self.end_refresh_report()`, calls `self.select(cx)`, and emits `FacetEvent::PicksChanged`.

Use `after_pick` as the tail of `toggle`. Use it as the tail of `undo_clear`, after `set_picks` and `prune`. `undo_clear` still returns true after the call. Keep `clear` as it is. It does not set `hint_done`, and it shows the offer.

Run the gate with the filter `facet`.
Expected: green.

- [ ] **Step 6: Move chunk planning and sizing to `facet/chunks.rs`**

Move the items that the layout lists for `chunks.rs`, with the free function `resize_check`.

Keep the subscribe closure in `plan` as it is. It calls `this.follow`, which stays in the root, and a child sees it. Do not group the chunk fields into a struct. The closure and `render` both write them.

Module doc: it owns which chunks show, the read-only editor of each chunk, and the extra frame after paint. It does not draw.

Run the gate with the filter `facet`, then with the filter `collection`.
Expected: green. The tests that read `plans_run`, `sized_rows` and `resize_asked` pass.

- [ ] **Step 7: Move drawing to `facet/render.rs` and split `render`**

Move `render_bar`, `button`, `render_summary`, `render_gap`, `render_crumbs`, `render_chunk`, `impl Focusable` and `impl Render`. Import the helpers as `crate::workspace::facet_ui::{chip, crumb as crumb_button, icon_chip, ring_room, text_button}`. Rewrite `[`mod@line`]` and `[`mod@members`]` as R9 says.

Then split `render` into the helpers in Interfaces. Each helper body is a block of the current `render`, moved without change:

```text
render_body       lines 1291-1312, with self.piece_items = pieces,
                  then it pushes render_empty while self.members.len() == 0
render_empty      lines 1314-1343
render_hint       lines 1345-1361
render_show_more  lines 1363-1381 and 1430-1440: button, then count, then row.
                  It returns None for no button.
settle_focus      lines 1382-1400: stops.end, focus_after, stranded
```

After the split, `render` keeps this exact order (Review Focus item 1):

```text
theme and sizes, sized_rows, stops.begin, render_bar, render_body,
render_hint, render_collection_line, render_show_more, settle_focus,
then the element tree
```

Add `muted_note` for three identical chains: the summary (`Role::Status`), `Picks cleared` (`Role::Status`) and the show more count (`Role::Label`). It builds this chain in this order:

```text
div().id(id).role(role).aria_label(text.clone()).text_xs()
     .text_color(theme::muted(t)).child(text).test_support()
```

Do not use it for the hint, the empty message or the gap count. Their chains differ.

Module doc: it owns how the facet view draws, and the order of its tab stops. It holds no state of its own.

Run the gate with the filter `facet`, then `collection`, then the full `cargo test -p kimun-gui`.
Expected: green and N passed.

- [ ] **Step 8: Trim duplicated module docs**

The root module doc repeats the row layout that `facet/line.rs` documents. It also repeats the key list that `facet/keys.rs` documents. Replace the sentences about rows 1 and 2 in "Layout" (lines 6-13) with one sentence that points to `[`mod@line`]`. Replace the "Keyboard" paragraph (lines 54-58) with one sentence that points to `[`mod@keys`]`. Change no other text.

Run: `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p kimun-gui`
Expected: no warning.

- [ ] **Step 9: Task gate**

Run the full gate set, cold.
Expected: all green and N passed. `wc -l gui/src/workspace/facet.rs gui/src/workspace/facet/*.rs` shows each file under 500.

---

### Task 2: Split `gui/src/workspace/note.rs`

**Responsibility map of note.rs today.** Almost all of it is `impl Workspace`.

| Lines | Cluster |
|---|---|
| 1-31 | Module doc |
| 52-158 | `DISCARD_WINDOW`, `NoteHost` and its queries |
| 160-220 | `Closing`, `EditorRevisions`, two free functions, `LeavingFor`, `NoteLeft` |
| 222-297 | Group access, `editors_revision`, `arm_discard` |
| 299-497 | Open entry points |
| 499-746 | The switch: flush, then read, then load |
| 748-897 | Leaving the note for another panel, emptying a group |
| 899-1043 | Autosave and the Save chord |
| 1045-1160 | Footer counts and git |
| 1162-1361 | Close guard, close and quit intent, `should_close` |
| 1363-1379, 1408-1424 | More group access |
| 1381-1573 | Ticks, `close_flush`, `close_flushed` |

**New layout**

| File | Lines |
|---|---|
| `workspace/note.rs` | about 330 |
| `workspace/note/open.rs` | about 210 |
| `workspace/note/switch.rs` | about 260 |
| `workspace/note/leave.rs` | about 180 |
| `workspace/note/save.rs` | about 150 |
| `workspace/note/footer.rs` | about 125 |
| `workspace/note/close.rs` | about 400 |

What each file holds:

```text
note.rs         module doc, DISCARD_WINDOW, NoteHost, Closing, EditorRevisions,
                flush_problem, rewritable, re-exports, and the group access
                methods: can_save, can_save_in, editor_dirty, editor_dirty_in,
                block_input_in, unsaveable_in, host_in, host_in_mut,
                note_name_in, restart_tick_in, restart_tick_unless_read_only_in,
                host_and_tx_in, active_host_and_tx, editor_and_host_in
note/open.rs    locate_note, open_note, open_note_in_new_tab, open_note_at,
                jump_in, open_note_in_split, may_open, open_note_in,
                open_note_with, open_note_in_with
note/switch.rs  switch, apply_flush, switch_flushed, switch_read, after_switch
note/leave.rs   LeavingFor, NoteLeft, leave_note, note_left, leaving_slot,
                release_note_in, forget_note_gone, empty_group
note/save.rs    autosave, autosave_tick, autosave_in, save_note, save_note_in,
                group_saving, autosave_completed
note/footer.rs  refresh_note_properties_in, refresh_note_counts, refresh_git,
                git_loaded, show_git_status, note_count_loaded
note/close.rs   editors_revision, arm_discard, warn_unsaveable, guard_close,
                request_close, set_close_intent, begin_close, request_quit,
                closes_app, finish_close, flush_layout, end_app, should_close,
                stop_ticks, restart_ticks, continue_close, close_flush,
                close_flushed
```

**Files:**
- Modify: `gui/src/workspace/note.rs`
- Create: `gui/src/workspace/note/open.rs`, `switch.rs`, `leave.rs`, `save.rs`, `footer.rs`, `close.rs`
- Test, unchanged: `gui/src/workspace/note_tests.rs`, `split_tests.rs`, `tab_strip_tests.rs`, `tabs_tests.rs`, `attachment_tests.rs`, `update_tests.rs`

**Interfaces:**
- Consumes: nothing from other tasks.
- Produces:

```text
note.rs
  keeps Closing, NoteHost, DISCARD_WINDOW, flush_problem at their paths
  pub(super) use self::leave::{LeavingFor, NoteLeft}
  NoteHost: fn drop_wanted(&mut self)
     sets wanted, wanted_emphasis and wanted_line to None
  pub(super) fn host_and_tx_in(&mut self, group: GroupId) -> Option<(&mut NoteHost, &AppTx)>
  pub(super) fn active_host_and_tx(&mut self) -> Option<(&mut NoteHost, &AppTx)>
     built on Self::active_in(&mut self.groups, &self.layout)
  pub(super) fn editor_and_host_in(&mut self, group: GroupId) -> Option<(&Entity<EditorView>, &mut NoteHost)>

note/leave.rs
  pub(in crate::workspace) enum LeavingFor
  pub(in crate::workspace) enum NoteLeft

note/close.rs
  pub(super) fn close_flush(&mut self, cx: &mut Context<Self>)
  pub(super) fn continue_close(&mut self, cx: &mut Context<Self>)
  fn warn_unsaveable(&mut self, group: GroupId, cx: &mut Context<Self>)
```

`AppTx` is `kimun_notes::logic::message::AppTx`. `Workspace::tx` holds it in an `Option`.

Every other moved method keeps its name. R1 to R4 set its visibility. Example: `switch`, `apply_flush`, `leave_note`, `release_note_in`, `forget_note_gone`, `empty_group` and `refresh_note_properties_in` are `pub(super)` today, and in a child they become `pub(in crate::workspace)`. The methods that stay in `note.rs` keep `pub(super)`.

- [ ] **Step 1: Move the open entry points to `note/open.rs`**

Move lines 299-497. Import `crate::workspace::Workspace` and `crate::workspace::session::QueuedOpen`.

Rewrite these paths (R7, R9):

```text
code  super::tab_strip::TAB_CLOSING  ->  crate::workspace::tab_strip::TAB_CLOSING
doc   [`super::facet_group`]         ->  [`crate::workspace::facet_group`]
doc   [`super::session`] (2 places)  ->  [`crate::workspace::session`]
```

`jump_in` reads private `NoteHost` fields. A child can do that.

Module doc: it owns where an open goes (a group, a new tab, a split, the queue during a restore). It does not read or flush. `switch.rs` does that.

Run the gate with the filter `note_tests`, then `split_tests`, then `tabs_tests`.
Expected: green.

- [ ] **Step 2: Move the switch to `note/switch.rs`**

Move `switch`, `apply_flush`, `switch_flushed`, `switch_read` and `after_switch`. `close_flush` and `continue_close` are still in the root, so the calls resolve.

Module doc: it owns one switch at a time. A switch flushes the open note, then reads and loads the wanted note. It does not choose the group.

Run the gate with the filter `note_tests`, then `split_tests`.
Expected: green.

- [ ] **Step 3: Move leaving to `note/leave.rs`**

Move the items that the layout lists for `leave.rs`. Add the re-export to `note.rs`. In `note_left`, the value `note` comes from `host.and_then(|h| h.note.clone()).unwrap_or_else(VaultPath::root)` today. Replace it with `self.note_name_in(group)`.

Module doc: it owns letting a note go for another panel, such as an attachment or a facet view, and emptying a group. It does not show that panel.

Run the gate with the filter `attachment`, then `facet`, then `collection`, then `note_tests`.
Expected: green.

- [ ] **Step 4: Move saving and the footer counts**

Move lines 899-1043 to `note/save.rs` and lines 1045-1160 to `note/footer.rs`. `refresh_note_properties_in` goes to `footer.rs`.

Module docs. `save.rs` owns background writes of a note: the tick, the Save chord and the report. It does not own the close flush. `footer.rs` owns the counts and the git state that the Footer shows. It does not draw them.

Run the gate with the filter `note_tests`, then `split_tests`, then `footer`.
Expected: green. `tick_checks` and `tick_writes` still count in `split_tests`.

- [ ] **Step 5: Move closing to `note/close.rs`**

Move the close items that the layout lists, except `warn_unsaveable`, which Step 6 adds. Rewrite `super::file_ops::run_all` as `crate::workspace::file_ops::run_all` (R7). Keep the `#[cfg(test)]` counters in `flush_layout` and `end_app`. Keep the task in `close_flush` detached.

Module doc: it owns closing the window and quitting. That means a flush of every group, a warning before a discard, and the end of the app or of the window only. It does not save during normal editing.

Run the gate with the filter `note_tests`, then `tab_strip`, then `update_tests`, then the full `cargo test -p kimun-gui`.
Expected: green and N passed.

- [ ] **Step 6: Share small repeated patterns**

Each change is local. A helper borrows all of `self`, but the old code borrowed one field. If the compiler rejects a site for that reason, keep that site as it was.

```text
NoteHost::drop_wanted   replaces the two triple resets in switch_flushed
host_and_tx_in          replaces the tuple match in refresh_note_properties_in
                        and restart_tick_in
active_host_and_tx      replaces the tuple match in refresh_note_counts,
                        refresh_git and show_git_status
                        (show_git_status clones the sender after the call)
editor_and_host_in      replaces the two let-else lines in switch, apply_flush,
                        both halves of switch_read, autosave_completed and
                        autosave_in
warn_unsaveable         holds three lines: build the text
                        "{unsaveable} Close again to discard them.",
                        call arm_discard, call flash_error
```

Do not use `editor_and_host_in` in `switch_flushed`. That method reads `self.closing` while `host` is alive. For `close_flush`, use it only for a version that compiles with no other change.

Call `warn_unsaveable` in `should_close`, and in the `Some(group)` arm of `close_flushed`. In that arm the call comes after the lines that set `closing` and restart the ticks.

Run the gate with the filter `note_tests`, then `split_tests`, then the full `cargo test -p kimun-gui`.
Expected: green and N passed.

- [ ] **Step 7: Task gate**

Run the full gate set, cold.
Expected: all green. `note.rs` and each `note/*.rs` file are under 500 lines.

---

### Task 3: Split `gui/src/editor_view.rs`

**Responsibility map of editor_view.rs today**

| Lines | Cluster |
|---|---|
| 1-42 | Module doc |
| 82-135 | `KEY_CONTEXT`, `init`, `AppCommand`, `EditorEvent` |
| 137-196 | `hand_at` above its type, then `CaretShape`, `ModeLine`, `Painted` |
| 198-255 | The click rule and `PressedTarget` |
| 257-425, 558-617 | The struct, constructors, channel, `set_vim`, `build` |
| 427-556 | Autocomplete popup glue |
| 619-644 | `settle` |
| 646-901 | Key paths, caret shape, faces, mode line |
| 903-1214 | Pointer input, read-only press, selection and copy |
| 1216-1365 | IME document and commit |
| 1367-1401 | `Focusable` and `Render` |
| 1403-1564 | `EntityInputHandler` |
| 1566-1611 | `word_at` and the UTF-16 helpers |
| 1613-1639 | The app-wide face cache |
| 1641-1758 | Unit tests |

**New layout**

| File | Lines |
|---|---|
| `editor_view.rs` | about 400 |
| `editor_view/painted.rs` | about 100 |
| `editor_view/faces.rs` | about 125 |
| `editor_view/popup.rs` | about 140 |
| `editor_view/keys.rs` | about 270 |
| `editor_view/pointer.rs` | about 250 |
| `editor_view/read_only.rs` | about 220 |
| `editor_view/ime.rs` | about 370 |

What each file holds:

```text
editor_view.rs  module doc, imports, mod lines, re-exports, KEY_CONTEXT, init,
                EditorEvent, the struct, new, new_read_only, new_read_only_on,
                read_only_with, set_text_read_only, on_channel, set_channel,
                set_vim, build, settle, reports_on, drain_own_channel,
                forget_frame, Focusable, Render
editor_view/painted.rs   CaretShape, ModeLine, Painted with hand_at,
                         caret_shape, mode_line
editor_view/faces.rs     editor_fonts, SHARED_FACES, FaceCache, shared_faces,
                         the two face cache tests
editor_view/popup.rs     set_suggestions, autocomplete_state, sync_autocomplete,
                         tidy_autocomplete, run_popup_command,
                         autocomplete_click, autocomplete_hover,
                         autocomplete_command, completes
editor_view/keys.rs      AppCommand, accepts_text, open_find, open_replace,
                         editor_key, key_ctx, find_command, apply_text_action,
                         app_command, find_key, on_key_down
editor_view/pointer.rs   DOUBLE_CLICK, ClickRun, frozen_clock, set_clock,
                         pointer_down, feed_pointer, follow_at_caret,
                         focus_bar_row, pointer_move, pointer_up, scroll_wheel,
                         the three click rule tests
editor_view/read_only.rs CLICK_SLOP, PressedTarget, ReadOnlyClicks,
                         read_only_press, moved_past_slop, on_pressed_target,
                         caret_on, select_word_at_caret,
                         drop_unreachable_selection, copy_selection, word_at,
                         the word_at test
editor_view/ime.rs       Document, document, commit, commit_to_bar,
                         EntityInputHandler, utf16_to_char, char_to_utf16,
                         the UTF-16 test
```

**Files:**
- Modify: `gui/src/editor_view.rs`
- Create: `gui/src/editor_view/painted.rs`, `faces.rs`, `popup.rs`, `keys.rs`, `pointer.rs`, `read_only.rs`, `ime.rs`
- Test, unchanged: `gui/src/ui_tests.rs`, `gui/src/autocomplete_tests.rs`, `gui/src/workspace/follow_tests.rs`, `gui/src/workspace/facet_tests.rs`

**Interfaces:**
- Consumes: nothing from other tasks.
- Produces, at the old paths through the root:

```text
editor_view.rs
  pub use self::painted::{CaretShape, ModeLine, Painted}
     (editor_element.rs and ui_tests.rs use them)
  #[cfg(test)] pub(crate) use self::pointer::frozen_clock
     (ui_tests.rs, follow_tests.rs and facet_tests.rs use it)
  fn drain_own_channel(cx: &mut Context<Self>) -> (AppTx, Task<()>)
  fn forget_frame(&mut self)
  field clicks_ro: ReadOnlyClicks
     (replaces the fields pressed_target and followed)

editor_view/keys.rs
  pub(super) fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>)
  fn open_replace(&mut self)

editor_view/pointer.rs
  pub(super) fn feed_pointer(&mut self, pointer: &PointerInput, settle: bool)

editor_view/read_only.rs
  #[derive(Debug, Default)] pub(super) struct ReadOnlyClicks
    pub(super) pressed: Option<PressedTarget>
    followed: Option<(u16, u16, Instant)>
  pub(super) fn reset(&mut self)
  pub(super) fn press_after_follow(&mut self, col: u16, row: u16, now: Instant) -> bool
  pub(super) fn followed_at(&mut self, col: u16, row: u16, at: Instant)
  EditorView:
  pub(super) fn read_only_press(&mut self, pointer: PointerInput, left: bool, window: &mut Window, cx: &mut Context<Self>)
```

`PointerInput` is the type that `crate::input::pointer_down` returns.

All `pub(crate)` methods keep their names and visibility. The list:

```text
pointer_down, pointer_move, pointer_up, scroll_wheel, editor_fonts,
caret_shape, mode_line, autocomplete_state, autocomplete_click,
autocomplete_hover, autocomplete_command, set_suggestions, editor_key,
key_ctx, find_command, apply_text_action, accepts_text, set_vim,
set_channel, and the test seams set_clock, completes, reports_on,
new_read_only_on
```

`DOUBLE_CLICK` has no user outside `editor_view` today. The root module doc links it as `[`pointer::DOUBLE_CLICK`]`. If the compiler reports an outside user, add `pub(crate) use self::pointer::DOUBLE_CLICK` to the root.

- [ ] **Step 1: Move the painted types and the faces**

Create `painted.rs` with `CaretShape`, `ModeLine` and `Painted`. Put `hand_at` next to `Painted`. Add an `impl EditorView` there with `caret_shape` and `mode_line`. Add the re-export to the root.

Create `faces.rs` with `editor_fonts`, `SHARED_FACES`, `FaceCache` and `shared_faces`. Add a `#[cfg(test)] mod tests` with `a_new_preferred_family_is_a_new_face_cache_key` and `editor_groups_share_one_face_cache`. These tests read the private field `fonts`, and a child can do that.

Module docs. `painted.rs` owns what the last frame drew, for the IME and for tests. It does not paint. `faces.rs` owns the choice of the editor face and the app-wide face cache. It does not load fonts.

Run the gate with the filter `editor_view`, then `ui_tests`.
Expected: green. The two face tests now run as `editor_view::faces::tests::...`.

- [ ] **Step 2: Move the popup glue and the keys**

Create `popup.rs` and `keys.rs` with the items in the layout. `on_key_down` becomes `pub(super)`, because `Render` in the root names it.

Add `open_replace`. It calls `self.editor.open_replace()`. For a true result, it sets `preedit` to `None`. Use it in `find_command` and in the `ReplaceInBuffer` arm of `app_command`.

Module docs. `popup.rs` owns how the editor feeds the autocomplete engine and runs its commands. It does not draw the popup. `keys.rs` owns where a key-down goes: the popup, an app command, the find bar or the editor. It does not own pointer input or IME text.

Run the gate with the filter `editor_view`, then `ui_tests`, then `autocomplete`.
Expected: green.

- [ ] **Step 3: Move the IME to `ime.rs`**

Move the items in the layout, with the test `utf16_offsets_round_trip_through_chars`. The doc on `Document` links `[`EditorView::document`]`. Import `EditorView` in `ime.rs` so that the link resolves.

Module doc: it owns the platform text input contract: preedit, commit, marked range and caret bounds. It does not handle key-downs.

Run the gate with the filter `editor_view`, then `ui_tests`.
Expected: green.

- [ ] **Step 4: Move pointer input, with the read-only press in its own file**

Create `pointer.rs` and `read_only.rs` with the items in the layout. The three click rule tests move with their `at` helper to `pointer.rs`. The test `a_word_is_a_run_of_one_kind_of_char` moves to `read_only.rs`.

In `pointer_down`, the read-only branch is the block `if self.read_only { ... return }` at lines 937-995. Move its body verbatim into `read_only_press`. In `pointer_down`, call `self.read_only_press(pointer, left, window, cx)` at the same place, then `return`.

In `pointer.rs`, import `BarFocus` once in place of the two full paths. When the old `editor_view::tests` module is empty, delete it.

Module docs. `pointer.rs` owns presses, drags, releases and wheel steps in an editor that edits, and the double-click rule. `read_only.rs` owns how read-only text answers the pointer: select, follow at release, copy. It does not own key input.

Run the gate with the filter `editor_view`, then `ui_tests`, then `follow_tests`, then `facet`.
Expected: green.

- [ ] **Step 5: Make `ReadOnlyClicks` a struct**

Add the struct from Interfaces. The field `clicks_ro: ReadOnlyClicks` replaces the fields `pressed_target` and `followed`. `build` sets it to `ReadOnlyClicks::default()`.

`press_after_follow` returns true for a press on the cell of `followed` within `DOUBLE_CLICK` of `followed`. For a true result it sets `followed` to `(col, row, now)`. For a false result it sets `followed` to `None`. This is the logic of lines 949-953.

Rewrite the uses:

```text
set_text_read_only: the two resets       ->  self.clicks_ro.reset()
read_only_press: self.pressed_target = None
                                         ->  self.clicks_ro.pressed = None
read_only_press: lines 949-953           ->  let after_follow =
                     self.clicks_ro.press_after_follow(pointer.col, pointer.row, now)
read_only_press: self.followed = Some((pointer.col, pointer.row, now))
                                         ->  self.clicks_ro.followed_at(pointer.col, pointer.row, now)
pointer_move, pointer_up, on_pressed_target: self.pressed_target
                                         ->  self.clicks_ro.pressed
pointer_up: self.followed = Some((pressed.col, pressed.row, pressed.at))
                                         ->  self.clicks_ro.followed_at(pressed.col, pressed.row, pressed.at)
```

Run the gate with the filter `ui_tests`, then `follow_tests`, then `facet`.
Expected: green.

- [ ] **Step 6: Share small repeated patterns**

`drain_own_channel` builds the unbounded channel. It spawns the task that drops each message and notifies, and that stops after a failed update. Use it in `new` (test only) and in `new_read_only`. Keep the comments of `new` on the helper.

`forget_frame` sets `ac_revision` to the content revision of the editor. It sets `preedit` and `painted` to `None` and `row_cache` to its default. Use it in `set_text_read_only` after `set_text`. Use it in `set_vim` after the engine closes.

`feed_pointer` calls `handle_pointer` with `self.tx`, then `settle_pointer(settle)`. Use it at each of the six pairs. Pass the flag that each site passes today:

```text
true    the two sites in read_only_press, and the primary press
left    the plain press at the end of pointer_down
false   pointer_move and pointer_up
```

`scroll_wheel` calls `handle_pointer` for each step and then `settle_pointer(false)` once. Keep it as it is.

Run the gate with the filter `editor_view`, then `ui_tests`, then `follow_tests`, then `facet`, then the full `cargo test -p kimun-gui`.
Expected: green and N passed.

- [ ] **Step 7: Task gate**

Run the full gate set, cold.
Expected: all green. `editor_view.rs` and each `editor_view/*.rs` file are under 500 lines.

---

## Risks to watch

- Visibility shift (R1 to R3). A method that moves into a child with a bare `fn` is no longer visible to its siblings. The compiler reports it. Raise it to `pub(super)`. Use `pub(crate)` only for a caller outside the module.
- `super::` in moved code (R7). In `note/close.rs` and `note/open.rs`, a bare `super::file_ops` or `super::tab_strip` fails to compile. In a doc comment it fails only the doc gate. Run the doc gate at every step.
- Borrowing. `editor_and_host_in` and the other helpers borrow all of `self`, but the old code borrowed one field. A site that reads another field while `host` is alive no longer compiles. Keep that site as it was. Task 2 Step 6 names `switch_flushed`.
- Closures that capture `this`. Three closures run later on the `FacetView` entity. The chunk editor subscription in `plan` calls `this.follow`. The filter subscription in `open_list` calls `this.sort_list` and writes `this.more`. The timer in `clear` calls `this.undo.hide()`. The method that each closure calls must be visible from the file that holds the closure.
- Test seams. These items are `#[cfg(test)]`: `Painted::hand_at`, `Painted::hand_areas`, `frozen_clock`, `set_clock`, `tick_checks`, `tick_writes`, `layout_flushes`, `quits`, `plans_run`, `open_chip` and `dimmed_chips`. The bench profile check at each task gate shows a test-only item that a normal path now names.
- Dead code. Clippy runs with `-D warnings` in CI, so no dead code exists today. After Task 1 Step 4, `push_undo` is gone. R11 covers any other item that a move leaves unused.
