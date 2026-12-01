## ADDED Requirements

### Requirement: Tree-Sitter Markdown Parser as Sole Editor Parser

The TUI markdown editor SHALL use raw `tree_sitter::Parser` instances (configured with `tree_sitter_md::LANGUAGE` for block parsing and `tree_sitter_md::INLINE_LANGUAGE` for inline parsing) as its sole parser stack. A single `EditorTree` instance per `MarkdownEditorView` SHALL own the persisted block `Tree`, the lazy inline-tree cache, the flattened source-bytes mirror, and the per-line byte-offset index. The TUI editor SHALL NOT depend on `pulldown-cmark`. The `tree_sitter_md::MarkdownParser` convenience wrapper SHALL NOT be used.

#### Scenario: First parse of a fresh buffer
- **WHEN** `MarkdownEditorView::update` is called for the first time on a non-empty `Vec<String>` buffer
- **THEN** `EditorTree::parse_full` runs the block grammar over the flattened source bytes
- **AND** no inline parsing is performed at parse time
- **AND** the resulting block `Tree` is stored on the view for reuse by subsequent edits

#### Scenario: MarkdownParser wrapper is not used
- **WHEN** the `EditorTree` source is inspected after this change
- **THEN** no field of type `tree_sitter_md::MarkdownParser` or `tree_sitter_md::MarkdownTree` exists
- **AND** `EditorTree` holds two `tree_sitter::Parser` instances (one configured for block, one for inline) and one `tree_sitter::Tree` for the block grammar

#### Scenario: pulldown-cmark removed from TUI editor compile graph
- **WHEN** `tui/Cargo.toml` is inspected after this change lands
- **THEN** no `pulldown-cmark` line appears under `[dependencies]`
- **AND** `markdown.rs` contains no `use pulldown_cmark::` imports
- **AND** `core`'s use of `pulldown-cmark` in `content_extractor.rs` is unchanged

### Requirement: Single Block-Grammar Pass per Text Revision

Per text-mutating frame, the editor SHALL run at most one block-grammar parse over the buffer (incremental via `tree.edit` + `parser.parse(_, Some(prev))`, or full from-scratch fallback). The pre-change separate `compute_fence_ranges` scan and the pre-change `ExclusionZones::from_text` call on the editor typing path SHALL be removed. Cursor-only frames SHALL not invoke any block parse.

#### Scenario: Cursor-only frame skips parsing
- **WHEN** `MarkdownEditorView::update` is called with the same `text_revision` as the previous call but a different `cursor`
- **THEN** no call to `EditorTree::parse_full` or `EditorTree::apply_edit` occurs

#### Scenario: compute_fence_ranges and ExclusionZones removed from editor path
- **WHEN** `view.rs` and `autocomplete/controller.rs` source are inspected after this change
- **THEN** no `compute_fence_ranges` function exists in `view.rs`
- **AND** `controller.rs`'s editor-mode code path does not call `ExclusionZones::from_text`
- **AND** the only parse invocation per text-mutating frame is the block-grammar parse on the `EditorTree`

### Requirement: Lazy Per-Block Inline Parsing With Cached Subtrees

Inline content SHALL NOT be parsed during `EditorTree::parse_full` or `EditorTree::apply_edit`. Inline trees SHALL be built on demand the first time a consumer requests one for a specific block-level node, via `EditorTree::inline_tree_for(block_node) -> &Tree`. The implementation SHALL cache resulting inline trees keyed by the block's `(start_byte, end_byte)` range in the current source, and return cached trees for subsequent requests on the same block within the same text revision (or across revisions when the block survived an edit).

#### Scenario: First inline access pays the parse cost
- **WHEN** `EditorTree::inline_tree_for(block_node)` is called on a block that has no cached inline tree
- **THEN** the inline parser runs scoped to the block's byte range via `set_included_ranges`
- **AND** the resulting tree is stored in the inline cache keyed by the block's `(start_byte, end_byte)`
- **AND** the same `&Tree` is returned

#### Scenario: Second inline access reuses cache
- **WHEN** `EditorTree::inline_tree_for(block_node)` is called twice on the same block without an intervening edit to that block
- **THEN** the second call does not invoke the inline parser
- **AND** both calls return references to the same cached tree

