# One footnote model per revision Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One footnote model per revision gives the drawn number, the red mark, the follow and the peek. So they always agree.

**Architecture:** The editor parse is the one rule for what is a footnote. The parse records each footnote span with its label key. A shared function in the logic layer gives those spans to a core builder, which makes the whole-note `Footnotes`. The display owns that model. After each change of its parse, it rebuilds the model. It reads the model for the stamps and the overlays. The editor reads it for the follow, the peek and the jumps. A facet chunk receives the model of its whole note and reports one "changed" signal.

**Tech Stack:** Rust, `kimun_core`, and `kimun-notes`, which is the `tui` crate with the shared logic layer. Also GPUI with gpui-kit, and criterion for the benchmark.

**Spec:** `design/specs/2026-12-07-footnotes-design.md`, with its amendment "one footnote model per revision" of 2026-12-07. ADR: `design/adr/0075-footnotes-render-in-the-editor-with-a-peek.md`, with its amendment of the same name. The superscript plan is `design/plans/2026-12-07-footnotes-plan.md`. This change is candidates 2 and 5 of the architecture review of 2026-12-07. That review is not in the repository.

## Global Constraints

- Work on the branch `footnotes`. Tasks 1 to 13 of the footnotes plan are on it, and 10 to 13 are not committed. The user makes every commit. No task commits.
- After each task, the developer hands off to the reviewer. The reviewer hands the result back to the leader.
- If the tests of a task pass and these gates are green, the task is done. Run clippy and the tests through `rtk proxy`, and read the tail of the output:
  - `cargo fmt --all -- --check` (run it again last)
  - `rtk proxy cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo check --profile bench --workspace --all-targets`
  - `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`
  - `python3 .github/scripts/check-host-fs.py`
  - `bash .github/scripts/check-logic-layer.sh`
  - `python3 .github/scripts/check-design-records.py`
  - Re-read `.github/workflows/check.yml` for any gate added since.
- Run the terminal tests with `rtk proxy cargo test -p kimun-notes --lib <filter>`. Run the desktop tests with `rtk proxy cargo test -p kimun-gui --bin kimun-gui <filter>`. Never `--lib` for the desktop crate. Run the core tests with `rtk proxy cargo test -p kimun_core <filter>`.
- Code in `tui/src/logic/` has no ratatui types and no GPUI types.
- The user decided on 2026-12-07 that the editor parse is the code rule. If the editor parse tags a marker or a definition, it counts. That is, it is not on a code block row and not in an inline code span. It is also not on the front matter rows that `kimun_core::note::scan::frontmatter_lines` gives. Core's `code_char_ranges` no longer decides anything about footnotes.
- Behavior for the user does not change, with two exceptions. A marker in an HTML block now follows and peeks, as it already draws. Also, a large note can wait for its first full parse. In that time, a follow on a marker does nothing, and the marker does not draw yet.
- Labels match by `footnote_label_key`, as before.

## Review Focus

- A follow or a peek right after an edit, before the display has run `update` for the new text. The model must not answer with the rows of the old text. Test in Task 4.
- A definition added or removed far from the markers. The red mark, the number, the follow and the peek all change in the same update. Test in Task 4.
- A marker in an HTML block. It draws as a footnote, and the follow and the peek work. Test in Task 3 and Task 4.
- A facet chunk whose note changes on disk while the facet view is open. The chunk numbers from the new text, not the old model. Test in Task 5.
- A large note on the async parse path. Nothing is red, numbered or followable until the full parse lands. Then all three work with no edit. Test in Task 4.

---

## File Structure

- `tui/benches/editor_parse.rs` (modify): the footnote benchmark.
- `core/src/note/footnotes.rs` (modify): the builder `Footnotes::from_spans`, the index made once, then the removal of `Footnotes::of`.
- `core/src/note/content_extractor.rs` (modify): `code_char_ranges` and `frontmatter_end_byte` go back to their old visibility.
- `tui/src/logic/editor/markdown/mod.rs`, `detect.rs`, `parsed_buffer.rs` (modify): each line records its footnote spans with keys.
- `tui/src/logic/editor/footnote.rs` (modify): `footnotes_from_parse`, `note_footnotes`, and `PeekContent::of` as the only peek builder.
- `tui/src/logic/editor/display.rs` (modify): the display owns the model and the override.
- `tui/src/logic/editor/editor.rs` (modify): the follow, the peek and the jumps read the display model.
- `gui/src/editor_view.rs`, `gui/src/workspace/facet.rs`, `gui/src/workspace/facet/chunks.rs`, `gui/src/workspace/facet/members.rs` (modify): the chunk receives its note model.

