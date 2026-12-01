## Context

`MarkdownEditorView::update` (`tui/src/components/text_editor/view.rs`) is the central render-side cache layer. It has two gates:

- **Gate 1** (text changed): rebuilds `lines_snapshot`, `fence_ranges`, and `parsed_cache` via `ParsedBuffer::parse(lines)`. Triggered when `text_revision != self.last_seen_generation`.
- **Gate 2** (layout stale): rebuilds `rendered_cache` and `WordWrapLayout`. Triggered when content changed, width changed, cursor row changed, or the cursor's element expansion changed.

The `tui_perf` branch already eliminated:

- Per-keystroke full-buffer snapshots for autocomplete (replaced by `text_revision` counter).
- Per-frame `is_dirty` O(N) compare.
- Per-keystroke ExclusionZones rebuild (cached per text_revision).
- Per-frame parse cache rebuild on cursor-only moves (Gate 1 gated on `text_revision`).
- Full grapheme walk per visual row in `render_with` (now slice-bounded).

What remains: a text-mutating keystroke still re-runs `ParsedBuffer::parse(lines)` over the whole buffer because pulldown-cmark has no incremental API. The full parse joins all lines, runs the markdown event stream, and allocates per-line `content_vis: Vec<bool>`, `elem_vis: Vec<bool>`, `elem_index: Vec<u16>`, and `image_placeholders: Vec<ImagePlaceholder>`.

A typical document edit affects one or two lines. Re-parsing the whole buffer to update one or two `ParsedLine` entries is the cost we want to remove.

## Goals / Non-Goals

**Goals:**

- Per-keystroke parse cost is O(damaged_lines × avg_line_chars), not O(total_chars).
- Correctness: every byte the user sees rendered must match what a full-buffer parse would have produced for the same input.
- No new dependency. pulldown-cmark stays.
- Single-character insert into a paragraph mid-buffer: < 1 ms on a 5 000-line note.
- Worst-case fallback (large paste, structural edit, set_text reload) stays at today's full-parse cost — never slower than before.

**Non-Goals:**

- Switching to tree-sitter-markdown (would also rewrite the core indexer; out of scope).
- Incremental `WordWrapLayout` (separate follow-up). Wrap is full-rebuild in v1; if the criterion bench (phase 8) shows `wrap_time > 1 ms` on the 5 000-line buffer, a v2-wrap-incremental change is opened (see G4).
- Incremental `ExclusionZones::from_text` (already cached per `text_revision`; one rebuild per text-edit reconcile is acceptable for v1, can be incrementalised later).
- Incremental per-line `rendered_cache` beyond what Gate 2 already does (partial 2-row rebuild on cursor row change is already implemented).
- Persistence of the parse cache across editor reopens.

## Decisions

### D1: Damage-based reparse with safe-boundary widening

When `text_revision` advances, compute the damaged line range vs `lines_snapshot`. Widen the range outward until both ends rest on a "safe boundary" — a line known to be self-contained from pulldown-cmark's perspective (blank line outside a fence, or just past a fence delimiter). Re-parse the widened slice. Splice the result into `parsed_cache`.

Rejected alternatives:

