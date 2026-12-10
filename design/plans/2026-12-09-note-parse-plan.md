# Note Parse Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The parse of the note leaves `EditorDisplay` for its own module, `NoteParse`. An update of the module answers with one `ParseChange`, and the display acts on that answer alone.

**Architecture:** A new module `tui/src/logic/editor/note_parse.rs` owns everything that a fresh parse of the text gives again. That is the parse state, the previous text, the generation and the damage flags. It is also every guard of the incremental parse and the install of a background parse. Last, it is `fence_ranges`, the front matter rows and the `Footnotes` model. `EditorDisplay` holds one `NoteParse` and forwards the edit reports to it. The display turns each `ParseChange` into stamp moves, table work and candidates for the row-look store. The move is in three code slices: the parse core first, then the parts that a fresh parse also gives, then the one answer.

**Tech Stack:** Rust, the `kimun-notes` crate (`tui/`), proptest, criterion benches.

**Spec:** `design/adr/0079-the-note-parse-is-its-own-module-and-answers-with-one-parse-change.md`. The glossary entry is "Parse change" in `CONTEXT.md`.

## Global Constraints

- The decisions 1 to 6 of ADR 0079 are decided. Do not change them.
- The move changes nothing that the user sees. If a visible change makes the editor faster, easier to use or more correct, it is allowed. No other visible change is allowed. Each allowed change must be named in an amendment to ADR 0079, covered by a test, and reported at its commit point. No such change is planned.
- Out of scope: a fix of the three parser limits and the removal of `widen_to_safe`. Also out of scope: every display part that ADR 0079 decision 3 names, and candidate 5 of the render review.
- The process-wide widener metrics (`widener_metrics.rs`) stay as they are.
- The oracle (`display/oracle.rs`) and the mixed fuzz stay green after every task, with the same `KNOWN_SHARED_FAILURES` list.
- Speed gate: every gated bench in `tui/benches/editor_parse.rs` stays within 5% of the baseline at aadda5c9. The work is mostly a move, so a larger drift points to a mistake.
- No test is lost. A test moves, splits or changes its name, and the closing notes list each one.
- `EditorDisplay` keeps its public methods `note_damage`, `note_bulk_edit`, `note_swapped_snapshot`, `take_pending_full_parse` and `install_full_parse`, with their signatures. They forward to `NoteParse`. So the editor, the session, `jobs.rs`, the benches and the desktop app do not change.
- Branch `note-parse` from `tables` at aadda5c9, in the worktree `.claude/worktrees/note-parse`. Use your own cargo target dir outside `/tmp`, for example `CARGO_TARGET_DIR=$HOME/.cache/kimun-note-parse-target`. Do not share it with another checkout.
- Run clippy and the tests through `rtk proxy`. Use `--lib` for the TUI tests and `--bin kimun-gui` for the desktop tests.
- The user makes every commit. The developer stops at each commit point and reports.

## Review Focus

1. A background parse lands, and a keystroke follows before the next update. That update must answer `All` with the edit of the keystroke, so the stamps follow the edit and every row is a candidate. Task 4 tests it.
2. A stale background parse (the text moved on) must change nothing: `install_full_parse` returns `false`, and the next update asks for no rebuild. Task 2 tests the module, and Task 4 tests the display.
3. A replace preview swaps in after an edit report. `note_swapped_snapshot` drops the report, so the next update finds the changed rows with the diff. Task 2 tests it.
4. A front matter fence typed or broken in an edit that the splice can take. The answer is `All`, and it keeps the edit and the line delta, so the stamps still follow their rows. Task 3 tests it.
5. A bulk edit on a placeholder parse. The bulk flag clears on that update, so the next keystroke uses the cursor row again. Task 2 tests it.

## File structure

- Create `tui/src/logic/editor/note_parse.rs`: `NoteParse`, `ParseChange`, `FrontmatterRows`, `SplicePath`, `LARGE_BUFFER_THRESHOLD`, and the private `ParseState`.
- Create `tui/src/logic/editor/note_parse/tests.rs`: the parse tests, with no display.
- Create `tui/src/logic/editor/note_parse/soak.rs`: the soak generators and the parse soak.
- Modify `tui/src/logic/editor/mod.rs`: `pub mod note_parse;`.
- Modify `tui/src/logic/editor/display.rs`: the parse code leaves. The display holds `parse: NoteParse`.
- Modify `display/row_looks.rs` (the threshold import), `display/oracle.rs`, `session.rs` (two tests) and `tui/tests/incremental_property.rs`. If a field name in `display/fuzz_tests.rs` changes, modify it too.
- Modify the docs: `parse_incremental.rs`, `markdown/parsed_buffer.rs`, `CONTEXT.md`.

## Interfaces (the state after Task 4)