#### Scenario: Inline cache survives unrelated edits
- **WHEN** a block is inline-parsed and cached
- **AND** `EditorTree::apply_edit` is later called with an edit that does not overlap that block's byte range
- **THEN** the block's inline tree remains cached after re-keying to the new `(start_byte, end_byte)`
- **AND** a subsequent `inline_tree_for(block_node)` call returns the cached tree without re-parsing

#### Scenario: Inline cache evicts on overlapping edit
- **WHEN** a block is inline-parsed and cached
- **AND** `EditorTree::apply_edit` is called with an edit whose byte range overlaps that block's old byte range
- **THEN** the cached entry for that block is evicted
- **AND** a subsequent `inline_tree_for(block_node)` call re-parses and re-caches

#### Scenario: Inline cache LRU cap
- **WHEN** the inline cache size exceeds a configurable cap (default 256 entries)
- **THEN** the least-recently-used entries are evicted until the cache is at or below the cap
- **AND** the eviction order is deterministic given the access sequence

### Requirement: Incremental Block Reparse via InputEdit + changed_ranges Invalidation

For every text-mutating editor update whose diff is representable as a single contiguous byte range, the parser SHALL apply a single `tree_sitter::InputEdit` to the persisted block `Tree` and call `Parser::parse` with the previous tree as the reuse hint. The `InputEdit` SHALL be derived by `lines_diff_to_input_edit` using the cursor-row hint available from `update`'s arguments. After reparse, the inline cache SHALL be re-keyed by walking the new block tree and matching surviving cache entries by `(start_byte, end_byte)`; entries whose old byte range overlapped any `block_tree.changed_ranges(prev)` range SHALL be evicted.

#### Scenario: Single-character insert reuses prior block tree
- **WHEN** a single character is inserted on a single line of an existing buffer
- **THEN** `lines_diff_to_input_edit` returns `Some(edit)` describing the insert
- **AND** `EditorTree::apply_edit` is invoked with that edit
- **AND** internally `Parser::parse(&source, Some(&previous_block_tree))` is called
- **AND** the resulting block tree shares unchanged subtrees with the previous block tree

#### Scenario: Newline insert produces correct InputEdit
- **WHEN** an edit splits one buffer line into two by inserting a `\n` mid-line
- **THEN** the emitted `InputEdit` has `new_end_position.row = start_position.row + 1`
- **AND** the resulting block tree's structure reflects the new line break

#### Scenario: Full reparse fallback for unrepresentable diffs
- **WHEN** the diff is not a single contiguous edit (multi-region paste, programmatic `set_text`, or first parse)
- **THEN** `lines_diff_to_input_edit` returns `None`
- **AND** `EditorTree::parse_full` runs over the full source
- **AND** the inline cache is cleared
- **AND** the cost is bounded by the `treesitter_full_parse_5000_lines` bench target (≤ 5 ms on a 5 000-line buffer)

#### Scenario: Source-bytes and line-offset index stay synchronised
- **WHEN** `EditorTree::apply_edit` is invoked with a single `InputEdit`
- **THEN** the underlying `source: Vec<u8>` is patched in place with the new bytes for that byte range
- **AND** `line_offsets[row]` entries for rows past `start_position.row` are shifted by `(new_end_byte - old_end_byte)` (or rebuilt when the row count changes)

### Requirement: ParsedBuffer and ParsedLine Are Deleted

The pre-change types `ParsedBuffer`, `ParsedLine`, `Element`, `ElementKind`, `ImagePlaceholder`, and `LineConstructKind` SHALL be deleted from `tui/src/components/text_editor/markdown.rs`. Their callers (renderer in `view.rs`, autocomplete glue, layout) SHALL consume the `EditorTree` directly through narrow accessors documented in design.md.

#### Scenario: Types removed
- **WHEN** `tui/src/components/text_editor/markdown.rs` is inspected after this change
- **THEN** no `pub struct ParsedBuffer`, `pub struct ParsedLine`, `pub struct Element`, `pub struct ImagePlaceholder`, `pub enum ElementKind`, or `pub enum LineConstructKind` declarations are present

#### Scenario: No external references remain
- **WHEN** the workspace is grepped for `ParsedBuffer|ParsedLine|ElementKind|ImagePlaceholder|LineConstructKind`
- **THEN** no references appear outside `markdown.rs`'s own deletion commit history
- **AND** `cargo check -p kimun-notes --benches --tests` succeeds without referencing these symbols