- **Per-line independent parse**: parse each line in isolation. Breaks for fenced code (a line inside ``` would be parsed as paragraph text), lists (lazy continuation lines lose their item context), setext headings (the underline depends on the line above). Rejected.
- **Speculative single-line parse + background full parse**: parse just the changed line, render immediately with that; spawn a full parse to fix up on next frame. Adds complexity, two-frame visual artefacts on structural edits. Rejected for v1.
- **Switch to tree-sitter-markdown**: largest correctness risk, largest blast radius (affects indexer too). Out of scope.

### D2: Diff strategy — cursor hint + bidirectional bracket

`update()` already receives `cursor: (row, col)`. The editor doesn't supply a "changed lines" diff, but cursor row is the most likely site of an edit. Algorithm:

1. If `new_lines.len() == old_lines.len()`:
   - Compare `new_lines[cursor.0]` to `old_lines[cursor.0]`. If unequal, that's the candidate damaged row.
   - Verify by scanning outward ± `CURSOR_HINT_WINDOW` lines (see G6): if any other line in the window differs, fall through to step 3 (longest common prefix/suffix).
2. If line count differs by ± 1 (Enter / Backspace at line boundary):
   - Use longest common prefix from row 0; longest common suffix from end. The damaged range is `[prefix_end .. new_lines.len() - suffix_len]`. Symmetric on `old_lines`.
3. Otherwise (line count changed by more than 1, or step 1's window scan saw multiple diffs):
   - Compute longest common prefix and suffix unconditionally. Damaged range = the middle.

Cost: O(min(buffer_size, damage_size)) worst case, O(1) for the common single-character-edit case.

### D3: Safe-boundary widening — line-construct cache

Pulldown-cmark does not expose its internal state, so we cannot ask "is this line a safe re-parse boundary". Instead, build a per-line `LineConstructKind` cache during every full or incremental parse:

```rust
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LineConstructKind {
    Blank,
    Plain,             // ordinary paragraph line; safe boundary above/below
    FenceMarker,       // ``` line — must include the whole fence pair
    FenceContent,      // inside a fenced block
    IndentedCode,      // 4-space indented code block
    ListMarker,        // line starts a list item
    ListContinuation,  // lazy continuation of a list item
    Blockquote(u8),    // line starts with N levels of `>`
    SetextUnderline,   // `---` / `===` immediately following a paragraph
    HtmlBlock,
    Heading,           // ATX heading; self-contained on the line
}
```

A `Plain` or `Blank` line is a safe boundary iff the adjacent line is also `Plain` or `Blank` (or buffer end). `FenceMarker` is only a safe boundary OUTSIDE the fence — widening must include both fence markers when the damaged range overlaps fence content or a fence marker. Lists must include the whole list (first `ListMarker` above through last `ListContinuation` below). Blockquotes similar.

The widening function takes `damaged: Range<usize>` and the cached `kinds` slice, and returns the widened range (`WidenResult::Widened`) or `WidenResult::FullRebuild`. Worst case it returns `FullRebuild` — at which point we just do a full parse.

### D4: Hard cap on widening

If the widened range covers more than `MAX_INCREMENTAL_FRACTION` of the buffer (start with 50 %) OR more than `MAX_INCREMENTAL_LINES` absolute (start with 256), fall back to full parse. Reasoning: the cost difference between "parse 60 % of the buffer + splice" and "parse 100 % of the buffer" is small but the splice machinery adds risk. Caller-tunable constants.

### D5: Re-use `ParsedBuffer::parse` for the slice

Add `ParsedBuffer::parse_range(new_lines: &[String], range: Range<usize>) -> ParsedBuffer` that runs the existing parser against `&new_lines[range]` as if it were a standalone document. The widening guarantees the slice begins and ends at safe boundaries, so the standalone parse is equivalent to the corresponding slice of a full-buffer parse for the **interior** lines. (Return type updated by D9.)

Edge case: lines exactly at the widened boundary may be reported by pulldown-cmark with slightly different ranges in standalone mode than in full-document mode (e.g. a paragraph "start" event lands on a boundary line). To avoid splice misalignment, widen one extra line in each direction — start widening at a confirmed `Blank` line whose neighbours are also `Blank` or `Plain`, then drop the outer blank from the spliced result.

### D6: `kinds` is maintained incrementally too

`parse_range` returns a `ParsedBuffer` whose `kinds` cover the slice (D9). The outer `update()` calls `parsed_buffer.splice(range, slice)` to splice both `lines` and `kinds` at once. A full parse rebuilds both from scratch. See D9 for the type shape.

### D7: Fall-back triggers

Always fall back to full parse when:

- `set_text` is called (loads a whole new buffer). `set_text` already bumps `text_revision`; the diff will see no common prefix/suffix and trigger this naturally.
- Widening hits the cap from D4.
- `parsed_buffer.lines` is empty (first ever parse).
- The diff detects damaged lines that bracket a fence pair whose interior was not in the original damaged range (a fence marker was added/removed; we widen to include the whole new fence, but if the widening crosses the cap, full parse).

The row-count invariant inside `ParsedBuffer` (D9) means `lines` and `kinds` can no longer go out of sync — the defensive length-mismatch check from the original spec is dropped.

### D8: Correctness check (debug only)

In `cfg(debug_assertions)`, after every incremental parse, re-run the full-buffer parse and assert that the spliced `parsed_buffer.lines` AND `parsed_buffer.kinds` match field-by-field. Off in release. Lets us run a fuzz harness during development; ships zero overhead.

The assertion is gated by a `KIMUN_VIEW_VERIFY_INCREMENTAL` environment variable read once at startup into a `static OnceLock<bool>` (no recompile required to toggle). When unset, the assertion compiles in but is a single atomic load.

### D9: `ParsedBuffer` is a real struct, not a zero-sized helper

```rust
pub struct ParsedBuffer {
    pub lines: Vec<ParsedLine>,
    pub kinds: Vec<LineConstructKind>,
}

impl ParsedBuffer {
    pub fn parse(lines: &[String]) -> ParsedBuffer { ... }
    pub fn parse_range(lines: &[String], range: Range<usize>) -> ParsedBuffer { ... }
    /// Replaces `self.lines[range]` and `self.kinds[range]` with `other.lines` and `other.kinds`.
    /// Both `other` vectors must have `range.len()` entries (debug-asserted).
    pub fn splice(&mut self, range: Range<usize>, other: ParsedBuffer) { ... }
}
```

`MarkdownEditorView` stores a single `parsed_buffer: ParsedBuffer` field instead of two parallel `Vec`s. The row-count invariant ("`lines.len() == kinds.len()`") becomes a single-type invariant, enforced inside `splice` rather than scattered across view-side splice code.

Replaces the original spec's "tuple return + separate vectors on view" wording in D6.

### D10: Module split — `parse_incremental.rs`

A new file `tui/src/components/text_editor/parse_incremental.rs` owns the incremental machinery that is not pulldown-cmark-specific:

- `LineConstructKind` enum + `WidenResult` enum.
- `compute_damage_range(old, new, cursor_row) -> Option<Range<usize>>`.
- `widen_to_safe(kinds, damaged) -> WidenResult`.
- `fence_ranges_from_kinds(kinds) -> Vec<Range<usize>>` (replaces `view::compute_fence_ranges`).
- Cap constants: `MAX_INCREMENTAL_FRACTION = 0.5`, `MAX_INCREMENTAL_LINES = 256`, `CURSOR_HINT_WINDOW = 4`.

`markdown.rs` keeps the pulldown-cmark invocation (`ParsedBuffer::parse` and `parse_range`) because the construct-kind classification is interleaved with the parser's event walk. `view.rs` keeps `try_incremental_parse` as a thin orchestrator. Rationale: markdown.rs is already 1 924 lines; piling another ~300 LOC of incremental machinery on top hurts legibility. Pure functions with no view state are easier to unit-test in isolation.

### D11: `try_incremental_parse` returns `Option<(Range<usize>, ParsedBuffer)>`

Cleaner than the original spec's `Option<(Range, Vec<ParsedLine>, Vec<LineConstructKind>)>`. `view.update`'s Gate 1 reads:

```rust
match self.try_incremental_parse(lines, cursor) {
    Some((range, slice)) => self.parsed_buffer.splice(range, slice),
    None                 => self.parsed_buffer = ParsedBuffer::parse(lines),
}
```

The splice debug-assert replaces today's `lines.len() != self.parsed_cache.len()` release guard in `view.update` (G5).

## Gap closures

### G1 — Nested-list parse-in-isolation

`ParsedLine::parse` prepends a synthetic `"- "` line to single-line indented-list-marker inputs so pulldown-cmark sees them as nested list items rather than 4-space indented code (`markdown.rs:106-119`). `ParsedBuffer::parse_range` does **not** replicate this trick. Therefore the widening rule for any damaged range that touches a `ListMarker` or `ListContinuation` line must reach up to the **outermost col-0 `ListMarker` ancestor**, not merely any `ListMarker`. Required, not optional — without it, three-indent continuation lines parse as IndentedCode in the slice and as ListContinuation in the full parse, breaking the D8 correctness assertion.

Tested by phase 3.7.c and phase 6.11.

### G2 — Single fence detector

Today there are two independent fence-detection paths:

- `view::compute_fence_ranges` — a string scan (`trim().starts_with("```")`).
- `markdown.rs` — pulldown-cmark `CodeBlock` event ranges, used internally for label suppression.

With incremental parse, the two can disagree at boundaries (e.g. a 4-space-indented `` ``` `` is IndentedCode to pulldown-cmark but a FenceMarker to the string scan). Consolidation: `view::compute_fence_ranges` is removed; `fence_ranges = fence_ranges_from_kinds(&parsed_buffer.kinds)`. One source of truth.