```rust
// tui/src/logic/editor/note_parse.rs

/// Notes with this many rows or more get a placeholder parse on a full
/// parse, and a background parse. The row-look store imports it.
pub const LARGE_BUFFER_THRESHOLD: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplicePath { Strict, Heuristic }          // moved from display.rs

/// What an update of the note parse changed (ADR 0079).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseChange {
    /// The parse did not change.
    Nothing,
    /// Only the rows of `parsed` were parsed again. `edit` is the reported
    /// damage, or `None` when nobody reported it.
    Rows { parsed: Range<usize>, edit: Option<Range<usize>> },
    /// The whole parse changed. `edit` as above. `line_delta` is the change
    /// in the row count since the last update: 0 after an install.
    All { edit: Option<Range<usize>>, line_delta: isize },
}
impl ParseChange {
    pub fn edit(&self) -> Option<&Range<usize>>;
    pub fn line_delta(&self) -> isize;                // 0 for Nothing and Rows
}

/// The front matter block of the text: its rows and its property keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontmatterRows { pub lines: Range<usize>, pub keys: Vec<String> }

#[derive(Clone)]
pub struct NoteParse { /* private */ }
impl Default for NoteParse { /* same as new() */ }
impl NoteParse {
    pub fn new() -> Self;
    pub fn update(&mut self, text: &Text, generation: u64, cursor_row: usize) -> ParseChange;
    pub fn note_damage(&mut self, rows: Range<usize>, line_delta: isize);
    pub fn note_bulk_edit(&mut self);
    pub fn note_swapped_snapshot(&mut self);
    pub fn take_pending_full_parse(&mut self) -> Option<u64>;
    #[must_use]
    pub fn install_full_parse(&mut self, generation: u64, buf: ParsedBuffer) -> bool;
    pub fn buf(&self) -> &ParsedBuffer;
    pub fn is_placeholder(&self) -> bool;
    pub fn generation(&self) -> u64;                  // u64::MAX before the first update
    pub fn fence_ranges(&self) -> &[Range<usize>];
    pub fn frontmatter(&self) -> Option<&FrontmatterRows>;
    pub fn footnotes(&self) -> &Arc<Footnotes>;
    pub fn footnotes_revision(&self) -> Option<u64>;
    pub fn last_was_incremental(&self) -> bool;       // diagnostic
    pub fn last_splice_path(&self) -> Option<SplicePath>; // diagnostic
    #[cfg(test)] pub(crate) fn buf_mut(&mut self) -> &mut ParsedBuffer;
    #[cfg(test)] pub(crate) fn pending_damage(&self) -> Option<&Range<usize>>;
    #[cfg(test)] pub(crate) fn assert_matches_fresh(&self, context: &str);
}
```

- `edit` in every case holds only a report that fits the new text (`rows.end <= text.line_count()`), the filter that Gate 1 applies today.
- `cursor_row` is the row of the cursor that the display uses. It is `usize::MAX` for a display that reveals no caret row, as today. The bulk flag also turns it into `usize::MAX` inside the module.
- `assert_matches_fresh` compares the module with a fresh `NoteParse` that ran one `update` on the same text: the kinds, the lazy depths, the reset boundaries, the row count, each row (debug builds), `fence_ranges`, the front matter rows and the `Footnotes` model. It panics with `context` and the first difference.

---

### Task 1: Worktree and speed baseline

- [ ] **Step 1: Make the worktree and the branch**

```bash
git worktree add .claude/worktrees/note-parse -b note-parse aadda5c9
```

Expected: the worktree is on `note-parse` at aadda5c9. Set `CARGO_TARGET_DIR` as the Global Constraints say, in every later command.

- [ ] **Step 2: Take the speed baseline**

Before any code change, run:

```bash
cargo bench -p kimun-notes --bench editor_parse -- --save-baseline note-parse-base
```

Expected: criterion saves the baseline `note-parse-base`. Record every bench time.

- [ ] **Step 3: Record the tests**

```bash
rtk proxy cargo test -p kimun-notes --lib
rtk proxy cargo test -p kimun-notes --lib -- --list > .superpowers/note-parse-tests-before.txt
rtk proxy cargo test -p kimun-notes --test incremental_property -- --list >> .superpowers/note-parse-tests-before.txt
```

Expected: all pass. Record the pass count. The list is for the closing notes: Task 6 compares it with the list after the move.

There is no commit point in this task, because it changes no file of the repository.

### Task 2: The parse core moves (slice a)

`NoteParse` owns the parse state and answers with `ParseChange`. The display maps the answer into its own `TextChangeKind` for now. Fences, front matter, footnotes and the install rebuild stay in the display until Tasks 3 and 4. No behavior changes.

**Files:**
- Create: `note_parse.rs`, `note_parse/tests.rs`
- Modify: `mod.rs`, `display.rs`, `display/row_looks.rs`, `display/oracle.rs`, `session.rs`

**Interfaces:**
- Produces: the interface block above, without `fence_ranges`, `frontmatter`, `FrontmatterRows`, `footnotes` and `footnotes_revision`. In this task, `update` never answers `All` for a front matter move, and it has no install pending.
- These move from `display.rs` with their bodies:
  - `ParseState` with `buf`, `is_placeholder`, `buf_mut` and `splice_real`.
  - `SplicePath`, `verify_incremental_enabled`, `try_incremental_parse` and the debug full compare of Gate 1.
  - `note_damage`, `note_bulk_edit` and `note_swapped_snapshot`.
  - The parse half of `take_pending_full_parse` and `install_full_parse`.
