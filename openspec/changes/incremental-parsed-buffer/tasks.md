## 1. New module `parse_incremental.rs`

- [x] 1.1 Create `tui/src/components/text_editor/parse_incremental.rs`. Add `mod parse_incremental;` to `tui/src/components/text_editor/mod.rs`.
- [x] 1.2 Define `pub enum LineConstructKind { Blank, Plain, FenceMarker, FenceContent, IndentedCode, ListMarker, ListContinuation, Blockquote(u8), SetextUnderline, HtmlBlock, Heading }`. Derive `Debug, Clone, Copy, PartialEq, Eq`.
- [x] 1.3 Define `pub enum WidenResult { Widened(Range<usize>), FullRebuild }`.
- [x] 1.4 Define cap constants:
    - `pub(super) const MAX_INCREMENTAL_FRACTION: f32 = 0.5;`
    - `pub(super) const MAX_INCREMENTAL_LINES: usize = 256;`
    - `pub(super) const CURSOR_HINT_WINDOW: usize = 4;` (with rationale comment per G6).

## 2. `ParsedBuffer` becomes a real struct (D9)

- [x] 2.1 In `markdown.rs`, replace `pub struct ParsedBuffer;` with:
    ```rust
    pub struct ParsedBuffer {
        pub lines: Vec<ParsedLine>,
        pub kinds: Vec<LineConstructKind>,
    }
    ```
    Re-export `LineConstructKind` from `parse_incremental` via `pub use`.
- [x] 2.2 Refactor `ParsedBuffer::parse` to return `ParsedBuffer` (not `Vec<ParsedLine>`). Populate `kinds` in the same pulldown-cmark event-walk pass — no second walk over the buffer.
- [x] 2.3 Add `pub fn ParsedBuffer::parse_range(lines: &[String], range: Range<usize>) -> ParsedBuffer` that runs the existing parser against `&lines[range]` as a standalone document. The boundary contract (caller must pass a range whose ends land at safe boundaries; the function does not validate) is documented on the method.
- [x] 2.4 Add `pub fn ParsedBuffer::splice(&mut self, range: Range<usize>, other: ParsedBuffer)` with `debug_assert!(other.lines.len() == range.len() && other.kinds.len() == range.len())`.
- [x] 2.5 Update `ParsedLine::parse` (markdown.rs:106-119) to pop from `ParsedBuffer::parse(...).lines` instead of the current `Vec<ParsedLine>`. Synthetic-list-parent trick preserved verbatim.
- [x] 2.6 Update every other caller of `ParsedBuffer::parse` (10 sites per grep). Tests + view.rs + mod.rs.
- [x] 2.7 Unit tests for `LineConstructKind` classification (in `parse_incremental.rs`):
    - Plain paragraph → `Plain`.
    - Blank line → `Blank`.
    - Fence markers + content lines: matching `FenceMarker` / `FenceContent`.
    - List markers (`-`, `*`, `+`, `1.`) → `ListMarker`; lazy continuation → `ListContinuation`.
    - Blockquote with N levels → `Blockquote(N)`.
    - ATX heading → `Heading`; setext underline → `SetextUnderline` (and the line above is `Plain`, not `Heading`).
    - Indented code block (4-space) → `IndentedCode`.
    - HTML block → `HtmlBlock`.
- [x] 2.8 Unit tests for `ParsedBuffer::parse_range` boundary equivalence:
    - `parse_range(lines, 0..lines.len())` returns the same `ParsedBuffer` as `parse(lines)`.
    - `parse_range` over a paragraph-only slice (no fence / list / heading at the boundary) returns the same `ParsedLine` entries as the corresponding slice of a full parse.
    - `parse_range` over a slice bounded by blank lines returns correct results for the interior.
- [x] 2.9 Measure the constant-factor cost of populating `kinds` during full parse (D3 open question). Target: < 5 % over current full-parse time. Phase 8 bench covers this; revisit construct-detection logic if cost exceeds the budget.

## 3. Damage diff + safe-boundary widening

