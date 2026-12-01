> **CLOSED — Abandoned.** Two bench rounds proved `tree-sitter-md` is unsuitable for kimun's editor parse:
> - With `MarkdownParser` (eager inline): 358 ms / incremental edit on 5 000 lines.
> - With raw `tree_sitter::Parser` + block grammar only: 178 ms full parse, 167 ms incremental.
>
> Pulldown's full parse on the same buffer is 7.74 ms (25× faster than block-only tree-sitter). The "incremental" reparse via `tree.edit` + `parse(_, Some(prev))` does not benefit meaningfully — block-only incremental ≈ block-only full. Tree-sitter-md's grammar is not optimised for incremental reparse at this scale.
>
> The successor change `treesitter-editor-lazy-inline` (block-only + lazy per-block inline) was also killed by the second bench round.
>
> **Replacement work:** see `openspec/changes/incremental-parsed-buffer/` — the original widen-and-damage approach on pulldown is now the path forward.
>
> What ships from this investigation: bench harness, render-output snapshot net (37 cases), `EditorTree` + `lines_diff_to_input_edit` modules + 26 unit tests (pub-but-unused — kept for documentation; will be removed in a follow-up cleanup).

## Why

Today's TUI markdown editor runs **three full-buffer pulldown-cmark passes** on every text-mutating frame:

1. `ParsedBuffer::parse(lines)` in `view.rs:93` → per-line elements + content visibility mask.
2. `compute_fence_ranges(lines)` in `view.rs:92` → fenced-code-block line ranges (a separate scan, despite the data being available from pass 1).
3. `ExclusionZones::from_text(text)` in `autocomplete/controller.rs:277` → no-trigger zones for autocomplete.

Cost is linear in buffer size: ≈ 5–20 ms per keystroke on a 5 000-line buffer — measurable as typing lag.

A prior openspec change (`incremental-parsed-buffer`) proposed a widen-and-damage scheme on top of pulldown-cmark. That change is **not implemented**: the bench file at `tui/benches/editor_parse.rs` references types (`parse_incremental` module, `compute_damage_range`, `widen_to_safe`, `WidenResult`, `ParsedBuffer::parse_range`, `ParsedBuffer::splice`, `ParsedBuffer.kinds`) that do not exist in the source tree, and `cargo check -p kimun-notes --benches` currently fails to compile. Building the prior change with pulldown-cmark would deliver part of the perf win but defer the larger refactor; this change instead lands a single architectural shift to `tree-sitter` with the `tree-sitter-md` grammar, which **already provides incrementality natively** and collapses all three passes above into one persisted `Tree`.

The goal is performant + maintainable + easy-to-read code with the editor's job (display + edit markdown correctly) as the only success criterion. The non-goal is incremental anything-else (word wrap, indexer, ropey buffer) — those stay as today.

## What Changes

- **Add `tree-sitter` + `tree-sitter-md`** to `tui/Cargo.toml` as exact-pinned deps. **Remove `pulldown-cmark`** from `tui/Cargo.toml` once the swap is complete. `pulldown-cmark` stays in the workspace `Cargo.toml` for `core`.
- **New `tui/src/components/text_editor/treesitter_parser.rs`**: owns `EditorTree { parser, inline_parser, tree, source: Vec<u8>, line_offsets: Vec<usize> }`, plus `apply_edit`, `parse_full`, `node_at_byte`, `ancestors`, `walk_blocks`, and per-row span derivation helpers used by the renderer. Single source of truth for syntax classification.
- **New `tui/src/components/text_editor/highlights.scm`**: embedded `tree-sitter` query asset (loaded via `include_str!`) mapping node kinds to highlight capture names.
- **New `tui/src/components/text_editor/parse_incremental.rs`** (small): `lines_diff_to_input_edit(old, new, cursor_row_hint) -> Option<InputEdit>`. Returns `None` to force a full reparse for cases the diff cannot represent as a single contiguous edit.
- **BREAKING (TUI editor internals only)** `markdown.rs` is significantly slimmed:
  - `ParsedBuffer` (unit struct, `parse(lines) -> Vec<ParsedLine>`) — **deleted**.
  - `ParsedLine`, `Element`, `ElementKind`, `ImagePlaceholder`, `LineConstructKind` — **deleted** (no other crate references them).
  - `MarkdownSpanner` — **rewritten** as free functions over `&EditorTree` + row index. Same public call sites (`visible_positions_with`, `render_with`, `rendered_cursor_col_with`), different bodies that walk the tree and run a `QueryCursor` scoped to the row's byte range. Hashtag detection moves to a tree-text post-filter (the existing hashtag regex against `text` captures, gated by an ancestor walk that rejects code/link/HTML contexts).