- These fields move into `NoteParse`: `parse_state`, `last_seen_generation` (as `generation`), `reported_damage`, `bulk_edit_pending`, `last_parse_was_incremental`, `last_splice_path`. A new field `text: Text` holds the text of the last update. The guards and the diff read it in place of the display's `text_snapshot`.
- `LARGE_BUFFER_THRESHOLD` moves from `display/row_looks.rs` to `note_parse.rs`. The store imports it.
- `try_incremental_parse` takes `(&self, text: &Text, cursor_row: usize, reported: Option<Range<usize>>)`. It is `pub(crate)` in this task only, because six display tests call it. Task 5 makes it private.

- [ ] **Step 1: Write the failing module tests in `note_parse/tests.rs`**

Build each text with the helper of the display tests, `text_of(&lines)`, copied into the module tests.

```rust
#[test] fn the_first_update_answers_all()
// update(text, 1, 0) on a new NoteParse: ParseChange::All { edit: None, line_delta: 0 }
// for a one-row text (Text::new() has one row). generation() == 1.

#[test] fn the_same_generation_answers_nothing()
// A second update(text, 1, 0): ParseChange::Nothing, and buf() is the same parse.

#[test] fn a_keystroke_answers_the_rows_it_parsed_again()
// 30 plain rows, note_damage(10..11, 0), row 10 gets "x".
// Answer: Rows { parsed, edit: Some(10..11) } with parsed.contains(&10).
// last_was_incremental() is true.

#[test] fn a_new_row_answers_all_with_the_edit_and_the_delta()
// note_damage(4..6, 1), a row inserted at 5.
// Answer: All { edit: Some(4..6), line_delta: 1 }.

#[test] fn a_report_past_the_end_is_not_the_edit()
// note_damage(0..99, 0) on 3 rows: the answer has edit == None.

#[test] fn a_stale_install_returns_false_and_keeps_the_parse()
// LARGE_BUFFER_THRESHOLD + 5 rows at generation 1, then generation 2 with a changed row.
// install_full_parse(1, ParsedBuffer::parse(&text1)) == false, is_placeholder() is true.
// install_full_parse(2, ParsedBuffer::parse(&text2)) == true, is_placeholder() is false.

#[test] fn a_swapped_snapshot_drops_the_reported_damage()
// note_damage(2..3, 0), then note_swapped_snapshot(): pending_damage() is None.
// An update where row 7 changed answers Rows with parsed.contains(&7) and edit None.

#[test] fn a_bulk_edit_on_a_placeholder_does_not_outlive_its_update()
// LARGE_BUFFER_THRESHOLD + 5 rows: generation 1 is a placeholder.
// note_bulk_edit(), update generation 2, install generation 2.
// note_damage(500..501, 0), type at row 500, update generation 3 with cursor_row 500:
// the answer is Rows (the cursor hint works again).
```

- [ ] **Step 2: Run them and see them fail to compile**

Run: `rtk proxy cargo test -p kimun-notes --lib note_parse`
Expected: FAIL, `note_parse` does not exist.

- [ ] **Step 3: Move the parse core into `note_parse.rs`**

`update` runs the first half of Gate 1, in the same order:

1. On the same generation, return `Nothing`.
2. Take the damage. If the state is not a placeholder, try the splice.
3. Clear the bulk flag.
4. Splice. Or, at `LARGE_BUFFER_THRESHOLD` rows or more, install a placeholder. Or parse in full.
5. Run the debug full compare.
6. Set `self.text = text.clone()` and `self.generation = generation`. A splice answers `Rows`. Every other text change answers `All`, with `line_delta = text.line_count() - self.text.line_count()` taken before the text is replaced.

- [ ] **Step 4: Make the display read through `self.parse`**

Gate 1 keeps its `if generation != self.parse.generation()` guard and calls `self.parse.update(text, generation, cursor.0)`. It maps `Rows { parsed, .. }` to `TextChangeKind::Incremental(parsed)` and `All` to `TextChangeKind::Full`. `reported_for_layout` becomes `change.edit().cloned()`. The stamp move uses `change.edit()` and `change.line_delta()`. If the answer is not `Rows`, the display rebuilds `fence_ranges`. The rest of Gate 1 stays.

If `self.parse.install_full_parse(generation, buf)` is `false`, the display's `install_full_parse` returns early. Else it does what it does today. `set_footnote_source` reads `self.parse.generation()`.

Each test that reads a moved field reads it through `self.parse`, for example `v.parse.buf()`, `v.parse.is_placeholder()` and `v.parse.last_was_incremental()`. The test at about line 2642 reads `v.parse.pending_damage()`. The test at about line 4939 calls `v.note_damage(5..7, 0)` in place of the field write. The oracle reads `v.parse.buf()` and `v.parse.buf_mut()`. The two `session.rs` tests read `session.display.parse().buf().kinds`, through a new `#[cfg(test)] pub(crate) fn parse(&self) -> &NoteParse` on the display. Change no assert.

- [ ] **Step 5: Run the gates**

```bash
cargo fmt --all -- --check
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
rtk proxy cargo test -p kimun-notes --lib
KIMUN_FUZZ_SEEDS=100 rtk proxy cargo test -p kimun-notes --lib random_edits_on_a_mixed_note
rtk proxy cargo test -p kimun-notes --test incremental_property
```

Expected: all pass. The pass count is the baseline plus the 8 new tests.