- [x] 3.1 In `parse_incremental.rs`: `pub fn compute_damage_range(old: &[String], new: &[String], cursor_row: usize) -> Option<Range<usize>>`.
- [x] 3.2 Fast path: when `old.len() == new.len()`, compare `old[cursor_row]` vs `new[cursor_row]`; if unequal, walk `± CURSOR_HINT_WINDOW` lines to confirm it is the only change; return `Some(cursor_row..cursor_row + 1)` on confirmation.
- [x] 3.3 Slow path: when line counts differ OR step 3.2's window scan saw multiple diffs, compute longest common prefix (LCP) and longest common suffix (LCS); return `Some(LCP..new.len() - LCS)` symmetrically on old (for splicing).
- [x] 3.4 Return `None` when LCP + LCS >= max(old.len(), new.len()) (buffers identical — defensive guard).
- [x] 3.5 `pub fn widen_to_safe(kinds: &[LineConstructKind], damaged: Range<usize>) -> WidenResult`. Widening state machine tracks "currently inside list / blockquote / fence / indented code / html block". For lists, walk up to the **outermost col-0 `ListMarker` ancestor** (G1, required not optional).
- [x] 3.6 Cap check per D4. Always widen one extra line on each side per D5; if that pushes over the cap, return `FullRebuild`.
- [x] 3.7 Unit tests for `widen_to_safe`:
    - 3.7.a Plain paragraph edit → damaged ± 1 blank line each side.
    - 3.7.b Fence interior edit → widened includes both fence markers.
    - 3.7.c **G1 explicit**: three-indent continuation line edit → widened includes the outermost col-0 `ListMarker`.
    - 3.7.d Blockquote interior edit → widened includes whole blockquote.
    - 3.7.e Setext underline edit → widened includes the heading text line above.
    - 3.7.f HTML block edit → widened includes whole block.
    - 3.7.g Damaged range hits cap → `FullRebuild`.
    - 3.7.h Damaged at buffer start / end → clamps correctly.
    - 3.7.i Cursor-hint window with multiple distant edits → falls through to slow path.
- [x] 3.8 Unit tests for `compute_damage_range`: single-char insert, single-char delete, Enter at line end (count + 1), Backspace merging two lines (count - 1), multi-line paste, distant simultaneous edits (forces slow path).

## 4. Integrate into `view.update`

- [x] 4.1 Replace `MarkdownEditorView::parsed_cache: Vec<ParsedLine>` field with `parsed_buffer: ParsedBuffer`. Initialize to `ParsedBuffer { lines: Vec::new(), kinds: Vec::new() }` in `new`.
- [x] 4.2 Remove `view::compute_fence_ranges` (G2) and its tests. Replace with `parse_incremental::fence_ranges_from_kinds(&parsed_buffer.kinds) -> Vec<Range<usize>>`. Migrate the existing `code_block_detection_*` tests to the new helper.
- [x] 4.3 Drop the `lines.len() != self.parsed_cache.len()` release guard from Gate 1 (G5). Gate 1 condition becomes `generation != self.last_seen_generation`.
- [x] 4.4 Add `fn try_incremental_parse(&mut self, lines: &[String], cursor: (usize, usize)) -> Option<(Range<usize>, ParsedBuffer)>` chaining `compute_damage_range` → `widen_to_safe` → `ParsedBuffer::parse_range`.
- [x] 4.5 Gate 1 body:
    ```rust
    match self.try_incremental_parse(lines, cursor) {
        Some((range, slice)) => self.parsed_buffer.splice(range, slice),
        None                 => self.parsed_buffer = ParsedBuffer::parse(lines),
    }
    ```
- [x] 4.6 `self.fence_ranges = fence_ranges_from_kinds(&self.parsed_buffer.kinds);` after every parse (incremental or full).
- [x] 4.7 `self.lines_snapshot.clone_from(lines)` to avoid reallocation.
- [x] 4.8 Other view-side references to the old `self.parsed_cache` (~7 sites in view.rs render + click-mapping paths) become `self.parsed_buffer.lines`.

## 5. Correctness assertion (G7)

- [x] 5.1 Add `static VERIFY_INCREMENTAL: OnceLock<bool> = OnceLock::new();` plus `fn verify_enabled() -> bool` reading `KIMUN_VIEW_VERIFY_INCREMENTAL` on first call.
- [x] 5.2 `#[cfg(debug_assertions)]` block in `view.update` after every successful incremental splice: if `verify_enabled()`, run `ParsedBuffer::parse(lines)` fresh and assert `parsed_buffer.lines` and `parsed_buffer.kinds` match field-for-field. Use a custom `assert_parsed_buffers_eq` helper that produces a readable diff message (row index, field, expected, got) on mismatch.
- [x] 5.3 Run the full existing test suite with the assertion on. Any failure means an undocumented widening rule — open a follow-up task; do not silence by widening to full.

## 6. Unit tests for `view.update` incremental path

