# Intra-construct reset boundaries for lazy List / BlockQuote

## Why

The v2 hybrid widener ([[parse-reset-boundaries-v2]]) made
reset-boundary detection lazy-depth-aware: a row is a reset
boundary iff `lazy_depth[r] == 0 && kinds[r] == Blank`. This
correctly prevents splicing across blank rows that sit INSIDE an
open lazy-continuable construct.

The side effect — surfaced by `KIMUN_DUMP_WIDENER_METRICS` on the
`heavy_lists_loose.md` fixture (500 items, blanks every 7th):

```
attempts                = 109
incremental_reset       = 0   ( 0.0%)
incremental_fallback    = 0
full_lazy_depth         = 94  (86.2%)
full_kind_guard         = 6   ( 5.5%)
full_line_count_change  = 9   ( 8.3%)
```

Every edit inside the list cap-trips: the WHOLE buffer is one
loose List per CommonMark §5.2, so every row has `lazy_depth == 1`,
no blank row qualifies as a reset boundary, and the `expand_to_reset_boundary`
widener falls all the way out to the sentinels `[0, lines.len()]`.
The `widen_to_safe` fallback also cap-trips because `ListMarker` /
`ListContinuation` are not in `is_safe_boundary`.

Same shape on `blockquotes_lazy.md` (59% lazy_depth rejects) and
`indented_code_multichunk.md` (32% kind_guard rejects).

The current full-rebuild cost is acceptable at the measured size
(`bench_full_view_update_heavy_lists_571_typing` = 493 µs, ≈ 3 % of
a 60-Hz typing budget) but degrades with list length. A 5000-item
shopping list or daily-log file would push past the budget.

The underlying observation: a row `r` between two list items is
NOT a parse-state reset point in the "fresh parse equivalence"
sense (the slice would start a new list, not continue the parent's
list), BUT the rendered output and per-row Element counts are
identical because every item produces the same `ListMarker` /
`ListContinuation` kinds regardless of whether it's "item 3 of
parent-list" or "item 1 of slice-list". The same identity holds
for blockquote paragraph breaks and indented-code multi-chunks.

## What Changes

Add a `Vec<usize>` of **intra-construct reset boundaries** to
`ParsedBuffer` alongside the existing `reset_boundaries`. These
are rows where pulldown emits `End(Item)` / `End(BlockQuote)`
boundaries that:

- Are NOT true parse-state resets (the surrounding lazy construct
  is still open at that row).
- ARE rendered-output-equivalent across splice (splicing across
  one preserves per-row `kinds`, `elements.len()`, and
  `content_vis`).

The hybrid widener tries them in order:

1. `expand_to_reset_boundary(reset_boundaries, ...)` — strict
   parse-state reset. Provably equivalent. No verify needed.
2. `expand_to_reset_boundary(intra_construct_boundaries, ...)` —
   rendered-output equivalent. Splice succeeds but the
   metadata-side `reset_boundaries` and `lazy_depth` may diverge
   from a fresh parse; the splice updates both fields from the
   slice's view, and the post-slice verify (re-enabled for this
   path) guards correctness during the proof-out period.
3. `widen_to_safe(...)` — last-resort heuristic. Existing fallback.

After 100k+ proptest soak + a release cycle with the verify on,
demote the verify on path 2 like we did on path 1.

## Capabilities

### Modified Capabilities

- `editor-rendering`: incremental splice now succeeds on
  `heavy_lists_loose` and `blockquotes_lazy` shapes that
  currently cap-trip. Same observable output, much lower
  per-keystroke latency on big lists.

## Impact

- **`markdown.rs::ParsedBuffer`**: new `intra_construct_boundaries:
  Vec<usize>` field. Populated during the existing pulldown event
  walk by recording `End(Item)` and `End(BlockQuote)` rows when
  the enclosing construct is itself lazy-continuable.
- **`view.rs::try_incremental_parse`**: hybrid widener gains a
  second `expand_to_reset_boundary` attempt against the new field
  before falling back to `widen_to_safe`. Verify temporarily
  re-enabled in release for this path.
- **`splice`**: merges the new field. Drops parent intra-construct
  boundaries inside the spliced range; shifts slice's by
  `range.start`.
- **Tests**: existing v2 proptest reused; add a `loose_list`-shaped
  buffer strategy targeting the 500-item edit case.

## Performance impact

- Adds one `Vec<usize>` per `ParsedBuffer::parse` (≈ rows / 7
  capacity for typical lists, ≈ 200 bytes on a 500-item list).
- Saves a full rebuild on every keystroke inside a list/blockquote
  that was previously cap-tripping.
- `bench_full_view_update_heavy_lists_571_typing` should drop from
  ~493 µs to single-digit µs (the splice path's typical cost) on
  buffers where the new boundaries hit.

## Open questions

Resolved as part of PR 1 (dormant tracking) before PR 2 depends on
the semantics. Each question maps to a concrete task in `tasks.md`:

- Q1 — Pulldown's `End(Item)` range.end: does it land on the row
  AFTER the item's last content row, the way other Ends do? The v2
  `byte_to_row_col_unclamped` fix may need to apply here too.
  → **task §1.7** (targeted unit tests for EOF / blank-after /
  item-after cases).
- Q2 — Tight-list densification: an intra-construct boundary at
  every item end would double the `Vec<usize>` size. → **task §1.3**
  with the precise `gap < 2` heuristic + **task §2.2** assertion +
  **task §4.3** tight-list proptest.
- Q3 — Ordered-list start-number leakage: does the start number
  (`1.` vs `2.`) leak into per-row `Element` output? If yes,
  intra-construct boundaries for ordered lists must be disallowed.
  → **task §1.8** (slice-vs-parent `elements` equality test).
- Q4 — Does `Tag::Item` ever lazy-continue across blanks the way the
  containing `Tag::List` does? Proptest the
  `["- a", "", "  cont", "- b"]` shape before assuming yes.
  → **task §1.9** (proptest + record finding in design.md;
  adjust `lazy_construct_stack` push/pop if needed).
- Q5 (surfaced during review, NOT in original proposal) — the
  `lazy_depth[row±1] > 0` bail at `view.rs::try_incremental_parse`
  fires BEFORE the widener stage and is the dominant rejector on
  `heavy_lists_loose.md` (86.2% per dump metrics). Without
  relaxing this guard, the new boundary set is dead code on the
  target shape. → **task §3.0** (conditional bail under the
  marker-flip-free / kinds-list-or-blockquote / boundary-nearby
  conditions).