- [ ] **Step 6: Commit point**

Suggested message: `refactor: the note parse owns the parse state`.

### Task 3: Fences, front matter rows and footnotes move (slice b)

Everything else that a fresh parse of the text gives moves into the module. A moved front matter block now answers `All` from the module. No behavior changes.

**Files:**
- Modify: `note_parse.rs`, `note_parse/tests.rs`, `display.rs`, `display/oracle.rs`

**Interfaces:**
- Consumes: Task 2.
- Produces: `fence_ranges`, `frontmatter`, `FrontmatterRows`, `footnotes` and `footnotes_revision` of the interface block.
- `FrontmatterBox::locate` moves as `FrontmatterRows::locate(text: &Text) -> Option<FrontmatterRows>`, with the same body.
- The display deletes `FrontmatterBox`. It keeps `FrontmatterRow` and the row lookup, as `fn frontmatter_row(&self, row: usize) -> Option<FrontmatterRow>` that reads `self.parse.frontmatter()`. It keeps the box width as a field `frontmatter_box_width: u16`. If the parse has no block, `refresh_frontmatter_box_width` sets it to 0.
- The display renames `rebuild_footnotes` to `restamp_footnotes(&mut self, text, changed: ChangedText) -> Vec<usize>`. It keeps the placeholder branch that clears the stamps, and then calls `stamp_footnote_numbers`. The model rebuild leaves it.

- [ ] **Step 1: Write the failing module tests**

```rust
#[test] fn a_fence_typed_in_a_spliced_edit_rebuilds_the_fence_ranges()
// A note with no fence, then a row that becomes a fence marker (a full parse):
// fence_ranges() equals fence_ranges_from_kinds of a fresh parse.

#[test] fn a_closed_front_matter_block_gives_its_rows_and_keys()
// ["---", "title: a", "tags: b", "---", "text"]:
// frontmatter() == Some(&FrontmatterRows { lines: 0..4, keys: ["title", "tags"] }).

#[test] fn a_front_matter_fence_broken_in_place_answers_all_with_the_edit()
// The same note, note_damage(3..4, 0), row 3 "---" becomes "--x".
// Answer: All { edit: Some(3..4), line_delta: 0 }. frontmatter() is None.

#[test] fn the_footnote_model_follows_each_update()
// ["a [^1] b", "", "[^1]: the note"], then row 0 becomes "a [^2] b".
// footnotes_revision() == Some(2), and footnotes() == a fresh NoteParse's model.

#[test] fn a_placeholder_has_no_footnote_model()
// LARGE_BUFFER_THRESHOLD + 5 rows with a marker: footnotes_revision() is None
// until install_full_parse, then Some(generation).
```

- [ ] **Step 2: Run them and see them fail to compile**

Run: `rtk proxy cargo test -p kimun-notes --lib note_parse`
Expected: FAIL, `frontmatter` and `footnotes` do not exist on `NoteParse`.

- [ ] **Step 3: Move the three parts into `update` and `install_full_parse`**

`update` adds the steps after the debug compare, in today's order. It rebuilds `fence_ranges` after a full parse only. It locates the front matter rows. If the `lines` of the block changed, the answer becomes `All`. That answer keeps the same `edit` and the `line_delta` of the text. It rebuilds the `Footnotes` model with the front matter rows, or clears it on a placeholder. `install_full_parse` rebuilds `fence_ranges` and the model from its own `text`.

- [ ] **Step 4: Make the display read the parts through `self.parse`**

`is_in_code_block`, `is_force_raw`, `LookInputs`, the frame, the front matter readers, `footnote_defined`, `footnotes`, `footnote_facts_at` and `footnote_facts` read through `self.parse`. Gate 1 drops its front matter upgrade, because the module answers `All` for it now. The oracle compares `v.parse.fence_ranges()`, `v.parse.frontmatter()`, `v.parse.footnotes()` and `v.parse.footnotes_revision()` with the fresh display's, and `frontmatter_box_width` on its own.

- [ ] **Step 5: Run the gates of Task 2, Step 5**

Expected: all pass. The pass count grows by the 5 new tests.

- [ ] **Step 6: Commit point**

Suggested message: `refactor: fences, front matter rows and footnotes move into the note parse`.

### Task 4: One parse change (slice c)

The install pending moves into the module. The display reads the answer alone and deletes its three signals.

**Files:**
- Modify: `note_parse.rs`, `note_parse/tests.rs`, `display.rs`

**Interfaces:**
- Consumes: Tasks 2 and 3.
- `NoteParse` gets a private `install_pending: bool`. If `install_full_parse` installs, it sets the flag. `update` takes the flag at the end. After an install, any answer becomes `All`, with the `edit` and the `line_delta` of that answer.
- The display deletes `TextChangeKind`, `last_text_change`, `full_rebuild_pending` and the public `last_parse_was_incremental`, `parsed_buffer_kinds` and `parsed_buffer_lines`. It adds `#[cfg(test)] last_parse_change: Option<ParseChange>`, set on every update, as `last_look_report` is.

- [ ] **Step 1: Write the failing tests**

In `note_parse/tests.rs`:

