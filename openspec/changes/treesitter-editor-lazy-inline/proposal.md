> **CLOSED — Abandoned.** Block-only bench (added to `tui/benches/editor_parse.rs` during brainstorm):
>
> | Bench                                          | Median   | Spec target |
> |------------------------------------------------|----------|-------------|
> | `treesitter_block_only_full_parse_5000_lines`  | 178.86 ms| ≤ 5 ms      |
> | `treesitter_block_only_incremental_5000_lines` | 167.17 ms| ≤ 1 ms      |
>
> Tree-sitter-md's block grammar alone is 35–167× over budget. Dropping `MarkdownParser` does not help; the block grammar itself is the cost. Per-line: pulldown 1.4 µs/line, tree-sitter-md block 36 µs/line.
>
> The lazy-inline strategy proposed below assumed block parse was fast and only inline parsing was the problem. The bench shows that assumption is wrong.
>
> **Replacement work:** see `openspec/changes/incremental-parsed-buffer/` — the original widen-and-damage approach on pulldown is the path forward.

## Why

The prior `treesitter-editor-rendering` change scaffolded `EditorTree` + `lines_diff_to_input_edit` modules and benched them against the existing pulldown stack. Result (captured in that change's `post-bench.txt`):

| Bench                                             | Median   |
|---------------------------------------------------|----------|
| pulldown full parse (5 000-line baseline)         | 7.74 ms  |
| tree-sitter full parse (`MarkdownParser`)         | 348.83 ms|
| tree-sitter incremental edit (`apply_edit`)       | 358.07 ms|
| tree query at cursor (`is_in_kinds` + ancestors)  | 1.93 µs  |

`tree-sitter-md`'s `MarkdownParser` re-runs the inline grammar across every inline subtree on each reparse — ≈500 separate inline-parser invocations on the 5 000-line stress shape — so the cost is buffer-proportional rather than damage-proportional. Driving it per keystroke was 45× slower than pulldown. The prior change reverted the integration; the modules ship pub-but-unused.

The tree query itself is fast (1.93 µs per call). The blocker is the parse that must precede it. This change redesigns the parse strategy so the tree-sitter pipeline is fast enough to actually use, then re-lands the autocomplete + parsed-buffer swap that the prior change rolled back.

## What Changes

- **Replace `MarkdownParser` (block + eager inline) with raw `tree_sitter::Parser` (block grammar only) on the typing path.** Block-grammar reparse is O(damaged block) and finishes in single-digit milliseconds on the 5 000-line baseline. Inline content stays unparsed until a consumer (renderer or autocomplete check) actually needs span resolution for a specific row or byte range.
- **Lazy per-block inline parsing.** Add an `InlineParseCache` keyed by `(block_node_id, byte_range_hash)`. On demand (per visible row in `render`, or per cursor-position trigger check), look up the cache; cache miss runs the inline grammar over that block only and stores the result. Block edits invalidate the cache for affected blocks via `Tree::changed_ranges`.
- **Re-land the integrations the prior change reverted, on top of the new fast path:**
  - `MarkdownEditorView::editor_tree` field driven by `apply_edit` / `parse_full` per text-revision change.
  - `MarkdownSpanner` consumes the tree (block + lazily-parsed inline per row).
  - `ParsedBuffer::parse` derives `Vec<ParsedLine>` from the tree (or `ParsedBuffer` is deleted outright; design decides).
  - `autocomplete/trigger.rs` consults the tree via `node_at_byte` + ancestor walk; `ExclusionZones::from_text` removed from the editor typing path.
- **Tighten bench targets** per `design.md` in this change. The prior change's targets (≤ 0.5 ms incremental, ≤ 2 ms full view update) are reasserted once the lazy-inline strategy is in place.
- **Delete `ParsedBuffer` / `ParsedLine` / `Element` / `ElementKind` / `ImagePlaceholder` / `LineConstructKind`** and the pulldown dep from `tui/Cargo.toml` — same shape as the prior change's group 8.

## Capabilities

### New Capabilities
- (None new — extends `treesitter-editor-parser` from the prior change.)

### Modified Capabilities
- `treesitter-editor-parser`: parse-strategy switches from `MarkdownParser` (eager inline) to block-only + lazy per-block inline. Bench targets updated. All other contracts from the prior change carry over.

## Impact

- **TUI editor** (`tui/src/components/text_editor/`):
  - `treesitter_parser.rs`: `EditorTree` field `parser: MarkdownParser` → `parser: tree_sitter::Parser` (block grammar). New `inline_cache: HashMap<NodeId, Tree>` plus a `parse_inline_for(block_node) -> &Tree` accessor.
  - `markdown.rs`: rewrite (or delete + replace) as per prior change.
  - `view.rs`: editor_tree field re-introduced, driven per revision change. Spanner reads from tree.
- **TUI autocomplete** (`tui/src/components/autocomplete/`):
  - Trigger / controller / host: re-add the tree-consuming paths from the prior change (now fast enough to actually use).
- **Bench harness**: keep the existing tree-sitter benches; tighten targets after the lazy-inline implementation lands. Add a `bench_lazy_inline_first_render_row` to measure the cache-miss cost.
- **Dependencies**: pulldown-cmark removed from `tui/Cargo.toml` (same as prior change's group 8). `tree-sitter-md` `parser` feature may be dropped once `MarkdownParser` is no longer used.
- **No user-visible behaviour change**: render output, autocomplete trigger semantics, keybindings, and core all unchanged.
