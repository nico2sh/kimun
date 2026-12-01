# Design — Intra-construct reset boundaries

## What "rendered-output equivalent" means

A row `b` is a **strict reset boundary** if
`parse(&lines[b..j]).{kinds, lines, lazy_depth, reset_boundaries}`
equals `parse(&lines)[b..j]` for every later boundary `j`. The
existing `reset_boundaries` field guarantees this — at a blank row
with `lazy_depth == 0` pulldown's parser state is provably reset.

A row `b` is a **rendered-output reset boundary** if
`parse(&lines[b..j]).{kinds, lines.elements.len, lines.content_vis}`
equals `parse(&lines)[b..j]`'s, but `lazy_depth` and
`reset_boundaries` may disagree. The slice produces a "new" lazy
construct whose Element output per row is identical to the parent's
"continued" lazy construct.

The new field captures these weaker boundaries. They are safe to
splice across in the sense that the rendered editor output stays
correct — the only divergence is in the metadata fields the splice
itself updates from the slice.

## What rows qualify

| Pulldown event | Container | Qualifies? | Why |
|-|-|-|-|
| `End(Item)` | inside `List(_)` | YES | Per-row classification (`ListMarker`/`ListContinuation`) and Element output are identical whether the item is "item N of parent's list" or "item 1 of slice's list". |
| `End(BlockQuote)` (mid-buffer) | top-level | YES | The blockquote element's per-row range is what matters; splicing across the End row preserves all per-row kinds. |
| `End(BlockQuote)` paragraph break inside | inside another BlockQuote | NO | Nesting metadata matters for indent depth; tightening would need separate proof. |
| `End(CodeBlock(Indented))` | top-level | UNDEFINED | §4.4 multi-chunk: pulldown reports one End at the buffer end. No intermediate boundary candidate. |
| `End(HtmlBlock)` | top-level | NO | HTML block boundaries depend on the closing tag; mid-block splicing rarely safe. |
| Tight `Item` rows (no blank between) | inside `List(_)` | maybe — heuristic | Adding one boundary per item inflates the `Vec<usize>` to `O(n)`. Limit to "items separated by at least one blank or one indented continuation row" to keep the set sparse. |

## Tracking shape

During `ParsedBuffer::parse`'s existing pulldown event walk, push
to a new `intra_delta` accumulator parallel to `lazy_delta`:

```rust
let mut intra_construct_boundaries: Vec<usize> = Vec::new();

for (event, range) in parser.into_offset_iter() {
    // ... existing lazy_delta walk ...

    match &event {
        Event::End(TagEnd::Item) if inside_lazy_list => {
            let (er, _) = byte_to_row_col_unclamped(range.end, lines, &line_starts);
            let row = er.min(lines.len());
            // Heuristic: only register if at least the next row is a
            // blank or a ListContinuation, keeping the boundary set
            // sparse for tight lists.
            if is_sparse_candidate(row, &kinds_so_far) {
                intra_construct_boundaries.push(row);
            }
        }
        Event::End(TagEnd::BlockQuote(_)) if !inside_another_blockquote => {
            let (er, _) = byte_to_row_col_unclamped(range.end, lines, &line_starts);
            intra_construct_boundaries.push(er.min(lines.len()));
        }
        _ => {}
    }
}

intra_construct_boundaries.sort_unstable();
intra_construct_boundaries.dedup();
```

`inside_lazy_list` is tracked via a small stack alongside the
existing `indented_codeblock_open` flag.

## Boundary detection

The boundary set semantics:

- `reset_boundaries`: strict, no verify needed.
- `intra_construct_boundaries`: rendered-output, verify required
  until proof-out completes.

The widener tries strict first. Falls back to intra-construct.
Falls back to `widen_to_safe`. Falls back to full rebuild.