```rust
#[test] fn the_update_after_an_install_answers_all()
// Placeholder at generation 1, install_full_parse(1, ..) == true.
// update(text1, 1, 0) == All { edit: None, line_delta: 0 }.
// A second update(text1, 1, 0) == Nothing.

#[test] fn an_install_then_a_keystroke_answers_all_with_the_edit()
// Placeholder at generation 1, install(1), note_damage(500..501, 0), row 500 changed.
// update(text2, 2, 500) == All { edit: Some(500..501), line_delta: 0 }.
```

In the display tests:

```rust
#[test] fn a_stale_install_asks_for_no_rebuild()
// A table note over LARGE_BUFFER_THRESHOLD rows: a placeholder at generation 1,
// then a placeholder at generation 2. v.install_full_parse(1, ..), then an
// update at generation 2: v.last_parse_change == Some(ParseChange::Nothing).

#[test] fn an_install_then_a_keystroke_matches_a_fresh_view()
// The same note: oracle::settle at generation 1. Generation 2 inserts a row
// (note_damage(r..r + 2, 1)), which gives a placeholder. Install it with
// take_pending_full_parse and install_full_parse. Then a keystroke at
// generation 3 (note_damage(r..r + 1, 0)) and an update:
// v.last_parse_change is All { edit: Some(r..r + 1), line_delta: 0 }.
// Then oracle::settle and assert_fresh_view.
```

- [ ] **Step 2: Run them and see the module tests fail**

Run: `rtk proxy cargo test -p kimun-notes --lib note_parse`
Expected: FAIL, the update after an install answers `Nothing`.

- [ ] **Step 3: Move the pending flag and rewrite the display gates**

The display computes `let text_changed = generation != self.parse.generation();` and then calls `update` on every frame. If `text_changed` is true, the display does three things:

1. It moves the stamps with `change.edit()` and `change.line_delta()`.
2. It restamps the footnotes with `ChangedText::Only(parsed)` for `Rows` and `ChangedText::All` for `All`.
3. It stores `text_snapshot`. An install does its view work in `install_full_parse`, as today, so an update after an install does not restamp.

Every later read of `last_text_change` reads the answer: `All` for `Full`, `Rows { parsed, .. }` for `Incremental(parsed)`, and `Nothing` for `None`. That covers the tables, `need_layout`, the candidates, `stub_still_pending`, the code box and the front matter box width.

The display tests that read `last_text_change` read `v.last_parse_change`. The tests and `session.rs` read `parse()` in place of the deleted accessors.

One case changes its work but not its result. An install, then a keystroke before the next update, restamps every footnote row, where today it restamps only the spliced rows. The rows draw the same, because a restamp of an unchanged row gives the same stamp. Name it in the commit point report.

- [ ] **Step 4: Run the gates of Task 2, Step 5, and `rtk proxy cargo test -p kimun-notes --bench editor_parse --no-run`**

Expected: all pass, and the benches build. The pass count grows by the 4 new tests.

- [ ] **Step 5: Commit point**

Suggested message: `refactor: the display acts on one parse change`.

### Task 5: The tests follow the seam (slice d)

**Files:**
- Modify: `note_parse/tests.rs`, create `note_parse/soak.rs`, `display.rs`, `parse_incremental.rs`, `markdown/parsed_buffer.rs`, `tui/tests/incremental_property.rs`

**Interfaces:**
- Consumes: Task 4.
- `note_parse/soak.rs` holds `pub(crate) fn block()`, `pub(crate) fn edit(original: &str) -> Vec<String>` and `pub(crate) fn cases() -> u32`, moved from `display.rs` `widener_soak`. The display's view soak imports them.

- [ ] **Step 1: Move the parse-only display tests**

Rewrite each on `NoteParse` with `update` and `note_damage`, and keep its name and its asserts. `try_incremental_parse` becomes private.

- These 14 tests move into `note_parse/tests.rs`:

```text
reported_damage_agrees_with_the_diff_it_replaced
a_report_past_the_end_of_the_buffer_falls_back_to_the_diff
try_incremental_parse_falls_back_on_indented_code_flip
try_incremental_parse_falls_back_when_damaged_row_is_inside_lazy_block
try_incremental_parse_falls_back_on_html_block_flip
parsed_cache_populated_after_update
typing_single_char_in_long_buffer_uses_incremental_path
edit_while_placeholder_active_refuses_incremental_and_rearms
splice_real_on_placeholder_is_rejected
fence_toggle_triggers_full_rebuild_fallback
fence_toggle_on_large_buffer_defers_to_async_fallback
incremental_edit_reuses_fence_ranges_without_rescanning
try_incremental_parse_uses_heuristic_on_in_list_edit
try_incremental_parse_lazy_guard_still_bails_on_marker_removal
```
- `incremental_falls_back_when_fence_marker_modified` and `incremental_paste_large_block_falls_back` split. The parse asserts move into the module under the same names. The display keeps a test with the suffix `_matches_a_fresh_view` and only its `assert_fresh_view`.
- `code_block_detection_cursor_inside` and `code_block_detection_cursor_outside` test `fence_ranges_from_kinds` alone. They move into the tests of `parse_incremental.rs`.

- [ ] **Step 2: Split the soak**