## Task 1: A baseline benchmark

Measure before the switch. This task changes no product code.

**Files:**
- Modify: `tui/benches/editor_parse.rs`

**Interfaces:**
- Produces: the bench `footnote_insert_5000_lines`.

- [ ] **Step 1: Write the bench**

Use `warmed_view` and the public `update` path, as `incremental_paragraph_insert_5000_lines` does, so the bench compiles before and after Task 4. The note has 5000 rows. Every tenth row holds a marker, `[^nK]` with K from 0 to 399. Every tenth row, at another offset, holds a definition `[^nK]: text`. One row in fifty is in a code fence. The bench types one character in a paragraph near the middle and runs one update.

- [ ] **Step 2: Run the bench and record the baseline**

Run: `cargo bench -p kimun-notes --bench editor_parse -- footnote_insert_5000_lines`. Then run `incremental_paragraph_insert_5000_lines` too. Write both medians to `.superpowers/footnote-model-bench.md`. That folder is the ignored scratch folder.

## Task 2: A core builder over found spans

**Files:**
- Modify: `core/src/note/footnotes.rs`, its export through `kimun_core::note::scan`
- Test: `core/src/note/footnotes.rs` tests

**Interfaces:**
- Consumes: `FootnoteSpan`, `FootnoteIndex`, `footnote_label_key`.
- Produces:
  - `pub fn Footnotes::from_spans(spans: impl IntoIterator<Item = (usize, FootnoteSpan, bool)>, line: impl Fn(usize) -> Option<String>) -> Footnotes`. Each item is a line number, a span, and whether the span is a definition. `line` gives the text of a line, for the continuation lines of a definition. Items come in document order.
  - `Footnotes` stores its `FootnoteIndex`, made once in the builder.
  - `pub fn Footnotes::index(&self) -> &FootnoteIndex`. It returned a value before. Update its callers.
  - `pub fn Footnotes::is_defined(&self, key: &str) -> bool`.
  - `Footnotes::number` reads the stored index.

Rules:
- The builder does no code or front matter test. The caller passes only the spans that count.
- `definition_from` takes its lines through `line`, with the continuation and blank-line rules it has now.
- `Footnotes::of` stays in this task. It calls `from_spans` with its own exclusion, so the old core tests keep passing. Task 5 removes it.

- [ ] **Step 1: Write the failing tests**
  - `from_spans_pairs_markers_and_definitions`. Two markers and one definition with a continuation line. `definition("a")` has the joined text and the right `text_start`. `first_marker("a")` is the first one.
  - `from_spans_numbers_in_document_order`. Keys `b`, `a`, `b` give `b` → 1 and `a` → 2.
  - `from_spans_skips_nothing_it_is_given`. A span on a line that `line` reports as inside a fence still counts, because the caller decides.
  - `number_and_is_defined_read_the_stored_index`. Equal to `index().numbers` and `index().defined`.
- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun_core footnotes`. Expected: compile errors.

- [ ] **Step 3: Implement `from_spans`, the stored index, `is_defined`, and `of` through `from_spans`**
- [ ] **Step 4: Run the tests and see them pass**

Run the core suite and the `--lib` suite. Expected: all pass. Then run the gates.

## Task 3: The parse records spans with keys

This task adds the one rule's builder to the logic layer. Nothing reads it yet.

**Files:**
- Modify: `tui/src/logic/editor/markdown/mod.rs`, `detect.rs`, `parsed_buffer.rs`, `tui/src/logic/editor/footnote.rs`
- Test: the tests of `detect.rs` and `footnote.rs`

**Interfaces:**
- Consumes: `Footnotes::from_spans` (Task 2).
- Produces:
  - `ParsedLine::footnote_spans(&self) -> &[(FootnoteSpan, bool)]`. Each pair is a span that `detect_footnotes` tagged and whether it is a definition, in start order. A field set in `detect_footnotes`, not compared by the incremental parse check.
  - `pub fn footnotes_from_parse(parsed: &ParsedBuffer, frontmatter: Option<Range<usize>>, line: impl Fn(usize) -> Option<String>) -> Footnotes` in `footnote.rs`. It skips the rows in `frontmatter`.
  - `pub fn note_footnotes(text: &str) -> Footnotes` in `footnote.rs`. It parses `text` with `ParsedBuffer`, takes the front matter rows from `frontmatter_lines`, and calls `footnotes_from_parse`. The facet view and the tests use it.

Rules:
- `detect_footnotes` keeps its `in_code` test. That test is now the code rule. Each time it pushes a footnote element, it records the span.
- The front matter rows come from `kimun_core::note::scan::frontmatter_lines`, as the display takes them now. That is the one front matter rule.

- [ ] **Step 1: Write the failing tests**

Move the rule tests of `Footnotes::of` from core to `footnote.rs`, on `note_footnotes`:
- `a_marker_in_a_code_span_or_block_does_not_count`
- `a_marker_in_the_front_matter_does_not_count`
- `a_one_word_definition_counts`. `"a [^woz]\n\n[^woz]: Wozniak"` defines `woz`.
- `labels_pair_in_any_case_and_spacing`
- `a_marker_in_an_html_block_counts`. `"<div>\n[^x]\n</div>\n\n[^x]: d"` has a marker and defines `x`. This is the rule change.
- `the_parse_records_each_tagged_span_with_its_key`. In `detect.rs`, `ParsedLine::parse("a [^Woz] b")` gives one marker span with key `woz`. `` "`[^x]`" `` gives none.
- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-notes --lib footnote`. Expected: compile errors.

