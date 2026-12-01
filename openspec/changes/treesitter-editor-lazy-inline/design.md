## Context

The prior `treesitter-editor-rendering` change scaffolded `EditorTree` (one `MarkdownParser` + persisted `MarkdownTree`) and `lines_diff_to_input_edit`. Bench results (`openspec/changes/treesitter-editor-rendering/post-bench.txt`) showed `MarkdownParser::parse` costs ≈350 ms per call on a 5 000-line buffer because the wrapper iterates every block-level node and runs the inline grammar over each one — ≈500 inline parses per call for the stress shape. Both full parse and incremental edit hit the same wall; `MarkdownTree::edit` propagates the edit to every inline tree but the subsequent `parse_with_options` still re-walks each block.

Today (without integration):
- `MarkdownEditorView::update` still calls pulldown `ParsedBuffer::parse` per text-revision change (≈7.7 ms / 5 000 lines).
- `AutocompleteController` still calls pulldown `ExclusionZones::from_text` per text-revision change (similar cost).
- `EditorTree` + `lines_diff_to_input_edit` modules ship pub-but-unused in `tui/src/components/text_editor/`.
- Snapshot tests at `tui/tests/editor_render_snapshots.rs` lock the current pulldown spanner output as the byte-identity contract for any future swap.

Constraints (carried over from prior change):
- TUI editor public API (`update`, `render`) unchanged.
- Core (`core/`) unchanged. `ExclusionZones` stays for non-editor callers.
- Build matrix Linux + macOS + Windows must stay green.
- `tree-sitter-md` 0.5.3 grammars (`LANGUAGE` for block, `INLINE_LANGUAGE` for inline) are the parsers; we drop the `MarkdownParser` wrapper.

## Goals / Non-Goals