`note_parse/soak.rs` gets `an_incremental_splice_agrees_with_a_fresh_parse`, ignored, with the same generators and the same edit. It drives a `NoteParse` and calls `assert_matches_fresh`. The display soak becomes `an_incremental_splice_agrees_with_a_fresh_view`, ignored, and keeps `assert_fresh_view`. The doc of each soak names the other. The doc that says "widen `kind_qualifies` in `try_incremental_parse`" names `note_parse.rs`.

- [ ] **Step 3: Drive `incremental_property.rs` through the module**

Each property builds the text with `snap_for(..).text`. It runs `NoteParse::update` for generation 1 and 2 with the clamped cursor row. Then it reads `last_was_incremental()` and `buf()`. The view, `Rect` and `test_rect` leave the file. The asserts stay.

- [ ] **Step 4: Add the parse limits as named ignored tests**

In `note_parse/tests.rs`, each test runs on `NoteParse` and ends with `assert_matches_fresh`:

```rust
#[test]
#[ignore = "known parse limit: a repeated footnote label"]
fn a_repeated_footnote_label_parses_as_a_full_parse_does()
// The rows of the display fuzz regression of the same name, with note_bulk_edit.

#[test]
#[ignore = "known parse limit: lazy depth below a new empty list item"]
fn an_empty_list_item_left_by_a_delete_sets_the_lazy_depth_below()
// ["--", "", "[^1]: th:e note"] -> ["-", "", "[^1]: th:e note"], note_damage(0..1, 0).

#[test]
#[ignore = "known parse limit: content_vis after a pasted repeated label"]
fn a_pasted_repeated_label_keeps_the_content_visibility_of_a_full_parse()
```

Run each with `--ignored` and make sure that the first two fail with `elem_index` and `lazy_depth`. No small case of the third exists yet. Find one with a scratch parse-level loop: paste a block that repeats a footnote label next to a table row, under `note_bulk_edit`, and stop at the first `content_vis` difference. Keep the loop out of the repository. If one hour of search finds no case, leave out the third test and report it at the commit point. The display fuzz regressions in `display/fuzz_tests.rs` stay.

- [ ] **Step 5: Fix the print-only test and the doc notes**

- `investigate_list_fence_indented_code_interaction` in `parse_incremental.rs` prints the kinds before and after a space typed into row 9, a blank row inside a fence. On 2026-12-09 both lists were equal. Rename it `a_space_in_a_blank_fence_row_changes_no_kind`, delete the prints, and assert `initial_pb.kinds == edited_pb.kinds`.
- The doc of `note_bulk_edit` sits above `clear_visual_goal` in `display.rs`. Move it onto `NoteParse::note_bulk_edit`. The display forward gets a one-line doc that points to it.
- In `parse_incremental.rs`, the doc of `expand_to_reset_boundary` says that it replaces `widen_to_safe`, which stays "for one release cycle before being deleted". The doc of `widen_to_safe` tells new call sites to use `expand_to_reset_boundary`. Replace both notes with the current fact: `widen_to_safe` is the fallback tier after the strict tier, and its removal is a later decision made with metrics (ADR 0079, decision 4).
- `parse_incremental.rs` names `EditorDisplay::note_bulk_edit` twice, and `markdown/parsed_buffer.rs` names `install_full_parse`. Point them to `NoteParse`.

- [ ] **Step 6: Run the gates**

```bash
cargo fmt --all -- --check
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
rtk proxy cargo test -p kimun-notes --lib
KIMUN_FUZZ_SEEDS=100 rtk proxy cargo test -p kimun-notes --lib random_edits_on_a_mixed_note
rtk proxy cargo test -p kimun-notes --test incremental_property
SOAK_CASES=2000 rtk proxy cargo test -p kimun-notes --lib an_incremental_splice_agrees -- --ignored
```

Expected: all pass. The soak filter runs both soaks.

- [ ] **Step 7: Commit point**

Suggested message: `test: the parse tests run on the note parse alone`.

### Task 6: Gates, speed and closing notes (slice e)

**Files:**
- Modify: `CONTEXT.md`, this plan (the section "Closing notes")

- [ ] **Step 1: Update the glossary**

The entry "Parse state" in `CONTEXT.md` says that the `ParseState` enum lives in the markdown editor view. Change it to say that `ParseState` is private to the module `NoteParse`. Change nothing else in the entry.

- [ ] **Step 2: Run the full gates**

```bash
cargo fmt --all -- --check
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
rtk proxy cargo test -p kimun-notes --lib
KIMUN_FUZZ_SEEDS=500 rtk proxy cargo test -p kimun-notes --lib random_edits_on_a_mixed_note
SOAK_CASES=2000 rtk proxy cargo test -p kimun-notes --lib an_incremental_splice_agrees -- --ignored
rtk proxy cargo test -p kimun-notes --test incremental_property
rtk proxy cargo test -p kimun-notes --test editor_render_snapshots
rtk proxy cargo test -p kimun-gui --bin kimun-gui
python3 .github/scripts/check-host-fs.py
```

Then run the logic-layer, design-records and agent-guidance jobs as `.github/workflows/check.yml` runs them.
Expected: all pass. If one desktop test fails, run the desktop suite again before you debug. A known flake fails one random test in about a third of full runs.

- [ ] **Step 3: Compare the tests and the speed**