- [ ] **Step 3: Implement the span field, `footnotes_from_parse` and `note_footnotes`**
- [ ] **Step 4: Run the tests and see them pass**

Run the whole `--lib` suite. Expected: all pass. Then run the gates.

## Task 4: The display owns the model, and the editor reads it

**Files:**
- Modify: `tui/src/logic/editor/display.rs`, `tui/src/logic/editor/editor.rs`, `tui/src/logic/editor/footnote.rs`, `gui/src/editor_view.rs`, `gui/src/workspace/facet/chunks.rs`, `gui/src/workspace/facet.rs`
- Test: `display.rs` tests, `editor.rs` tests, `footnote.rs` tests

**Interfaces:**
- Consumes: `footnotes_from_parse`, `note_footnotes`, `ParsedLine::footnote_spans` (Task 3).
- Produces:
  - `EditorDisplay::footnotes(&self, revision: NonZeroU64) -> Option<Arc<Footnotes>>`. The model built from this display's own parse. If the parse does not describe `revision`, or the parse is the placeholder, it is `None`.
  - `EditorDisplay::set_footnote_source(&mut self, source: Option<Arc<Footnotes>>) -> bool`. It replaces `set_footnote_index`. `Some` is the model of the whole note that a facet chunk comes from. If the drawn rows change, it returns true. If the source is the same `Arc` or equal, it returns false.
  - `EditorDisplay::footnote_facts(&self) -> &Footnotes`. If a source is set, it is the source. Else it is the own model. Numbers and definedness come from here.
  - `PeekContent::of(footnotes: &Footnotes, label: &str)` stays. `PeekContent::for_label` goes.

Rules:
- `rebuild_footnote_index` becomes `rebuild_footnotes`. It builds the own model with `footnotes_from_parse` from the parse and the text snapshot. It records the revision the parse was built from. Then it stamps the rows. `footnote_items` goes away. The stamps and `derive_content_overlays` read the keys from `footnote_spans` and the facts from `footnote_facts`.
- The fields `footnote_index` and `footnote_index_override` go away, and so does `footnote_index_overridden`.
- `editor.rs` drops its `footnotes` cache. `footnote_target_at` takes positions from the own model, and `defined` from `footnote_facts().is_defined`. `footnote_peek` uses `footnote_facts`. Both jumps use the own model. When `footnotes(content_revision())` is `None`, the follow finds no footnote target, and the peek and the jumps do nothing.
- In the desktop app, the editor wrapper `set_footnote_index` becomes `set_footnote_source` with the same type. On each sync, the facet builds each note's model once with `note_footnotes`. It hands an `Arc` to each chunk of the note. `facet.rs` uses `note_footnotes` for its peek and its jump line. Task 5 caches it per member.