### G3 — Label-suppression in incremental slice

`#tag` spans inside fenced code blocks are suppressed by the per-line `line_in_code_block` flag derived from the parser's `code_block_byte_ranges`. The widening rule (D3) already requires both fence markers to be included whenever the damaged range overlaps fence content — so `parse_range` over the widened slice sees the same fence pairs as a full parse, and the slice's label scan suppresses identically. No code change; added a regression test (phase 6.12) for `#tag` on a line that is both inside a fence and inside the damaged range.

### G4 — Wrap stays v1-out-of-scope with an explicit v2 trigger

`WordWrapLayout::compute` still allocates `Vec<(usize, char)>` per logical row per recompute. On a 5 000-line buffer, this is ~6 MB allocated per text-mutating keystroke just for char indices. After the parse fix lands, wrap may dominate the keystroke budget.

This change does **not** incrementalise wrap (per the spec's stated non-goal). Instead the criterion bench (phase 8) reports `wrap_time` separately from `parse_time`. The v2-wrap-incremental change is triggered when `wrap_time` exceeds 1 ms on the 5 000-line bench. Replaces the original design.md open-question #4 ("Same approach for word wrap?") with a measurable trigger condition.

### G5 — Release guard removal

The current `view.update` Gate 1 condition is `generation != self.last_seen_generation || lines.len() != self.parsed_cache.len()`. The second clause defends against `parsed_cache` going out of sync with `lines` (e.g. async snapshot arriving on a stale generation), silently triggering a full rebuild.

After this change, `ParsedBuffer::splice` carries its own `debug_assert!(other.lines.len() == range.len() && other.kinds.len() == range.len())`. The second Gate 1 clause is dropped: any splice bug panics in debug builds (caught by the test suite); in release a bad splice would have a row-count mismatch the next time a render-time index hits the wrong row, which is loud enough to surface during dogfooding. Accepted because the silent fallback hides bugs in CI; the new invariant is small and locally testable.

### G6 — Cursor-hint window as named constant

The original spec mentions "± 4 lines" inline (D2). Replaced with `pub(super) const CURSOR_HINT_WINDOW: usize = 4;` in `parse_incremental.rs`, with rationale: "4 = empirically covers single-character edits, IME composition of up to 3 graphemes, and one Enter at line end; multi-line pastes intentionally fall through to LCP/LCS path." Tunable from one place.

### G7 — Debug-assertion env-var implementation

```rust
static VERIFY_INCREMENTAL: OnceLock<bool> = OnceLock::new();
fn verify_enabled() -> bool {
    *VERIFY_INCREMENTAL.get_or_init(|| {
        std::env::var("KIMUN_VIEW_VERIFY_INCREMENTAL").map(|v| v != "0" && !v.is_empty()).unwrap_or(false)
    })
}
```

One env read at the first call, no recompile to toggle. Single atomic load per keystroke when disabled.

### G8 — Empty-buffer + 1-line transitions explicit

Today the LCP/LCS slow path handles these transitions by accident (empty → "h" produces no common prefix or suffix, range becomes `0..1`, widening clamps at buffer ends). Adding explicit tests (phase 6.13, 6.14) protects against future widening logic that might short-circuit on `damaged.start == 0` or `damaged.end == new.len()` and skip the safe-boundary check.

## Architecture

```
view.update(lines, cursor, rect, text_revision, selection)
    │
    ├─ Gate 1: text_revision != last_seen_generation
    │     │
    │     ├─ try_incremental_parse(lines, cursor)        // returns Option<(Range, ParsedBuffer)>
    │     │     │
    │     │     ├─ compute_damage_range(lines_snapshot, lines, cursor.0)
    │     │     │       → Option<Range<usize>>
    │     │     ├─ widen_to_safe(parsed_buffer.kinds, damaged)
    │     │     │       → Widened(Range) | FullRebuild
    │     │     ├─ if FullRebuild or widened > cap → return None
    │     │     └─ ParsedBuffer::parse_range(lines, widened) → ParsedBuffer
    │     │
    │     ├─ Some((range, slice)) → parsed_buffer.splice(range, slice)
    │     ├─ None                 → parsed_buffer = ParsedBuffer::parse(lines)
    │     │
    │     ├─ fence_ranges = fence_ranges_from_kinds(&parsed_buffer.kinds)
    │     ├─ lines_snapshot.clone_from(lines)
    │     └─ last_seen_generation = text_revision
    │
    │     [debug_assertions, gated by KIMUN_VIEW_VERIFY_INCREMENTAL]
    │     │
    │     └─ assert(parsed_buffer == ParsedBuffer::parse(lines))
    │
    └─ Gate 2: layout rebuild (unchanged for v1)
```

## Test plan

### Unit tests in `view.rs` (and `parse_incremental.rs` / `markdown.rs` per module split)

1. `incremental_parse_single_char_insert_into_paragraph`: insert a char mid-paragraph in a 1 000-line buffer, assert `parsed_buffer` matches a fresh full parse and the incremental path was taken.
2. `incremental_parse_falls_back_on_fence_toggle`: insert ` ``` ` mid-buffer, assert the path took the full-parse fallback.
3. `incremental_parse_falls_back_on_large_line_count_change`: paste 100 lines, assert fallback.
4. `incremental_parse_handles_enter_at_line_end`: press Enter at end of line, assert correct splice (one line becomes two, both have correct `ParsedLine`).
5. `incremental_parse_handles_backspace_merging_lines`: backspace at start of line, assert correct splice.
6. `incremental_parse_inside_fenced_block`: type a char inside a ``` block; widening includes both fence markers; result matches full parse.
7. `incremental_parse_list_continuation`: edit a lazy-continuation line in a list; widening includes the whole list; result matches full parse.
8. `incremental_parse_setext_heading_underline_edit`: edit the `---` underline below a setext heading; widening includes the heading line; result matches full parse.
9. `incremental_parse_blockquote_paragraph_edit`: edit a body line of a `>` blockquote; widening includes the whole blockquote; result matches full parse.
10. `incremental_parse_html_block_edit`: edit a line inside an HTML block; widening includes whole block; result matches full parse.
11. **G1 explicit** — `incremental_parse_nested_list_indented_continuation`: edit a three-indent continuation line; widening reaches the outermost col-0 `ListMarker`; result matches full parse.
12. **G3 explicit** — `incremental_parse_hashtag_inside_fence_not_labeled`: `#tag` inside a ``` block with damaged range fully inside the fence; assert no `Label` element is emitted.
13. **G8a** — `incremental_parse_typing_into_empty_buffer`: empty → "h" → "he"; spliced output equals full parse at each step.
14. **G8b** — `incremental_parse_delete_last_char_one_line_buffer`: "h" → "" via Backspace; spliced output equals full parse.

### Property test (proptest — required, phase 7)

`prop_incremental_matches_full`: generate a random initial buffer (≤ 200 lines, mix of plain, lists, fences, headings, blockquotes, HTML blocks), apply a random single-character edit at a random cursor position, run both incremental and full parse, assert spliced result == full result for every `ParsedLine` field (`content_vis`, `elem_vis`, `elem_index`, `image_placeholders`, `list_sigil_end`, `elements`) AND every `LineConstructKind`. Run for 1 000 cases minimum in CI; 10 000 in a separate slow-test job.

### Benchmarks (criterion — required, phase 8)

- `bench_incremental_paragraph_insert_5000_lines`: single-character insert into a paragraph in a 5 000-line buffer. Target: < 1 ms.
- `bench_full_parse_5000_lines`: full parse of the same buffer. Reference number; expect 5–20 ms.
- `bench_incremental_fallback_5000_lines`: edit that triggers full-parse fallback. Should equal `bench_full_parse_5000_lines` ± 5 % (no overhead).
- `bench_wrap_5000_lines`: `WordWrapLayout::compute` time alone (G4 trigger). > 1 ms → open v2-wrap-incremental.

### Existing tests

All current view + render tests must keep passing. The debug-only correctness assertion (D8) will catch any mis-splice during the existing test suite — fast-feedback safety net.

## Edge cases worth calling out

1. **Reference-link definitions** (`[id]: https://…`). pulldown-cmark resolves them across the whole document. Editor doesn't visually depend on link resolution at the parse layer (`render_with` paints link bodies based on per-line element ranges, not resolved hrefs). Incremental parse will not break visual rendering even if a definition is added/removed outside the widened range. Document and accept.
2. **HTML blocks**. pulldown-cmark recognises several variants with different end conditions (closing tag, blank line, etc.). Conservative: treat any line classified as `HtmlBlock` as a non-boundary; widening must include the whole HTML block.
3. **Indented code blocks** (4-space). Continue until a non-indented non-blank line. Widening must include the whole indented block.
4. **Image placeholders**. Per-line, no cross-line dependency. Single-line reparse is safe.
5. **Trailing newline**. `text.lines().join("\n")` strips a trailing `\n`; the editor already handles this via `mark_saved`'s text-equality check. Incremental parse operates on `&[String]` (already split), so this is invisible to the parse layer.
6. **Empty buffer**. `lines.is_empty()` → `parsed_buffer.lines` is empty. Skip incremental entirely; the full path already handles it.
7. **Very long lines (single-line buffer with 1 MB of text)**. The damaged range is one line; parse cost is bounded by that line's parser work, not buffer size. Unchanged behaviour, no regression.

## Open questions

1. **Widening cap value**. 50 % / 256 lines is a guess. Tracked by task 8.6 — tune empirically with the criterion bench once landed.
2. **Per-line `LineConstructKind` build cost**. Adding `kinds` population to `ParsedBuffer::parse` is O(N) extra work but cheap — one match arm per pulldown-cmark event. Tracked by task 2.9 (target < 5 % over current full-parse time).
3. ~~**Where does `line_constructs` live?**~~ **Closed by D9**: `kinds` lives inside `ParsedBuffer` next to `lines`; one struct, one row-count invariant.
4. ~~**Same approach for word wrap**?~~ **Closed by G4**: wrap stays v1-out-of-scope; the criterion bench reports `wrap_time` separately. A `wrap_time > 1 ms` reading on the 5 000-line bench triggers a v2-wrap-incremental change.
5. **Async / spawned parse**? Currently rejected. Parse is synchronous, runs in the render thread. With incremental, the cost is small enough that spawning a tokio task would add more overhead than it saves. Reconsider only if v2 wrap-incremental still leaves a visible budget on large buffers.

## Rollout

- Land behind the `cfg(debug_assertions)` correctness assertion (G7), env-gated by `KIMUN_VIEW_VERIFY_INCREMENTAL`. Default-off so the assertion does not slow the normal debug workflow; enable in CI's debug-build job and in dogfooding sessions. Leave the assertion compiled in indefinitely — single atomic load when disabled, cheap insurance.
- No user-facing config flag. The fallback path is fully equivalent to today; if the incremental path ever produces visible bugs in production, a quick patch can hard-fail every call to the new path back into full parse.