### Requirement: MarkdownSpanner Consumes EditorTree With Lazy Inline

`MarkdownSpanner::render_row(tree: &EditorTree, row: usize, line: &str, …)` SHALL produce `Vec<Span>` per visual row by: (1) locating the deepest block node containing the row's byte range; (2) when that block contains inline content, fetching its inline tree via `EditorTree::inline_tree_for(block_node)` (cache-aware); (3) walking the inline-tree's nodes scoped to the row's byte range and mapping captured node kinds to highlight styles via a `highlights.scm` query embedded in the binary.

#### Scenario: Renderer requests inline tree lazily per visible row
- **WHEN** `render` iterates over visible visual rows
- **THEN** `EditorTree::inline_tree_for` is invoked at most once per unique block-level node containing those rows
- **AND** off-screen blocks remain unparsed at inline level

#### Scenario: Render output snapshot parity
- **WHEN** the render snapshot tests at `tui/tests/editor_render_snapshots.rs` are executed against the post-change spanner
- **THEN** each snapshot either passes byte-identically OR is regenerated with an explicit one-line rationale in the commit message of the change that introduced the divergence

### Requirement: Hashtag Detection Preserves Existing Semantics

Hashtag-like text SHALL be detected by post-filtering `(text) @text` captures from the highlights query: the existing hashtag regex from the pre-change implementation is applied against each captured byte range, then each regex hit is gated by an ancestor walk that rejects matches whose ancestor chain includes any of `code_span`, `code_block`, `fenced_code_block`, `indented_code_block`, `link_destination`, `link_label`, `link_reference_definition`, `html_block`, or `html_tag`.

#### Scenario: Hashtag inside fenced code is not detected
- **WHEN** the buffer contains a fenced code block whose body includes `#example`
- **THEN** no hashtag span is emitted for that text

#### Scenario: Hashtag inside inline code is not detected
- **WHEN** the buffer contains an inline code span containing `#example`
- **THEN** no hashtag span is emitted for that text

#### Scenario: Hashtag inside link destination is not detected
- **WHEN** the buffer contains `[text](https://example.com/#fragment)`
- **THEN** no hashtag span is emitted for the `#fragment` text

#### Scenario: Hashtag in plain paragraph text is detected
- **WHEN** the buffer contains a paragraph line `prefix #tag suffix`
- **THEN** a hashtag span is emitted covering the byte range of `#tag` with the hashtag style

### Requirement: Autocomplete Trigger Detection Uses EditorTree Directly

`autocomplete::trigger::detect_trigger_with_zones` SHALL accept an `Option<&EditorTree>` parameter in place of (or alongside) `Option<&ExclusionZones>`. In editor mode the function SHALL determine whether the cursor is in a no-trigger context by computing the cursor byte offset, calling `EditorTree::node_at_byte`, and walking ancestors; matching ancestor kinds short-circuit to `None`. The trigger regex, `TriggerOptions` flags, and which trigger fires at which cursor position SHALL be unchanged for every existing trigger test.

#### Scenario: Cursor inside fenced code block suppresses triggers
- **WHEN** the cursor is positioned inside a `fenced_code_block` node
- **AND** `TriggerOptions::apply_exclusion_zone` is set
- **THEN** `detect_trigger_with_zones` returns `None` after one `node_at_byte` + ancestor walk, without scanning any other buffer line

#### Scenario: Trigger detection at cursor is O(tree-depth + line-length)
- **WHEN** `detect_trigger_with_zones` is invoked once per text-mutating revision
- **THEN** the work performed is bounded by the tree depth at the cursor plus the cost of the trigger regex against the current line up to the cursor byte
- **AND** the function does not iterate any buffer line other than the cursor's line

#### Scenario: ExclusionZones removed from controller cache in editor mode
- **WHEN** `autocomplete/controller.rs` source is inspected after this change
- **THEN** the editor-mode cache field does not hold an `ExclusionZones`
- **AND** `ExclusionZones::from_text` is not called from the editor's typing path
- **AND** the search-box mode (non-editor caller) continues to use `ExclusionZones::from_text` because no `EditorTree` is available there

### Requirement: Render-Output Snapshot Tests Are the Behavioural Gate