**Goals:**
- Drive `EditorTree`'s block-grammar parse per text-revision change in ≤ 5 ms / 5 000-line buffer (full reparse) and ≤ 1 ms / paragraph-interior incremental edit.
- Parse inline content lazily per block — first access of a block's inline tree pays the cost, subsequent accesses within the same revision are free.
- Re-land the view-side and autocomplete-side integrations the prior change reverted. Render snapshot tests must pass byte-identically (or be regenerated with explicit rationale per case).
- Delete `ParsedBuffer` / `ParsedLine` / `Element` / `ElementKind` / `ImagePlaceholder` / `LineConstructKind`. `MarkdownSpanner` consumes the tree directly.
- Remove `pulldown-cmark` from `tui/Cargo.toml`; core keeps its dep.
- Bench targets: full-view-update on single-char insert ≤ 2 ms; autocomplete trigger at cursor (with prebuilt tree) ≤ 50 µs; first-popup-open after text revision change ≤ 5 ms (single block reparse for the cursor row's enclosing block + tree query).

**Non-Goals:**
- Replacing `pulldown-cmark` in `core/`. Indexing path unchanged.
- Incremental `WordWrapLayout`. Stays full-rebuild.
- Switching the buffer model to a rope.
- Supporting markdown extensions beyond `tree-sitter-md` defaults.
- Hand-rolling a markdown grammar.

## Decisions

### Decision 1 — Drop `MarkdownParser`, use raw `tree_sitter::Parser` with the block grammar only

`EditorTree` becomes:

```rust
pub struct EditorTree {
    block_parser: tree_sitter::Parser,     // configured with tree_sitter_md::LANGUAGE
    inline_parser: tree_sitter::Parser,    // configured with tree_sitter_md::INLINE_LANGUAGE
    block_tree: Option<tree_sitter::Tree>,
    /// Inline subtrees keyed by their parent block node's id. Populated
    /// lazily on first query; invalidated en masse when the block tree
    /// reparses and changed_ranges indicates the parent block moved.
    inline_trees: std::collections::HashMap<usize, tree_sitter::Tree>,
    source: Vec<u8>,
    line_offsets: Vec<usize>,
}
```

`parse_full(lines)`:
1. Rebuild `source` + `line_offsets`.
2. `block_parser.parse(&source, None)` → block tree.
3. `inline_trees.clear()`.

`apply_edit(edit, lines)`:
1. Patch `source` + `line_offsets`.
2. `block_tree.edit(&edit)`.
3. `block_parser.parse(&source, Some(&previous_block_tree))`.
4. For each `range` in `block_tree.changed_ranges(previous_block_tree)`: invalidate any `inline_trees` entry whose stored block node's byte range overlapped. Specifically: walk the OLD block tree's nodes within the changed range, drop their ids from `inline_trees`. (We retain stale entries for unchanged blocks — they remain valid.)

`inline_tree_for(block_node: Node) -> &Tree`:
1. Look up `block_node.id()` in `inline_trees`. If present, return it.
2. Else: `inline_parser.set_included_ranges(&[block_node.range()])`, `inline_parser.parse(&source, None)`. Insert. Return.

Alternative: keep `MarkdownParser`, patch upstream to skip unchanged inline subtrees. Rejected — upstream maintenance + uncertain upstream willingness.

Alternative: roll our own block walk that mimics `MarkdownParser` but skips unchanged inline subtrees. Rejected — same code, more maintenance, no gain over the cache approach.

### Decision 2 — Inline cache invalidation strategy

`tree.changed_ranges(prev_tree)` returns byte ranges that differ between the two trees. The strategy:

1. Walk the **previous** block tree's blocks that were inline-parsed (i.e. that have an `inline_trees` entry).
2. For each, check if its old byte range overlaps any `changed_range`. If yes, evict.
3. Survivors keep their cached inline tree. Node ids may renumber after reparse, so we also re-key surviving entries: find each block in the NEW tree by matching `start_byte..end_byte` (now shifted by the edit) and re-insert under the new node id.

Re-keying cost is O(surviving blocks). For a single-character intra-paragraph edit, only one block is invalidated; all other (already-cached) survivors get re-keyed. The cache hit rate stays high across edits.

Trade-off: re-keying is per-edit O(cached blocks). If the cache is large (every visible row across many sessions), this could grow. Cap cache size: drop entries on LRU when over a configurable limit (default 256 blocks; large enough that any visible note's blocks all fit).

Alternative: drop the whole cache on every edit. Simpler but loses the lazy-parse benefit for unchanged blocks.

Alternative: key by `(start_byte, end_byte)` instead of node id. Survives re-keying for free but requires linear search to map node → key. Use a hash-map keyed by `(start_byte, end_byte)` post-edit; one HashMap rebuild per apply_edit; O(blocks) work.

Decision: use `(start_byte_in_current_tree, end_byte_in_current_tree)` as the key after each `apply_edit`. Rebuild the keyed map by walking the new block tree and matching surviving entries from the old map. Eviction = "no matching range in new tree".

### Decision 3 — Per-row spanner reads `inline_tree_for` for the row's enclosing block

`MarkdownSpanner::render_row(tree: &EditorTree, row: usize, line: &str, …) -> Vec<Span>`:
1. Compute row's byte range in `source` from `line_offsets`.
2. Find the deepest block node whose byte range contains the row (via `block_tree.root.descendant_for_byte_range`).
3. If the block contains inline content (paragraph, atx_heading, setext_heading, list_item content, blockquote content): get-or-build the inline tree via `tree.inline_tree_for(block_node)`.
4. Walk the inline tree's nodes scoped to the row's byte range. Map node kinds to highlight styles via the `highlights.scm` query. Emit spans.

First-render-after-edit cost: O(inline parse of one block). For most blocks this is < 100 µs. For pathological multi-line paragraphs (a 1 000-line paragraph), worst-case may be a few ms. Acceptable because most note content has block separators.

### Decision 4 — `ParsedBuffer` / `ParsedLine` deleted; `MarkdownSpanner` consumes tree directly

Same as the prior change's design Decision 4. `view.rs` field `parsed_cache: Vec<ParsedLine>` removed. `render` calls `MarkdownSpanner::render_row(&self.editor_tree, vl.logical_row, …)` per visible row. The per-row visibility mask used by `WordWrapLayout` is computed inline by the spanner from the tree.

### Decision 5 — Autocomplete trigger reads tree directly

Same as prior change's Decision 7. `detect_trigger_with_zones` signature becomes `tree: Option<&EditorTree>`. Ancestor walk over node-at-cursor classifies the suppression context. Search-box mode still uses `ExclusionZones::from_text` (no editor tree available).

### Decision 6 — Snapshot byte-identity is the gate

The 37 snapshot tests at `tui/tests/editor_render_snapshots.rs` lock the pre-change pulldown spanner output. The tree-sitter spanner must produce identical `Vec<Span>` per visual row, OR each divergence is explicitly accepted via `cargo insta review` with a one-line rationale in the commit message.

Tree-sitter and pulldown will not agree on every edge case (e.g. heading whitespace trimming, list marker column, link reference def boundary). The expected workflow during step 6 of migration: rebuild snapshots when divergences are intentional, document each in the commit.

### Decision 7 — Bench targets

| Bench                                              | Target (this change) | Reason                          |
|----------------------------------------------------|----------------------|---------------------------------|
| `treesitter_full_parse_5000_lines`                 | ≤ 5 ms               | Block-only parse, no inline     |
| `treesitter_incremental_paragraph_insert_5000_lines` | ≤ 1 ms             | Block reparse for one paragraph |
| `lines_diff_to_input_edit_alone`                   | ≤ 0.5 ms             | Diff over joined sources        |
| `apply_edit_alone`                                 | ≤ 1 ms               | Block edit + reparse + cache evict |
| `inline_parse_one_block`                           | ≤ 200 µs             | Single 9-line paragraph         |
| `full_view_update_5000_lines_incremental`          | ≤ 2 ms               | apply_edit + spanner derivation |
| `autocomplete_trigger_at_cursor`                   | ≤ 50 µs              | node_at_byte + ancestor walk    |

CI bench job fails the PR if any target is missed.

### Decision 8 — Migration order (single PR, multi-commit)

1. **Rewrite `EditorTree`** to use raw `Parser` + lazy inline cache. Keep prior API surface. All `EditorTree` tests must still pass; add new tests for `inline_tree_for` lazy behaviour, cache eviction, and re-keying.
2. **Bench the new shape.** Confirm targets in Decision 7.
3. **Re-land view wiring.** `editor_tree` field driven by `apply_edit` / `parse_full` per text-revision change. `parsed_cache` rebuilt as before; snapshot tests pass unchanged.
4. **Re-land autocomplete wiring.** `detect_trigger_with_tree` consults the tree; `ExclusionZones::from_text` no longer on the editor path.
5. **Rewrite `MarkdownSpanner`** against tree. Run snapshot tests; iterate.
6. **Delete `ParsedBuffer` / `ParsedLine` / pulldown imports.** Remove `pulldown-cmark` from `tui/Cargo.toml`.
7. **Update bench targets** to match Decision 7. Capture `post-bench.txt`.
8. **Mark `treesitter-editor-rendering`** investigation complete and link to this change as the implementation.

## Risks / Trade-offs

- **Block-only parsing loses inline-context-dependent block decisions.** `tree-sitter-md` block grammar may produce different block segmentation when inline content matters (rare — block-level rules are largely whitespace-driven). Mitigation: snapshot tests catch divergence.
- **Inline cache eviction churn on heavy editing of one block.** Every edit to a block invalidates that block's inline cache entry; the next render rebuilds it. Worst case: typing fast inside one large paragraph = inline reparse per keystroke. Single-block inline reparse target ≤ 200 µs makes this acceptable.
- **Inline cache memory grows unbounded.** Cap via LRU (default 256 blocks). Bench `inline_cache_under_lru_pressure` confirms the cap doesn't introduce a perf cliff.
- **`tree-sitter::Parser::set_included_ranges` per inline parse.** Cheap operation but verify in bench.
- **Node id stability across `apply_edit`.** Tree-sitter does not promise id stability; we re-key by byte range each edit. Re-keying is O(cached blocks) per edit.
- **Snapshot regen burden in step 5.** Mitigation: do the rewrite in small commits, regen + review divergences per node kind.
- **Re-keying byte-range collisions on whole-buffer replacement.** If `apply_edit` replaces the whole buffer (multi-region fallback path), all old keys are stale; cache is emptied. Cost = full rebuild on next render — acceptable for the fallback path.

## Migration Plan

1. Branch from the tip of `treesitter-editor-rendering` (this change builds directly on those modules).
2. Land Decision 1's `EditorTree` rewrite as commit 1 with full unit-test coverage.
3. Bench (commit 2) → verify Decision 7 numbers locally on the dev machine; capture `post-bench.txt`.
4. Land view + autocomplete wiring (commits 3–4) — same diffs as the prior change's reverted commit, applied on top of the new fast `EditorTree`.
5. Rewrite spanner (commit 5–6) — snapshot tests are the gate.
6. Delete dead types + pulldown removal (commit 7).
7. CI matrix verify (Linux + macOS + Windows).
8. Manual smoke test on a 1 000+ line note.

Rollback: revert the merged PR. Public TUI API unchanged; core unchanged.

## Open Questions

- Does `tree-sitter::Tree::changed_ranges(prev)` correctly track ranges across `Tree::edit` + reparse for our edit shapes? Verify during step 1 with the existing intra-line / newline / line-merge unit tests.
- LRU cache eviction threshold — 256 blocks is a guess. Confirm by checking the typical block count of a long note.
- Whether `inline_parser` should be a separate `tree_sitter::Parser` instance per `EditorTree` (current plan) or shared across all editor instances. Per-instance is simpler; shared would save a small amount of parser-init cost.
- Whether to keep the `tree-sitter-md` `parser` feature enabled (only used for the deleted `MarkdownParser` wrapper) — likely drop it after the swap.