```rust
// Pseudocode for try_incremental_parse's widener stage:
let (widened, path) = if let WidenResult::Widened(r) =
    expand_to_reset_boundary(&self.parsed_buffer.reset_boundaries, ...)
{
    (r, SplicePath::Strict)
} else if let WidenResult::Widened(r) = expand_to_reset_boundary(
    &self.parsed_buffer.intra_construct_boundaries,
    ...,
) {
    (r, SplicePath::IntraConstruct)
} else if let WidenResult::Widened(r) = widen_to_safe(&self.parsed_buffer.kinds, ...) {
    (r, SplicePath::Heuristic)
} else {
    return METRICS.bail(BailReason::CapTrip);
};

let slice = ParsedBuffer::parse_range(lines, widened.clone());

// Verify applies on IntraConstruct + Heuristic in release until proof-out.
if !matches!(path, SplicePath::Strict) {
    for row in widened.clone() {
        // ... kinds / elements.len / content_vis equality check ...
    }
}
```

## Splice maintenance

`splice` extends to maintain `intra_construct_boundaries`:

```rust
// Drop parent boundaries strictly inside `range`.
let mut merged: Vec<usize> = self.intra_construct_boundaries
    .iter()
    .copied()
    .filter(|&b| b <= range.start || b >= range.end)
    .collect();
// Shift slice's by range.start and add.
for b in other.intra_construct_boundaries {
    merged.push(range.start + b);
}
merged.sort_unstable();
merged.dedup();
self.intra_construct_boundaries = merged;
```

No sentinel invariant — both `0` and `lines.len()` are already in
the strict `reset_boundaries` set.

## Migration path

Ships as **three PRs** (see `tasks.md` for the per-task split). The
phase numbers below map onto PR boundaries.

**PR 1 — dormant tracking** (`tasks.md` §1, §2, §7.3):

1. Land the new field + tracking. Widener still uses only strict
   boundaries; intra-construct is dormant.
2. Resolve open questions Q1, Q3, Q4 from `proposal.md` via
   targeted unit tests + the snapshot test against the eight
   `example/work/widener-stress/*.md` fixtures. The semantics
   verified here are what PR 2's correctness claims rest on.

**PR 2 — guard relax + widener activation** (`tasks.md` §3, §4,
§5, §7.1, §7.2):

3. **Relax the `lazy_depth[row±1] > 0` bail** in
   `view.rs::try_incremental_parse` (task §3.0). Without this the
   new boundary set is unreachable on `heavy_lists_loose.md` —
   dump metrics show 86.2% `full_lazy_depth` bails, all firing
   before the widener stage. The relaxation is conditional: only
   skip the bail when no marker flip / no blank-transition / old
   kinds ∈ {ListMarker, ListContinuation, Blockquote, Plain} /
   intra-construct boundary within `MAX_INCREMENTAL_LINES`.
4. Switch widener to try intra-construct after strict. Add
   `SplicePath::IntraConstruct` discriminant. Keep the verify on
   for the new path in release. Re-soak.
5. Add a v3-specific proptest case targeting `["- a", "- b", ...,
   "- z"]` shaped buffers + single-char edits inside items, plus
   blockquote and tight-list variants. 100k+ at
   `KIMUN_VIEW_VERIFY_INCREMENTAL=1`. Expect zero divergences.
6. Bench `bench_full_view_update_heavy_lists_571_typing`. Expect
   drop from ~493 µs to single-digit µs. Add
   `bench_full_view_update_blockquotes_400_typing`. Re-run all
   existing `editor_parse` benches: confirm no regression.

**PR 3 — verify demotion** (`tasks.md` §6, one release after PR 2):

7. After ≥1500 attempts across ≥6 shapes with zero verify hits
   in dogfooding metrics (mirror of the v2 phase-7 threshold),
   demote the intra-construct verify to debug-only behind
   `KIMUN_VIEW_VERIFY_INCREMENTAL=1`.