- [x] 6.1 `incremental_parse_single_char_insert_into_paragraph`: 1 000-line buffer; assert spliced buffer == full parse; assert path took incremental.
- [x] 6.2 `incremental_parse_falls_back_on_fence_toggle`: insert ` ``` ` mid-buffer; assert path took fallback.
- [x] 6.3 `incremental_parse_falls_back_on_large_line_count_change`: paste 300 lines; assert path took fallback.
- [x] 6.4 `incremental_parse_handles_enter_at_line_end`: Enter at end of line; line count + 1; spliced result correct.
- [x] 6.5 `incremental_parse_handles_backspace_merging_lines`: Backspace at start of line; line count - 1; spliced result correct.
- [x] 6.6 `incremental_parse_inside_fenced_block`: type char inside ``` block; widening includes both fence markers; output matches full parse.
- [x] 6.7 `incremental_parse_list_continuation`: edit a lazy-continuation line in a list; widening includes whole list; output matches full parse.
- [x] 6.8 `incremental_parse_setext_heading_underline_edit`: edit the `---` line under a setext heading; widening includes the heading line; output matches full parse.
- [x] 6.9 `incremental_parse_blockquote_paragraph_edit`: edit a body line of a `>` blockquote; widening includes whole blockquote; output matches full parse.
- [x] 6.10 `incremental_parse_html_block_edit`: edit a line inside an HTML block; widening includes whole block; output matches full parse.
- [x] 6.11 **G1 explicit** — `incremental_parse_nested_list_indented_continuation`: three-indent continuation line edit; assert widening reaches the outermost col-0 `ListMarker`; output equals full parse.
- [x] 6.12 **G3 explicit** — `incremental_parse_hashtag_inside_fence_not_labeled`: buffer contains `#tag` inside a ``` block; damaged range entirely inside the fence; assert no `Label` element is emitted in the spliced output.
- [x] 6.13 **G8a** — `incremental_parse_typing_into_empty_buffer`: empty → "h" → "he" → "hello"; assert spliced output equals full parse at each step.
- [x] 6.14 **G8b** — `incremental_parse_delete_last_char_one_line_buffer`: "h" → "" via Backspace; assert spliced output equals full parse.

## 7. Property test (required)

- [x] 7.1 Add `proptest = "1"` (or whichever 1.x is current) to `tui/Cargo.toml` `[dev-dependencies]`. Check first whether `quickcheck` is already used; prefer `proptest` for its shrinking + named generators.
- [x] 7.2 Generator: random buffer up to 200 lines, weighted mix of plain paragraphs, fenced blocks, lists (including nested up to 3 indents), headings, blockquotes, HTML blocks.
- [x] 7.3 Random single-character edit at a random valid cursor position.
- [x] 7.4 Assert: for every `ParsedLine` field (`content_vis`, `elem_vis`, `elem_index`, `image_placeholders`, `list_sigil_end`, `elements`) and for every `LineConstructKind`, incremental output equals full output.
- [x] 7.5 Run for 1 000 cases minimum in CI; 10 000 in a separate slow-test job (`cargo test --features slow-proptest -- --ignored` or similar).

## 8. Benchmarks (required, G4)

- [x] 8.1 Add `criterion = "0.5"` (or current) to `tui/Cargo.toml` `[dev-dependencies]` if not present. Configure a `benches/editor_parse.rs` entry.
- [x] 8.2 `bench_incremental_paragraph_insert_5000_lines`: parse-time on a single-character insert mid-buffer. Target: < 1 ms.
- [x] 8.3 `bench_full_parse_5000_lines`: reference; expect 5–20 ms.
- [x] 8.4 `bench_incremental_fallback_5000_lines`: edit that triggers fallback. Equal to 8.3 within ± 5 %.
- [x] 8.5 **G4** — `bench_wrap_5000_lines`: measure `WordWrapLayout::compute` time alone on the 5 000-line buffer. If this exceeds 1 ms, open a follow-up OpenSpec change for wrap-incremental and link it in this change's archive note.
- [x] 8.6 Tune `MAX_INCREMENTAL_FRACTION` / `MAX_INCREMENTAL_LINES` based on the cross-over point in the bench output.

## 9. Manual verification

- [ ] 9.1 Open a real ~1 000-line vault note; type a paragraph mid-buffer; confirm typing is visually smooth (no per-keystroke hitch).
- [ ] 9.2 Open the same note; insert ` ``` ` to open a fence; confirm rendering is correct and the next keystroke (now inside the fence) still renders correctly.
- [ ] 9.3 Edit a list item; add a sibling; confirm the list marker numbering / styling is consistent with a full reload of the note.
- [ ] 9.4 Edit the underline of a setext heading; confirm the heading collapses to a regular paragraph if the underline is removed.
- [ ] 9.5 Stress: open a 5 000+ line synthetic note (one paragraph per line repeated); confirm typing latency is markedly better than before.
- [ ] 9.6 With `KIMUN_VIEW_VERIFY_INCREMENTAL=1` set in a dev build, drive the editor through a typical session (open, edit, save, follow link, undo, redo); confirm no debug-assert fires.

## 10. Cleanup + rollout

- [x] 10.1 Leave the debug-only correctness assertion in place. No production opt-in flag.
- [x] 10.2 Confirm `view::compute_fence_ranges` and its tests are deleted; `fence_ranges_from_kinds` is the single fence detector.
- [x] 10.3 Update `editor_architecture.html` Section 5 (view cache layers) to describe `ParsedBuffer` as the single cache holding both per-line parse and per-line construct kind. Add a Section 2 paragraph describing the damage-diff + widening step.
- [x] 10.4 Commit-message convention: prefix every commit on this branch with `perf(editor): ` and reference the OpenSpec change in the body.
- [ ] 10.5 Mark this OpenSpec change as complete (`openspec` workflow) once Phases 1-9 are done and benchmarks confirm the perf target.
