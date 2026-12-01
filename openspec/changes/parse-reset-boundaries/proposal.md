# First-class parse-reset boundaries in `ParsedBuffer`

## Why

`try_incremental_parse` (view.rs:336+) currently maintains the
"can-this-edit-stay-incremental" invariant through a four-layer escape
hatch tower:

1. **Cursor-row fast path** in `compute_damage_range` (trusts the
   cursor hint).
2. **`widen_to_safe`** — walks up/down from the damaged range to
   syntactic safe boundaries derived from `LineConstructKind`.
3. **Structural-marker pre-guard** — re-runs `looks_like_fence_marker`
   / `looks_like_setext_underline` / `looks_like_indented_code` /
   `looks_like_html_block_opener` on each damaged row to catch
   transitions widening cannot bound.
4. **Undamaged-row post-verification** — re-parses the widened slice
   and compares kinds / element count / `content_vis` of each
   undamaged row against the pre-edit `ParsedBuffer`, falling back to
   full parse on mismatch.

Each layer was added because the prior one missed cases:

- `f4c4726d perf(editor): explicit tests for G1 (nested list)…`
- `33b76c17 perf(editor): structural-marker fallback…`
- `827a56a7 perf(editor): fix widen_up over-pull across blank-separated lists`
- `f1e9faa2 perf(editor): incremental rendered_cache rebuild on text changes`

This review (`incremental-parsed-buffer`) found a *fifth* gap: the
structural-marker guard missed IndentedCode and HtmlBlock transitions.
The fix (see commit on this branch) is in the same shape — add two
more `looks_like_*` helpers. It is correct, but the underlying issue
is that the view layer is **re-deriving** what counts as a parse-state
reset point from the line text, parallel to (and possibly out of sync
with) what `ParsedBuffer::parse` actually decided. Pulldown-cmark is
the source of truth; the syntactic helpers are an approximation.

The undamaged-row post-verification (view.rs:404-418) is the
correctness backstop. It is also the proof that the prior layers are
incomplete: if widening were provably-equivalent, the verification
would be unnecessary.

## What Changes

Promote "is this row a parse-state reset point" to a first-class
output of `ParsedBuffer::parse`.

Define `pub struct ParsedBuffer { lines, kinds, reset_boundaries }`
where `reset_boundaries: Vec<usize>` lists row indices `i` such that
`parse(&lines[i..j])` and `&parse(&lines)[i..j]` produce
byte-identical `ParsedLine` and `LineConstructKind` outputs for every
`j` that is also a reset boundary.

Reset boundaries are derived during the same pulldown-cmark event walk
that already populates `kinds` — every `Event::End(Tag::Paragraph |
List | CodeBlock | BlockQuote | HtmlBlock | …)` whose end row is
followed by a Blank or EOF marks the next row as a boundary.

Once `ParsedBuffer` exposes its own reset boundaries:

- `widen_to_safe` becomes "expand `damaged` to the nearest reset
  boundary on each side". The damaged range is then **provably**
  equivalent to a fresh parse — by definition of reset boundary.
- The structural-marker pre-guard goes away entirely (any
  reset-boundary-preserving edit is in-scope; any boundary-shifting
  edit is signalled by `looks_like_*` ↔ `kinds` divergence, but the
  widener already produced the right range).
- The undamaged-row post-verification becomes a debug-only
  correctness assertion (kept under `KIMUN_VIEW_VERIFY_INCREMENTAL`,
  gone from release builds).

## Capabilities

### Modified Capabilities

- `editor-rendering`: no observable behavior change; the verification
  cost moves entirely to debug builds.

## Impact

- **TUI editor**: `view.rs` loses the structural-marker guard (~25
  lines) and the undamaged-row verification (~15 lines in release).
  `parse_incremental.rs` gains a `reset_boundaries` field and the
  walk that populates it (~30 lines in the existing pulldown pass).
- **Tests**: existing structural-marker tests fold into reset-boundary
  property tests via the same proptest harness.
- **Performance**: removes the per-edit Vec<bool> equality checks on
  every widened row in release. Estimated 3–10µs/keystroke saving on
  successful incremental edits.

## Performance impact

Saves the undamaged-row verification cost on every happy-path
keystroke. Adds a small constant during `ParsedBuffer::parse` to
record the boundary set. Net win on every successful incremental
edit; negligible cost on full rebuilds.

## Status summary

- **v1 shipped**: `reset_boundaries` field on `ParsedBuffer`,
  `expand_to_reset_boundary` function in `parse_incremental.rs`,
  proptest harness `incremental_property.rs`.
- **v1 deferred to v2** (see
  `parse-reset-boundaries-v2/proposal.md`): switching
  `try_incremental_parse` to the new widener, removing the
  structural-marker guards, demoting the post-slice verify. v1's
  boundary detector (`depth==0 + Blank`) missed pulldown's
  IndentedCode-inside-blockquote lazy extension, so v1 left
  `widen_to_safe` in the hot path.
- **v2 shipped (hybrid widener)**: lazy-depth-aware boundary
  detector, new structural-marker guard tied to
  `lazy_depth[row±1] > 0` plus a blank↔non-blank transition guard.
  `try_incremental_parse` now tries `expand_to_reset_boundary`
  first; on a cap-trip fall-back, it uses `widen_to_safe` with the
  v1 looks_like_* guards + post-slice verify. The fast path skips
  the verify in release (provably equivalent); the fallback path
  keeps it.
- **Spec amendments folded during v2**:
  - `lazy_depth_open_blockquote_extends_through_blanks` test in
    v2/tasks.md was inverted relative to CommonMark §5.1 (blanks
    DO end blockquotes); test was corrected and renamed to
    `lazy_depth_blockquote_closes_at_first_blank`.
  - Phase 5 widener switch turned out to regress no-blank long
    buffers (e.g. the editor_parse bench's 5000 paragraph lines)
    because their `reset_boundaries` collapse to `[0, lines_len]`
    and trip the cap. Switched to the hybrid widener instead.
  - Phases 6 and 7 effectively no-op: hybrid widener's fallback
    path requires the `looks_like_*` guards + post-slice verify
    for correctness on no-blank buffers, so neither can be
    removed.
- **Still open**: deleting `widen_to_safe` + `widen_up` +
  `widen_down` was scheduled for "one release cycle after v2
  ships" but is now blocked by the hybrid widener design.