**Stretch (not gated to a PR):** the same shape applies to tight
blockquotes (`["> a", "> b", "> c"]` edited inside content) and
could lift `blockquotes_lazy` from 33 % to ≥ 80 % incremental;
covered by PR 2's blockquote proptest + bench.

Each PR independently shippable + revertible. PR 1 has zero
behavioral change so it's safe to merge speculatively. PR 2
carries the correctness risk (guard relax + new widener path);
verify-in-release is its safety net. PR 3 is the metrics-driven
cleanup — same template as the v2 phase 7 demotion.

## Empirical findings from PR 1 probes

Resolved during PR 1 implementation; locked in by the
`probe_*` / `end_item_*` tests in `parsed_buffer.rs`.

- **Q1 (`End(Item)` `range.end` semantics)**: pulldown lands
  `range.end` on the row immediately AFTER the item's last content
  row, INCLUDING any lazy-continuation rows. Concretely:
  - `["- a"]` (item at EOF): `range.end` is past-EOF →
    `byte_to_row_col_unclamped` returns `(lines.len(), 0)`. We skip
    via the past-EOF guard in `push_intra_boundary` (the sentinel
    is already in `reset_boundaries`).
  - `["- a", "- b"]` (item followed by another item):
    `range.end` lands on row 1 (start of "- b").
  - `["- a", "", "- b"]` (item followed by blank then item):
    `range.end` lands on row **2** (start of "- b") — the
    intervening blank is INCLUDED in Item "a"'s range as the
    loose-list separator. The boundary is therefore at row 2,
    NOT row 1.
- **Q3 (ordered-list start-number leakage)**: confirmed safe.
  Parsing `["1. a", "2. b"]` as a whole vs slicing `[1..2]` (which
  parses as `["2. b"]` standalone, a list starting at number 2)
  produces identical per-row `kinds`, `content_vis`, and
  `elements.len()`. Start number does NOT leak into per-row Element
  output, so ordered-list items qualify as intra-construct
  boundaries.
- **Q4 (`Tag::Item` lazy-continuation across blanks)**: confirmed.
  `["- a", "", "  cont", "- b"]` emits a single `End(Item)` for "a"
  at row 3 (start of "- b"); the blank + indented continuation are
  inside Item "a"'s range. `lazy_depth` stays `[1, 1, 1, 1]` across
  the buffer. The `lazy_construct_stack` tracks only `Tag::List` and
  `Tag::BlockQuote` (not `Tag::Item`); this is correct because the
  outer List remains open across the blank, which is the condition
  the stack is checking. No adjustment to push/pop logic needed.

## Risk + mitigation

| Risk | Mitigation |
|-|-|
| Tight-list densification of `intra_construct_boundaries` (O(n) entries on a 5000-item list) | Sparse heuristic in tracker; minimum row gap between consecutive boundaries; `Vec<usize>` is small enough that even worst-case is < 80 KB. |
| Slice's local parse classifies a list item differently from parent (e.g. ordered-list `1.` becomes `1)` at slice boundary) | Proptest with mixed marker styles + the verify loop on the new path catches it. |
| Pulldown's `End(Item)` `range.end` semantics inconsistent with our offset assumptions | Apply the v2 `byte_to_row_col_unclamped` fix; add targeted unit tests for `End(Item)` row mapping. |
| Verify hit rate on the new path stays non-zero indefinitely | Don't demote — keep the verify as the correctness mechanism. Same trade-off as `widen_to_safe`. |

## Non-goals

- Loose-list-merge across blank lines (the `incremental_matches_full_for_lazy_continuation_buffers`
  proptest case from v2): NOT covered by this change. Loose-list
  merge requires understanding the surrounding list-identity, which
  the intra-construct boundary explicitly disclaims.
- IndentedCode multi-chunk: §4.4 doesn't expose intermediate
  Events; no boundary candidate.
- HtmlBlock incremental: blocks depend on close tags, not safe to
  splice mid-block.