- **`view.rs`** field rewrite: drop `parsed_cache: Vec<ParsedLine>`, drop `fence_ranges: Vec<Range<usize>>`, drop `compute_fence_ranges`. Add `editor_tree: EditorTree`. Gate 1 calls `lines_diff_to_input_edit` then `editor_tree.apply_edit` or `parse_full`. Gate 2's `rendered_cache` rebuild reads from the tree, not from `ParsedLine`s. Gate 0 (revision-gated short-circuit) is preserved unchanged.
- **`autocomplete/trigger.rs`** signature change: `detect_trigger_with_zones`'s `zones: Option<&ExclusionZones>` becomes `tree: Option<&EditorTree>`. Body becomes one `node_at_byte` + ancestor walk + the existing regex against the current line up to the cursor. Public behaviour preserved for every trigger test.
- **`autocomplete/controller.rs`**: drop the `ExclusionZones` value from `cached_text: Option<(u64, String, ExclusionZones)>` — the editor mode no longer needs it. `ExclusionZones::from_text` is no longer called from the editor's typing path. Per-revision gating preserved.
- **`autocomplete/host.rs`**: add an accessor so the controller can fetch the editor's `EditorTree` reference at trigger-check time.
- **Test rewrite**: the 8+ structural `parse_line_*` / `parse_buffer_*` tests in `markdown.rs` are deleted along with `ParsedLine`. **Replaced** by render-output snapshot tests covering the same input strings, asserting on serialised `Vec<Span>` per visual row. Snapshot tool: `insta` (added to dev-deps if not already present). `trigger.rs` tests are kept and migrated to supply an `EditorTree` instead of zones.
- **Bench repair**: `tui/benches/editor_parse.rs` currently does not compile. As migration step 1 it is rewired to the post-change API (and the broken `parse_incremental::*` references removed). Targets are tightened — see `design.md`.
- **Mark the prior `incremental-parsed-buffer` openspec change as superseded** by this one; the widen/damage approach is never built.

## Capabilities

### New Capabilities
- `treesitter-editor-parser`: the persisted `tree-sitter` markdown parser, `EditorTree` API, and `InputEdit` translation that back both the editor renderer and the autocomplete trigger detector. Owns the perf contract.

### Modified Capabilities
- (None — no `openspec/specs/` files exist yet; this is the first capability declared.)

## Impact

- **TUI editor** (`tui/src/components/text_editor/`):
  - `treesitter_parser.rs` *(new)*, `highlights.scm` *(new)*, `parse_incremental.rs` *(new, narrow)*.
  - `markdown.rs`: ~1900 → ~600 lines (drops the pulldown event-walk, the `ParsedBuffer` derivation, the per-line element splitter, the structural test suite).
  - `view.rs`: drops `parsed_cache`, `fence_ranges`, `compute_fence_ranges`, two release guards. ~660 → ~500 lines.
- **TUI autocomplete** (`tui/src/components/autocomplete/`):
  - `trigger.rs`: signature + body change; tests migrated.
  - `controller.rs`: `cached_text` tuple loses its `ExclusionZones` slot; one less full-text parse per cache invalidation.
  - `host.rs`: small accessor added.
- **Core** (`core/`): **no change**. `ExclusionZones` and `content_extractor.rs` stay as-is — they are used by indexing, link extraction, and the search-box's non-editor caller; their cost is irrelevant to typing latency.
- **Dependencies**: `tui/Cargo.toml` gains `tree-sitter` and `tree-sitter-md` (exact-version pin), loses `pulldown-cmark`. Workspace `Cargo.toml` unchanged.
- **Bench harness**: the existing `editor_parse.rs` is repaired in step 1, then expanded with `bench_incremental_newline_insert_5000_lines` and `bench_autocomplete_trigger_at_cursor`. Tightened targets per `design.md`.
- **No user-visible behaviour change**: rendered output, autocomplete trigger semantics, and keybindings are byte-identical (render-output snapshots are the contract). The change is internal architecture + perf.
- **Build matrix**: CI must continue to pass on Linux, macOS, and Windows. `tree-sitter-md` ships a C parser; Windows MSVC is the highest-risk target — verified before step 3 lands.