The 37 snapshot tests at `tui/tests/editor_render_snapshots.rs` (captured against the pre-change pulldown spanner) SHALL be the byte-identity contract for the new spanner. Each snapshot SHALL either pass byte-identically against the post-change spanner OR be regenerated in the same commit that introduces the divergence, with a one-line rationale in the commit message.

#### Scenario: Snapshot regression caught at CI
- **WHEN** the post-change spanner produces a `Vec<Span>` that differs from a stored snapshot
- **THEN** the snapshot test fails and the PR cannot land without explicit regen
- **AND** the regen is committed with a rationale in the commit message

### Requirement: Performance Budgets Enforced by Benches

The bench suite in `tui/benches/editor_parse.rs` SHALL gate the perf contract. Each bench SHALL meet the target listed below on the dev machine. CI bench job SHALL fail when any bench regresses past its target.

| Bench                                                  | Target   |
|--------------------------------------------------------|----------|
| `treesitter_full_parse_5000_lines` (block grammar only)| ≤ 5 ms   |
| `treesitter_incremental_paragraph_insert_5000_lines`   | ≤ 1 ms   |
| `lines_diff_to_input_edit_alone`                       | ≤ 0.5 ms |
| `apply_edit_alone` (block edit + reparse + cache evict)| ≤ 1 ms   |
| `inline_parse_one_block` (single 9-line paragraph)     | ≤ 200 µs |
| `full_view_update_5000_lines_incremental`              | ≤ 2 ms   |
| `autocomplete_trigger_at_cursor`                       | ≤ 50 µs  |

#### Scenario: Block-only full parse under 5 ms
- **WHEN** `treesitter_full_parse_5000_lines` runs against the post-change `EditorTree::parse_full` on the standard 500-paragraph stress shape
- **THEN** the median sample is ≤ 5 ms

#### Scenario: Incremental block edit under 1 ms
- **WHEN** `treesitter_incremental_paragraph_insert_5000_lines` runs against the post-change `apply_edit` for an intra-paragraph single-character insert
- **THEN** the median sample is ≤ 1 ms

#### Scenario: Inline parse of one block under 200 µs
- **WHEN** `inline_parse_one_block` runs against `EditorTree::inline_tree_for` for a 9-line paragraph
- **THEN** the median sample is ≤ 200 µs

#### Scenario: Autocomplete trigger detection under 50 µs
- **WHEN** the `autocomplete_trigger_at_cursor` bench runs against a 5 000-line buffer with the cursor inside a paragraph and the tree pre-built
- **THEN** the median sample is ≤ 50 µs

### Requirement: Debug-Gated Incremental Verification Assertion

When the environment variable `KIMUN_EDITOR_VERIFY_INCREMENTAL` is set to `1`, every incremental `EditorTree::apply_edit` SHALL be followed by a from-scratch `parse_full` and the two block trees SHALL be compared for structural equivalence (same node kinds at the same byte ranges). Mismatch SHALL panic with diagnostic output naming the divergent node range. Release builds SHALL not pay the cost when the variable is unset.

#### Scenario: Verification flag catches a synthetic InputEdit bug
- **WHEN** an artificial bug is introduced into `lines_diff_to_input_edit` that produces a wrong `old_end_byte`
- **AND** the test suite is run with `KIMUN_EDITOR_VERIFY_INCREMENTAL=1`
- **THEN** at least one test panics with a tree-mismatch diagnostic that names the divergent node range

#### Scenario: Verification disabled by default
- **WHEN** the test suite is run without `KIMUN_EDITOR_VERIFY_INCREMENTAL` set
- **THEN** no second parse is performed
- **AND** the test suite runs at the post-change baseline cost

### Requirement: Prior treesitter-editor-rendering Change Is Marked Closed-As-Investigation

The openspec change at `openspec/changes/treesitter-editor-rendering/` SHALL be marked closed-as-investigation by this change, with a header note in its `proposal.md` linking forward to `treesitter-editor-lazy-inline` as the implementation that addresses the perf finding.

#### Scenario: Forward-link added
- **WHEN** `openspec/changes/treesitter-editor-rendering/proposal.md` is inspected after this change archives
- **THEN** a header note records the closure and links to `openspec/changes/treesitter-editor-lazy-inline/`
