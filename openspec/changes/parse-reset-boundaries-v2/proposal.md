# Lazy-depth-aware reset-boundary detector (v2)

**Status (2026-05-28):** shipped. Follow-up
[[intra-construct-reset-boundaries]] (v3) adds a second-tier
`intra_construct_boundaries` set populated from
`End(Item)` / `End(BlockQuote)` rows, plus a conditional relaxation
of v2's `lazy_depth[row±1] > 0` bail for `ListMarker` /
`ListContinuation` rows. The v3 widener becomes a three-tier chain
(strict → intra-construct → widen_to_safe) that unlocks incremental
typing inside loose lists (`heavy_lists_loose.md`: 493 µs → ~34 µs).

## Why

[[parse-reset-boundaries]] (v1) shipped the `reset_boundaries`
infrastructure on `ParsedBuffer` — field, `expand_to_reset_boundary`,
splice merge, proptest harness — but left `widen_to_safe` as the
production widener. Proptest at 10k+ iterations found v1's `depth==0
+ Blank` boundary detector misses pulldown's lazy-extension
constructs:

- CommonMark §4.4 **IndentedCode**: "An indented code block is
  composed of one or more indented chunks separated by blank lines"
  — blank rows inside don't end it. v1's detector marks them as
  boundaries; splicing across one diverges from a fresh parse.
- §5.1 **BlockQuote paragraph continuation** — non-`>`-prefixed
  lines continue an open paragraph inside a blockquote.
- §5.2 **Loose lists** lazy-continue across blanks when subsequent
  content is sufficiently indented.
- §4.6 **HtmlBlock types 1, 2, 6, 7** extend across blanks until
  their terminator pattern.

Worse, an EDIT can open a new lazy-continuable that didn't exist
pre-edit. Pushing `A` into `">     "` (blockquote with empty
content) → blockquote now contains an IndentedCode block that
extends through the post-edit blank rows below. Pre-edit boundaries
past that row become invalid.

## What Changes

Add a `lazy_depth: Vec<u32>` field to `ParsedBuffer` that counts
ONLY the lazy-continuable constructs open at each row's start. The
boundary detector becomes:

> Row `b` is a reset boundary iff `lazy_depth[b] == 0 AND kinds[b] == Blank`.

Plus a structural-marker guard extension: if a damaged row's
pre-edit `lazy_depth > 0`, force full rebuild — the edit could
restructure the open construct in ways the splice can't capture.

Once the detector is sound, complete the v1 deferred work:

- Switch `try_incremental_parse` to `expand_to_reset_boundary`.
- Remove the structural-marker pre-guard (lazy_depth + the
  fence/setext/indented_code/html_block guards from v1 subsume it).
- Demote the post-slice undamaged-row verification to a debug-only
  assertion gated by `KIMUN_VIEW_VERIFY_INCREMENTAL`.

## Capabilities

### Modified Capabilities

- `editor-rendering`: same observable behavior. Hot-path verify
  cost moves to debug builds (~5-15µs per successful incremental
  edit saved in release).

## Impact

- **`markdown.rs`**: `ParsedBuffer` gains `lazy_depth: Vec<u32>`
  (one u32 per row, ~20KB for a 5000-line buffer — same shape as
  `kinds`). The pulldown walk's existing depth-delta tracking
  splits into "all-blocks-depth" (unchanged use elsewhere if any)
  and "lazy-depth" (new field). Boundary post-pass changes from
  `depth==0` to `lazy_depth==0`.
- **`parse_incremental.rs`**: `expand_to_reset_boundary` unchanged.
- **`view.rs::try_incremental_parse`**: structural-marker pre-guard
  gains one new check (`pre_edit.lazy_depth[row] > 0`). Once stable
  the four `looks_like_*` checks AND the post-slice verify loop go
  away — net code reduction.
- **Tests**: v1's proptest reused. The IndentedCode-inside-blockquote
  case captured as a pinned regression seed. Add v2-specific tests
  for lazy_depth tracking (multi-blank inside blockquote/list/
  IndentedCode).

## Performance impact

- Adds one `Vec<u32>` allocation per full parse (~20KB for 5000
  lines; runs only on full rebuild path).
- Adds one match arm in the pulldown event walk (~no measurable
  cost; the walk already iterates events).
- Saves the post-slice verify loop on every successful incremental
  edit in release (~5-15µs per keystroke depending on widened
  range).
- Removes four `looks_like_*` linear scans per damaged row (~1-3µs
  per keystroke for typical edits).

Net: cheaper per-keystroke + cheaper code to maintain.
