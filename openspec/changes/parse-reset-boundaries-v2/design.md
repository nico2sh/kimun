# Design — Lazy-depth-aware reset-boundary detector

## What "lazy-continuable" means here

A pulldown event-stream construct is **lazy-continuable** if its
parser state can extend across blank rows according to CommonMark.
The set:

| Construct | Lazy across blanks? | Reason |
|-----------|---------------------|--------|
| `Tag::List(_)` | yes | §5.2 loose list continuation |
| `Tag::BlockQuote(_)` | yes | §5.1 paragraph continuation |
| `Tag::CodeBlock(Indented)` | yes | §4.4 multi-chunk |
| `Tag::CodeBlock(Fenced)` | NO | explicit closing fence required |
| `Tag::HtmlBlock` (types 1,2,6,7) | yes | §4.6 |
| `Tag::HtmlBlock` (types 3,4,5) | NO | terminator on same row |
| `Tag::Paragraph` | NO | blank ends paragraph |
| `Tag::Heading { .. }` | NO | single-row construct |
| `Tag::Item` | (already excluded — counted via parent List) | |

Pulldown's `Tag::HtmlBlock` does NOT distinguish the 7 types in its
public API. Conservative choice: treat ALL `HtmlBlock`s as
lazy-continuable. Over-conservatism produces unnecessary full
rebuilds — never silent miscompilation.

Pulldown's `Tag::CodeBlock` carries `CodeBlockKind::{Indented,
Fenced(_)}` — match on that to include only Indented in lazy depth.

## Tracking shape

Single forward pass during the existing pulldown event walk:

```rust
// Per-row delta of lazy-depth; resolved by prefix sum after the walk.
let mut lazy_delta: Vec<i32> = vec![0; lines.len() + 1];

for (event, range) in parser.into_offset_iter() {
    let (sr, _) = byte_to_row_col(range.start, ...);
    let (er, _) = byte_to_row_col(range.end, ...);
    match &event {
        Event::Start(tag) if is_lazy_continuable(tag) => {
            if sr < lazy_delta.len() {
                lazy_delta[sr] += 1;
            }
        }
        Event::End(tag_end) if is_lazy_continuable_end(tag_end) => {
            let drop_at = er.min(lines.len());
            if drop_at < lazy_delta.len() {
                lazy_delta[drop_at] -= 1;
            }
        }
        _ => {}
    }
    // ... existing event handling ...
}

// Prefix-sum: row-start lazy_depth.
let mut lazy_depth: Vec<u32> = Vec::with_capacity(lines.len());
let mut depth = 0i32;
for r in 0..lines.len() {
    depth += lazy_delta[r];
    debug_assert!(depth >= 0, "lazy_depth went negative at row {r}");
    lazy_depth.push(depth as u32);
}
```

Mirror of v1's depth-prefix-sum, restricted to lazy-continuable
tags. Same `er` semantics: pulldown's `range.end` lands in the row
AFTER the block's content, so `drop_at = er` (no `+1`).

## Boundary detection

```rust
for r in 0..lines.len() {
    if lazy_depth[r] == 0 && kinds[r] == LineConstructKind::Blank {
        reset_boundaries.push(r);
    }
}
reset_boundaries.push(0);
reset_boundaries.push(lines.len());
reset_boundaries.sort_unstable();
reset_boundaries.dedup();
```

Same shape as v1; one substitution (`depth` → `lazy_depth`).

## Structural-marker guard extension

In `try_incremental_parse`, before calling `expand_to_reset_boundary`:

```rust
for row in damaged.clone() {
    // ... existing FenceMarker / SetextUnderline / IndentedCode /
    // HtmlBlock kind + looks_like_* guards (transitional — see §
    // below) ...

    // V2 addition: an edit at a row that was INSIDE an open
    // lazy-continuable block can open or close that block in ways
    // the splice can't represent. Fall back to full parse.
    if self.parsed_buffer.lazy_depth[row] > 0 {
        return None;
    }
}
```

This is the lazy-depth equivalent of the v1 spec's
"FenceMarker old_kind" guard, generalised. Conservative: any edit
inside any lazy-continuable block triggers full rebuild.

Combined with the conservative HtmlBlock-types choice, this guard
will full-rebuild more often than strictly necessary. The
proptest harness's "successful incremental rate" metric should
stay >50% on the realistic-prose buffer corpus; below that, narrow
the over-trigger.

## Transitional state: keep the `looks_like_*` guards

The four `looks_like_fence_marker` / `looks_like_setext_underline`
/ `looks_like_indented_code` / `looks_like_html_block_opener`
guards stay during v2 development. They catch edits that
TRANSITION a row's structural role even when the row's pre-edit
lazy_depth was 0 (e.g. typing 4 spaces in front of a Plain row at
depth 0 turns it into IndentedCode that lazy-extends downward).

Once v2's lazy_depth-aware structural guard is proven correct
under proptest, audit the four `looks_like_*` checks and remove
those subsumed by lazy_depth. Likely remaining: the FenceMarker /
SetextUnderline transition checks (these don't add to lazy_depth
but DO restructure the surrounding parse).

## Migration path

1. Land lazy_depth tracking + structural guard extension. **Do not
   switch the widener.** The new field is dormant until §2.
2. Proptest at ≥100k cases with `KIMUN_VIEW_VERIFY_INCREMENTAL=1`
   and the guard active. Confirm zero divergences with the v1 test
   suite AND v2-specific tests for IndentedCode-inside-blockquote
   and friends.
3. Switch `try_incremental_parse` to `expand_to_reset_boundary`.
   Re-run proptest. Bench `compute_damage_range`,
   `full_view_update_incremental`, `full_view_update_backspace`.
4. Audit the four `looks_like_*` guards; remove those subsumed by
   lazy_depth. Re-run proptest after each removal.
5. Demote the post-slice undamaged-row verify to
   `cfg(debug_assertions) + verify_incremental_enabled()`.
6. (Later, separate change) Delete `widen_to_safe`, `widen_up`,
   `widen_down`, and the structural-marker guards after one
   release cycle of stable v2 operation.

Each step is independently shippable and proptest-gated.

## Risk + mitigation

| Risk | Mitigation |
|------|------------|
| Pulldown changes how it classifies an HTML block / blockquote across versions | Pin to the pulldown version we test; proptest catches regressions during dependency bumps |
| `is_lazy_continuable` set is incomplete | Conservative starting point includes everything plausibly lazy; tighten only after proptest evidence |
| Bench regression on full-rebuild path due to extra Vec<u32> allocation | ~20KB alloc per full parse; measured at < 1% of full-parse cost. Re-bench to confirm |
| Over-conservative guard triggers full rebuild too often | Track "successful incremental rate" metric. If <50% on realistic prose, narrow the guard |

## Open questions

- **pulldown's `HtmlBlock` type discrimination**: does `pulldown_cmark::Tag::HtmlBlock` or the surrounding event stream carry enough info to tell type-1/2/6/7 from 3/4/5? Investigate before locking in the conservative all-lazy choice.
- **Setext underline interplay**: `Event::End(Heading)` fires on the underline row for setext headings. Does this need any lazy_depth handling, or is the heading single-row enough to ignore? Add a dedicated proptest case.
- **List-item-inside-list-item nesting**: `Tag::List` opens on the outer list; nested items don't open more `List` tags. Counting outer List once should suffice — verify against pulldown's event stream.
