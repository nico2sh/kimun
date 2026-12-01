## 1. Add `lazy_depth` field + tracking

- [x] 1.1 Add `pub lazy_depth: Vec<u32>` to `ParsedBuffer` next to `kinds` and `reset_boundaries`.
- [x] 1.2 Helper `fn is_lazy_continuable_tag(tag: &Tag) -> bool` in `markdown.rs`. Returns true for `List(_)`, `BlockQuote(_)`, `CodeBlock(Indented)`, `HtmlBlock`. Returns false for `Paragraph`, `Heading { .. }`, `CodeBlock(Fenced(_))`, `Item`, and every inline tag.
- [x] 1.3 Mirror `fn is_lazy_continuable_tag_end(tag_end: &TagEnd) -> bool`. TagEnd doesn't carry the CodeBlockKind discriminant — resolved with inline `indented_codeblock_stack: Vec<bool>` populated on Start, popped on End. CodeBlocks don't nest in CommonMark, so the stack is at most 1 entry.
- [x] 1.4 In `ParsedBuffer::parse`, add a `lazy_delta: Vec<i32>` accumulator parallel to the existing reset-boundary `depth_delta`. Increment at `sr` on lazy-tag Start, decrement at `er` on lazy-tag End. Drop position uses a new `byte_to_row_col_unclamped` helper so end-of-buffer blocks drop at `lines.len()` instead of `lines.len() - 1`.
- [x] 1.5 Post-walk prefix sum populates `lazy_depth: Vec<u32>`. `debug_assert!(depth >= 0)` on every step.
- [x] 1.6 Update the reset-boundary detection loop: `lazy_depth[r] == 0 && kinds[r] == Blank` instead of `depth == 0 && kinds[r] == Blank`.
- [x] 1.7 Splice now maintains `lazy_depth` (length-checked via debug_assert). Full-parse equivalence check at splice time required source lines (not stored on `ParsedBuffer`); deferred to the existing caller-level `KIMUN_VIEW_VERIFY_INCREMENTAL` mechanism instead.
- [x] 1.8 (new prereq) Fixed pre-existing OOB panics at `Event::Start(Tag::CodeBlock(Fenced|Indented))` and `Event::Start(Tag::HtmlBlock)` for degenerate `sr == er` and end-of-buffer ranges. The proptest harness panicked on tui_perf before any v2 changes; v2 phase 4 would have been unrunnable without this fix.

## 2. V2-specific unit tests

- [x] 2.1 **Corrected from spec**: original assertion `lazy_depth == [1, 1, 1, 0]` for `["> a", "", "", "x"]` contradicted CommonMark §5.1 (blanks DO end blockquotes; Example 209). Test renamed `lazy_depth_blockquote_closes_at_first_blank`, expected value `[1, 0, 0, 0]`.
- [x] 2.2 `lazy_depth_indented_code_across_blanks`: `["    code", "", "    more"]` — `[1, 1, 1]` (indented-code spans the blank, including the last content row).
- [x] 2.3 `lazy_depth_fenced_code_does_not_count`: `["```", "x", "```", ""]` — `[0, 0, 0, 0]`.
- [x] 2.4 **Corrected from spec**: fixture changed from 2.1's blockquote (which doesn't actually have interior `lazy_depth > 0` rows) to the IndentedCode multi-chunk fixture from 2.2. Boundary set `[0, lines.len()]` — no interior boundaries land on the blank-inside-indented-code row.

## 3. Structural-marker guard extension