Write the test list again, as Task 1, Step 3 did, into `.superpowers/note-parse-tests-after.txt`. Make sure that each name of the first list is in the second list. The closing notes name each test that moved, split or changed its name.

```bash
cargo bench -p kimun-notes --bench editor_parse -- --baseline note-parse-base
```

Expected: no gated bench is more than 5% slower. If one is, run it again on a quiet machine before you report it.

- [ ] **Step 4: Write the closing notes**

Fill the section below with these facts:

- The bench times against the baseline, and the machine load.
- Each test that moved, split or changed its name, and the test count before and after.
- Each function, field and type that went away from `display.rs`, and the new line count of its production part.
- The parse limit tests, and whether the third one has a case.
- Anything that ADR 0079 asks for and the code does not do.

- [ ] **Step 5: Commit point**

Suggested message: `docs: closing notes of the note parse`.

## Closing notes

Written on 2026-12-10, after Task 6. The branch `note-parse` starts at 5d81b2b0, the commit that adds this plan, one commit after aadda5c9. The two commits hold the same code.

### Speed

The speed gate passes: no bench in `tui/benches/editor_parse.rs` is more than 5% slower than the base.

- The base run and the branch run took place one after the other on 2026-12-10, on a quiet machine. The load average stayed between 1.8 and 2.4 on 24 cores.
- The base run used a copy of 5d81b2b0 with its own target folder. Its results are the criterion baseline `base-quiet`. The branch ran against that baseline.
- The baseline `note-parse-base` from Task 1 was not used. It gave 0.620 ms for `incremental_paragraph_insert_5000_lines` under a high load. The retake on the base gives 0.300 ms, and the branch gives 0.298 ms, with no change detected.
- Two benches are slower by a measurable amount: `keystroke_5000_rows/typing` by 3.6% (470 µs to 481 µs) and `wrap_5000_lines` by 3.1% (11.76 ms to 12.12 ms). Both are under the 5% limit. The move did not change the wrap code.
- Six benches are faster by 1.9% to 5.1%: `keystroke_800_rows/newline`, `compute_damage_range_backspace_5000_lines`, `frame_mixed_markdown_80x40`, `full_view_update_5000_lines_backspace`, `frame_table_80x40`, and `full_view_update_blockquotes_400_typing` (inside the noise limit). The move did not try to make them faster.
- The other 14 benches show no change, or a change inside criterion's noise limit.

### Tests

- Before the move, `kimun-notes --lib` listed 4890 tests, and `incremental_property` listed 6.
- After the move, `kimun-notes --lib` lists 4915 tests: 4900 pass and 15 are ignored. `incremental_property` still lists 6.
- The list after the move has 24 names that the list before it does not have. Most of them are new module tests. The others are the two view halves of the split tests, the view soak, the renamed test and the new limit test.
- Each name of the list before the move is in the list after it, except one renamed test.

Tests that moved, split or changed their name:

- Into `note_parse/tests.rs`, with their names and asserts: `reported_damage_agrees_with_the_diff_it_replaced`, `a_report_past_the_end_of_the_buffer_falls_back_to_the_diff`, `try_incremental_parse_falls_back_on_indented_code_flip`, `try_incremental_parse_falls_back_when_damaged_row_is_inside_lazy_block`, `try_incremental_parse_falls_back_on_html_block_flip`, `parsed_cache_populated_after_update`, `typing_single_char_in_long_buffer_uses_incremental_path`, `edit_while_placeholder_active_refuses_incremental_and_rearms`, `splice_real_on_placeholder_is_rejected` (in Task 2, because it builds the private `ParseState`), `fence_toggle_triggers_full_rebuild_fallback`, `fence_toggle_on_large_buffer_defers_to_async_fallback`, `incremental_edit_reuses_fence_ranges_without_rescanning`, `try_incremental_parse_uses_heuristic_on_in_list_edit` and `try_incremental_parse_lazy_guard_still_bails_on_marker_removal`.
- Split: `incremental_falls_back_when_fence_marker_modified` and `incremental_paste_large_block_falls_back` keep their names in the module. The display keeps `incremental_falls_back_when_fence_marker_modified_matches_a_fresh_view` and `incremental_paste_large_block_falls_back_matches_a_fresh_view`.
- Into the tests of `parse_incremental.rs`: `code_block_detection_cursor_inside` and `code_block_detection_cursor_outside`.
- Split soak: `an_incremental_splice_agrees_with_a_fresh_parse` in `note_parse/soak.rs`, and `an_incremental_splice_agrees_with_a_fresh_view` in the display.
- Renamed: `investigate_list_fence_indented_code_interaction` is now `a_space_in_a_blank_fence_row_changes_no_kind`, with an assert and no prints.
- `tui/tests/incremental_property.rs` drives `NoteParse` directly. This happened in Task 4, not in Task 5, because Task 4 deleted the display accessors that it read.
- Changed in Task 4: `a_bulk_edit_on_a_placeholder_does_not_outlive_its_update` runs the update that follows an install before it types. That update answers `All`, as `an_install_then_a_keystroke_answers_all_with_the_edit` requires. Its assert stays.

### What left `display.rs`