- [ ] **Step 1: Write the failing tests**
  - `drawn_numbers_and_red_marks_agree_with_the_peek_and_the_follow`. Put it in `display.rs` or `editor.rs`. Use six texts: two labels with one broken, a label in two cases, and a one-word definition. Also a marker in a code span, one in an HTML block, and one in the front matter. For each row and each marker the frame draws: the drawn digits are `superscript_number` of the peek number. If the peek is `Missing`, the run carries `BrokenFootnote` and the follow target has `defined: false`. Else neither is true.
  - `agreement_holds_after_a_definition_is_added_and_removed`. The same checks after an edit that types a definition at the end, and after one that deletes it.
  - `a_follow_before_the_update_finds_no_stale_target`. Edit the text so a marker moves to another column. Do not run `update`. `follow_target_at_cursor` gives no footnote target. After `update`, it gives the marker at its new column.
  - `nothing_is_followable_before_the_full_parse_lands`. With the placeholder parse, the follow on a marker gives no footnote target. After `install_full_parse`, it does.
  - `a_source_change_reports_a_change`. `set_footnote_source` with a new model returns true, and with the same `Arc` returns false.
  - Update the old tests that call `set_footnote_index`, `footnote_index_overridden` or `PeekContent::for_label`.
- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-notes --lib footnote` and `rtk proxy cargo test -p kimun-notes --lib display`. Expected: compile errors.

- [ ] **Step 3: Implement the own model, the source, the reads in the display and the editor, and the desktop call sites**
- [ ] **Step 4: Run the tests and see them pass**

Run the whole `--lib` suite and the whole desktop suite. Expected: all pass, the old footnote tests too. Then run the gates.

- [ ] **Step 5: Measure against the baseline**

Run the two benches of Task 1 again and add the medians to `.superpowers/footnote-model-bench.md`. Expected: `footnote_insert_5000_lines` is not slower than the baseline, and `incremental_paragraph_insert_5000_lines` stays under 1 ms. If either fails, stop and hand back to the leader with the numbers.

## Task 5: The chunk receives its note, and the old paths go

**Files:**
- Modify: `gui/src/workspace/facet/members.rs`, `chunks.rs`, `gui/src/workspace/facet.rs`, `gui/src/editor_view.rs`, `core/src/note/footnotes.rs`, `core/src/note/content_extractor.rs`, `tui/src/logic/editor/markdown/mod.rs`
- Test: the facet tests, `footnote_peek_tests.rs`, `core/src/note/footnotes.rs` tests

**Interfaces:**
- Consumes: `set_footnote_source`, `note_footnotes` (Task 4).
- Produces:
  - `Member::footnotes(&self) -> Arc<Footnotes>`. It builds the model of the member text once, on first use, and keeps it. A member with new text is a new member, so it never keeps an old model.

Rules:
- `sync_footnote_index` in `chunks.rs` becomes `sync_footnote_source`. It hands each chunk `member.footnotes()`. It builds no index and calls no core footnote function.
- `facet.rs` takes its peek and its jump line from `member.footnotes()`. If no other caller needs `whole_text_of`, remove it.
- The editor wrapper `set_footnote_source` in `editor_view.rs` no longer clears `row_cache`. The row cache is keyed by the runs, and the runs change with the number or the color. If the display returns true, the wrapper calls `cx.notify()`.
- Remove `Footnotes::of` and its tests from core. The rule tests moved to Task 3. Give `code_char_ranges` and `frontmatter_end_byte` the visibility they had before the footnotes work (`git show main:core/src/note/content_extractor.rs`).
- `StampChange` and the slot types stay inside the logic layer. If nothing outside the `kimun-notes` crate uses them, make them `pub(crate)`.
- `FootnoteIndex` stays in core, because `Footnotes::index` returns it.

- [ ] **Step 1: Write the failing tests**
  - `a_chunk_redraws_its_number_when_its_note_source_changes`. In the facet tests: draw a chunk, then give it a model where its marker has another number. The next frame draws the new number, with no cache clear by hand.
  - `a_reloaded_note_numbers_from_its_new_text`. Replace a member's text with one that adds a marker above. The chunk draws the new number.
  - `each_note_builds_its_model_once_per_text`. Two chunks of one note share one `Arc` (`Arc::ptr_eq`).
- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-gui --bin kimun-gui facet`. Expected: compile errors or failures.

- [ ] **Step 3: Implement the member model, the sync, the wrapper change, and the removals**
- [ ] **Step 4: Run the tests and see them pass**

Run the core suite, the `--lib` suite and the desktop suite. Then search the tree. `grep -rn "Footnotes::of\|footnote_items\|set_footnote_index" core tui gui` gives no match. Then run the gates.

- [ ] **Step 5: Prepare the hand check for the user**

List these steps for the user, in both apps:
- In a note with footnotes, add and remove a definition. Look at the marker color and number, then open its peek.
- Put a marker in an HTML block and follow it.
- Open a large note and follow a marker as soon as it draws.
- In the desktop app, open a facet view, then change the note in an editor. Look at the chunk's numbers.