- [x] 3.1 In `try_incremental_parse`, per-damaged-row check broadened to `lazy_depth[row - 1 ..= row + 1]` (any positive entry triggers fallback). Proptest seed `["> a", "", "a  "]` + typing `!` on the blank exposed the `row - 1` case: pre-edit `lazy_depth[row] = 0` but `lazy_depth[row - 1] = 1` (blockquote open); without the `row - 1` check the blockquote silently failed to extend after the splice.
- [x] 3.2 Unit test `try_incremental_parse_falls_back_when_damaged_row_is_inside_lazy_block` exercises the IndentedCode-multi-chunk shape.
- [x] 3.3 (new) Blank ↔ non-blank transition guard. A row flipping between blank and non-blank with a non-blank neighbour invalidates the pre-edit reset boundary at that row (paragraph lazy-continuation, empty list-item shape `*` parsing as ListMarker in slice vs Plain in full context). Proptest seed `["a", "", ""]` + typing `*` on the blank exposed this.
- [x] 3.4 (new) Tightened `looks_like_indented_code` to require non-whitespace content after the 4+ space prefix. Pre-edit `"    "` (whitespace-only) used to return true, missing the `"    " → "    !"` flip that promotes the row to IndentedCode AND lazy-extends downward.

## 4. Proptest soak

- [x] 4.1 100k cases of both v1 proptests pass with `KIMUN_VIEW_VERIFY_INCREMENTAL=1`. Required harness fix: replaced `any::<char>().prop_filter("ascii printable", ...)` with `(0x20u32..0x7Fu32).prop_map(...)` to avoid local-reject ceiling trips at scale.
- [x] 4.2 New proptest `incremental_matches_full_for_lazy_continuation_buffers` with a `lazy_continuation_line_strategy` weighted on `">     "`, `">    text"`, `"    "`, `"    text"`, and blank tails. 100k pass.
- [x] 4.3 No regressions found that required narrowing `is_lazy_continuable_tag`; the cases found during dev (blockquote re-extension, blank ↔ non-blank transition) were addressed via the structural guard, not by tightening the lazy set.

## 5. Switch the widener — hybrid

**Spec amendment**: literal swap to `expand_to_reset_boundary` regresses long buffers without blank separators to full-rebuild on every keystroke (existing bench `bench_full_view_update_5000_lines_incremental` uses such a buffer). The proposal acknowledged the trade-off but mis-claimed `widen_to_safe` already cap-tripped on the same buffer shape — it does not, because `widen_to_safe` accepts `Plain` rows as safe boundaries.

- [x] 5.1 Hybrid widener: try `expand_to_reset_boundary` first (fast path, no post-slice verify); on `FullRebuild` fall back to `widen_to_safe` (slow path, keeps the per-row post-slice verify).
- [x] 5.2 1522 unit tests pass. 100k proptest passes with verify env. `full_view_update_5000_lines_incremental` improved ~36% under full-sample Criterion (`--quick` mode reported a spurious +50% regression).
- [x] 5.3 Full-rebuild bench (`full_view_update_5000_lines_first_parse`) shows no change.

## 6. Remove the transitional `looks_like_*` guards — **deferred**

The four `looks_like_*` guards are load-bearing on the `widen_to_safe` fallback path (which `Plain`-row-stops can break across paragraph lazy-continuation). With the hybrid widener they cannot be removed without losing correctness on long no-blank buffers. Original spec assumed pure-reset-boundary path. Deferred indefinitely.

## 7. Demote the undamaged-row verify — partial

- [x] 7.1 Verify already skipped in release on the reset-boundary fast path (gated on `used_reset_boundary` in `try_incremental_parse`).
- [x] 7.2 The `widen_to_safe` fallback path keeps the per-row verify in release because it is the correctness mechanism for that path. Spec's goal of "the env-gated full-parse compare is the only release-build correctness check" is achieved for the fast path only.
- [x] 7.3 Bench improvement realised on the fast path (see 5.2).

## 8. Spec housekeeping

- [x] 8.1 v1 spec proposal.md gains a Status summary describing v1 shipped, v2 shipped (hybrid), and the deferred follow-up.
- [x] 8.2 `editor_architecture.html` Gate 1 section rewritten to describe the hybrid widener + lazy-depth structural guards.
- [x] 8.3 Follow-up change to delete `widen_to_safe`/`widen_up`/`widen_down` no longer applicable under the hybrid design (widen_to_safe is load-bearing). Noted in v1 status summary.