- Types: `ParseState`, `SplicePath`, `TextChangeKind` and `FrontmatterBox`.
- Functions: `verify_incremental_enabled`, `try_incremental_parse`, `FrontmatterBox::row`, `FrontmatterBox::locate` (now `FrontmatterRows::locate`), and the public `last_parse_was_incremental`, `parsed_buffer_kinds` and `parsed_buffer_lines`. `rebuild_footnotes` is now `restamp_footnotes`, with no model rebuild.
- Fields: `parse_state`, `last_seen_generation`, `reported_damage`, `bulk_edit_pending`, `last_parse_was_incremental`, `last_splice_path`, `last_text_change`, `full_rebuild_pending`, `fence_ranges`, `frontmatter`, `footnotes` and `footnotes_revision`.
- New in the display: the field `parse: NoteParse`, the field `frontmatter_box_width`, `fn frontmatter_row`, and the test-only `parse()` and `last_parse_change`.
- The production part of `display.rs`, before its first test module, went from 2607 to 1845 lines. The whole file went from 6716 to 5465 lines. `note_parse.rs` has 959 lines, and its tests and soak have 965.

### The parse limits

Three ignored tests in `note_parse/tests.rs` name the known limits. Each one fails as named when it runs with `--ignored`:

- `a_repeated_footnote_label_parses_as_a_full_parse_does`: `row 5 elem_index diverge`.
- `an_empty_list_item_left_by_a_delete_sets_the_lazy_depth_below`: `lazy_depth differs`.
- `a_link_reference_definition_changes_a_far_row_as_a_full_parse_does`: `row 0 content_vis diverge`.

The third test has a case, but not the name that Task 5 gives it. A scratch search over footnote and table rows found no `content_vis` case in about 480 000 notes. With link reference definitions in the pool, it found one after 13 notes. The smallest case is `["see [a]", "", "x"]` to `["see [a]", "", "[a]: /y"]`. The splice parses only the rows around row 2, so `see [a]` keeps its plain look. `content_vis` is the first field that the row compare checks, so the message is the same as that of the nine seeds of the view-stamps review. Those seeds were not tied to this case, because the review's fuzz variant was deleted. The search took 6 minutes of its hour.

### Follow-up: a range parse does not see definitions outside its window

Amended on 2026-12-10, after the review of this branch.

One cause explains the reference-link case and the repeated-footnote-label limit. A range parse reads only the rows of its window. A link reference definition or a footnote definition outside the window does not exist for it. The verify after a splice does not compare the damaged rows, so nothing bails.

- In the reference-link case, the definition is outside the window, so `see [a]` parses as plain text.
- In the repeated-label case, the full parse of row 5 is the same before and after the edit. The range parse near row 4 does not see the first `[^1]:` definition on row 2, so its row 5 differs from the full parse.

An edit of the definition row is not the only trigger. Typing on the row of the reference, or on another row of its paragraph, fails too. The reviewer's probe shows it: the text is `see [a] here`, then 60 paragraph rows, then `[a]: /y`. Typing on row 0 gives `row 0 content_vis diverge`. Typing on row 1, in the same paragraph, gives the same message.

- Likelihood: occasional, and common for a user who writes reference links. Any keystroke in a paragraph with such a link can trigger it.
- Impact: the reference keeps the wrong look, as plain text or as a link, until a full parse. A full parse comes with the next change in the row count, such as Enter. It is a wrong drawing for a while, and no text is lost.
- Cost: one file, `note_parse.rs`, and the tests. The size depends on the guard, which is not chosen yet.
- Verdict: fix, as a follow-up after this branch.

The follow-up is open, and its design is not decided yet. A guard on the damaged rows only, as the first version of these notes proposed, closes neither the probe nor the repeated-label limit. A trial on 2026-12-10 showed the second point: with that guard, `a_repeated_footnote_label_parses_as_a_full_parse_does` still failed with `row 5 elem_index diverge`.

### What ADR 0079 asks for and the code does not do

Nothing that the ADR decides is left out. Two points differ from the plan text:

- The first update of a one-row note now takes a full parse. Before, the guard "first parse, no snapshot to diff against" tested for an empty parse, but the start parse has one empty row, so the first update spliced. The parse was the same either way, so nothing visible changed.
- The display still keeps its own `text_snapshot` next to the module's copy of the text. Both are clones of one rope, so they cost no memory. The frame and the layout read the display's copy.

### Other notes

- The plan's front matter test breaks `---` into `--x`. The parse bails there for another reason, because `---` under text is a setext underline, so no test guarded the front matter upgrade. Task 3 added `a_front_matter_fence_typed_in_a_spliced_edit_answers_all_with_the_edit` in the module, which fails without the upgrade. It also added `a_front_matter_fence_typed_in_place_matches_a_fresh_view` in the display. That test passes without the upgrade too, because a `+++` block draws the same cells as box rows or as text.
- An install, then a keystroke before the next update: that update answers `All` with the edit. So it restamps every footnote row, where before it restamped only the spliced rows. The rows draw the same, because a restamp of an unchanged row gives the same stamp. `an_install_then_a_keystroke_matches_a_fresh_view` covers it.
- The test seam `NoteParse::fence_ranges_mut` exists for the oracle break test `a_wrong_fence_range_fails`, as `buf_mut` exists for the parse break tests.
