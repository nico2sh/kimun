## ADDED Requirements

### Requirement: Tree-Sitter Markdown Parser as Sole Editor Parser

The TUI markdown editor SHALL use `tree-sitter` with the `tree-sitter-md` grammar as its sole parser. A single `EditorTree` instance per `MarkdownEditorView` SHALL own the persisted `tree_sitter::Tree`, the block and inline `Parser` instances, the flattened source-bytes mirror, and the per-line byte-offset index. The TUI editor SHALL NOT depend on `pulldown-cmark`.

#### Scenario: First parse of a fresh buffer
- **WHEN** `MarkdownEditorView::update` is called for the first time on a non-empty `Vec<String>` buffer
- **THEN** `EditorTree::parse_full` runs the block grammar over the flattened source bytes
- **AND** the inline grammar is run over each block-level node that contains inline content
- **AND** the resulting `Tree` is stored on the view for reuse by subsequent edits

#### Scenario: pulldown-cmark removed from TUI editor compile graph
- **WHEN** `tui/Cargo.toml` is inspected after this change lands
- **THEN** no `pulldown-cmark` line appears under `[dependencies]`
- **AND** `markdown.rs` contains no `use pulldown_cmark::` imports
- **AND** `core`'s use of `pulldown-cmark` in `content_extractor.rs` is unchanged

### Requirement: Single Tree-Sitter Pass per Text Revision

Per text-mutating frame, the editor SHALL run at most one tree-sitter parse over the buffer (incremental or full). The pre-change separate `compute_fence_ranges` scan and the pre-change `ExclusionZones::from_text` call on the editor typing path SHALL be removed. Cursor-only frames SHALL not invoke any parse.

#### Scenario: Cursor-only frame skips parsing
- **WHEN** `MarkdownEditorView::update` is called with the same `text_revision` (a.k.a. `generation`) as the previous call but a different `cursor`
- **THEN** no call to `EditorTree::parse_full` or `EditorTree::apply_edit` occurs

#### Scenario: compute_fence_ranges and ExclusionZones removed from editor path
- **WHEN** `view.rs` and `autocomplete/controller.rs` source are inspected after this change
- **THEN** no `compute_fence_ranges` function exists in `view.rs`
- **AND** `controller.rs`'s editor-mode code path does not call `ExclusionZones::from_text`
- **AND** the only parse invocation per text-mutating frame is on the `EditorTree`

### Requirement: Incremental Reparse via Tree-Sitter InputEdit

For every text-mutating editor update whose diff is representable as a single contiguous byte range, the parser SHALL apply a single `tree_sitter::InputEdit` to the persisted `Tree` and call `Parser::parse` with the previous tree as the reuse hint. The `InputEdit` SHALL be derived by `lines_diff_to_input_edit` using the cursor-row hint available from `update`'s arguments.

#### Scenario: Single-character insert reuses prior tree
- **WHEN** a single character is inserted on a single line of an existing buffer
- **THEN** `lines_diff_to_input_edit` returns `Some(edit)` describing the insert
- **AND** `EditorTree::apply_edit` is invoked with that edit
- **AND** internally `Parser::parse(&source, Some(&previous_tree))` is called
- **AND** the resulting tree shares unchanged subtrees with the previous tree

#### Scenario: Newline insert produces correct InputEdit
- **WHEN** an edit splits one buffer line into two by inserting a `\n` mid-line
- **THEN** the emitted `InputEdit` has `new_end_position.row = start_position.row + 1`
- **AND** the resulting tree's block-level structure reflects the new line break

#### Scenario: Backspace at column zero produces line-merge InputEdit
- **WHEN** an edit deletes a `\n` at column 0 (line merge)
- **THEN** the emitted `InputEdit` has `old_end_position.row = start_position.row + 1` and `new_end_position.row = start_position.row`

#### Scenario: Full reparse fallback for unrepresentable diffs
- **WHEN** the diff is not a single contiguous edit (multi-region paste, programmatic `set_text`, or first parse)
- **THEN** `lines_diff_to_input_edit` returns `None`
- **AND** `EditorTree::parse_full` runs over the full source
- **AND** the cost is bounded by the `full_parse_5000_lines` bench target (≤ 15 ms on a 5 000-line buffer)

#### Scenario: Source-bytes and line-offset index stay synchronised with edits
- **WHEN** `EditorTree::apply_edit` is invoked with a single `InputEdit`
- **THEN** the underlying `source: Vec<u8>` is patched in place with the new bytes for that byte range
- **AND** `line_offsets[row]` entries for rows past `start_position.row` are shifted by `(new_end_byte - old_end_byte)`
- **AND** if the row count changed, `line_offsets` is rebuilt for the suffix from `start_position.row + 1`

#### Scenario: Multi-byte character edit
- **WHEN** an edit inserts or removes a multi-byte UTF-8 character mid-line
- **THEN** byte offsets in the `InputEdit` reflect byte length, not character count
- **AND** the resulting tree parses the new source correctly

### Requirement: ParsedBuffer and ParsedLine Are Deleted

The pre-change types `ParsedBuffer`, `ParsedLine`, `Element`, `ElementKind`, `ImagePlaceholder`, and `LineConstructKind` SHALL be deleted from `tui/src/components/text_editor/markdown.rs`. Their callers (renderer in `view.rs`, autocomplete glue, layout) SHALL consume the `EditorTree` directly through narrow accessors documented in design.md.

#### Scenario: Types removed
- **WHEN** `tui/src/components/text_editor/markdown.rs` is inspected after this change
- **THEN** no `pub struct ParsedBuffer`, `pub struct ParsedLine`, `pub struct Element`, `pub struct ImagePlaceholder`, `pub enum ElementKind`, or `pub enum LineConstructKind` declarations are present

#### Scenario: No external references remain
- **WHEN** the workspace is grepped for `ParsedBuffer|ParsedLine|ElementKind|ImagePlaceholder|LineConstructKind`
- **THEN** no references appear outside `markdown.rs`'s own deletion commit history
- **AND** `cargo check -p kimun-notes --benches --tests` succeeds without referencing these symbols

### Requirement: Render Output Byte-Identical to Pre-Change Pulldown Output

`MarkdownSpanner` SHALL produce `Vec<Span>` per visual row whose ordering, byte boundaries, and style assignments are byte-identical to the pre-change pulldown-based implementation for every snapshot test captured at step 2 of the migration. Intentional divergence SHALL be called out by an explicit snapshot regeneration with a one-line rationale in the commit message.

#### Scenario: Snapshot regression caught at CI
- **WHEN** the post-swap spanner produces a `Vec<Span>` that differs from a stored snapshot
- **THEN** the snapshot test fails and the PR cannot land without explicit snapshot regen
- **AND** the regen is committed with a rationale in the commit message

#### Scenario: Coverage includes every rendered node kind
- **WHEN** the snapshot test corpus is enumerated
- **THEN** it includes at least one input case for each of: ATX heading (each level H1–H6), setext heading, paragraph, emphasis, strong, inline code, fenced code block (with and without language), indented code block, blockquote, ordered list, unordered list, nested list, link `[text](url)`, autolink `<url>`, link reference definition, image, HTML block, hashtag in paragraph, hashtag in inline code (suppressed), hashtag in fenced code (suppressed), hashtag in link destination (suppressed), and a multi-block buffer combining the above

### Requirement: Hashtag Detection Preserves Existing Semantics

Hashtag-like text SHALL be detected by post-filtering `(text) @text` captures from the tree-sitter `highlights.scm` query: the existing hashtag regex from the pre-change implementation is applied against each captured byte range, then each regex hit is gated by an ancestor walk that rejects matches whose ancestor chain includes any of `code_span`, `code_block`, `fenced_code_block`, `indented_code_block`, `link_destination`, `link_label`, `link_reference_definition`, or `html_block`.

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

### Requirement: Autocomplete Trigger Detection Uses Editor Tree Directly in Editor Mode

`autocomplete::trigger::detect_trigger_with_zones` SHALL accept an `Option<&EditorTree>` parameter in place of `Option<&ExclusionZones>`. In editor mode, the function SHALL determine whether the cursor is in a no-trigger context by computing the cursor byte offset, calling `EditorTree::node_at_byte`, and walking ancestors; matching ancestor kinds short-circuit to `None`. The trigger regex, `TriggerOptions` flags, and which trigger fires at which cursor position SHALL be unchanged for every existing trigger test.

#### Scenario: All existing trigger.rs tests pass after migration
- **WHEN** the test suite in `tui/src/components/autocomplete/trigger.rs` is run after step 7 of the migration
- **THEN** every test passes
- **AND** test bodies are updated to construct an `EditorTree` per case but assertions on which trigger fires at which cursor position are unchanged

#### Scenario: Cursor inside fenced code block suppresses triggers
- **WHEN** the cursor is positioned inside a `fenced_code_block` node
- **AND** `TriggerOptions::suppress_in_code` is set
- **THEN** `detect_trigger_with_zones` returns `None` after one `node_at_byte` + ancestor walk, without scanning any other buffer line

#### Scenario: Trigger detection at cursor is O(tree-depth + line-length)
- **WHEN** `detect_trigger_with_zones` is invoked once per text-mutating revision
- **THEN** the work performed is bounded by the tree depth at the cursor plus the cost of the trigger regex against the current line up to the cursor byte
- **AND** the function does not iterate any buffer line other than the cursor's line

#### Scenario: ExclusionZones removed from controller cache in editor mode
- **WHEN** `autocomplete/controller.rs` source is inspected after step 7
- **THEN** the editor-mode cache field does not hold an `ExclusionZones`
- **AND** `ExclusionZones::from_text` is not called from the editor's typing path
- **AND** the search-box mode (non-editor caller) continues to use `ExclusionZones::from_text` because no `EditorTree` is available there

### Requirement: Render-Output Snapshot Tests Replace Structural ParsedLine Tests

The pre-change structural tests `parse_line_*` and `parse_buffer_*` in `markdown.rs` SHALL be deleted along with `ParsedLine`. They SHALL be replaced by render-output snapshot tests under `tui/src/components/text_editor/snapshots/`. Each snapshot SHALL serialise the rendered output as `Vec<Span>` per visual row, comparing style and text. The snapshot tool used SHALL be `insta`.

#### Scenario: Structural tests deleted
- **WHEN** `tui/src/components/text_editor/markdown.rs` is inspected after step 8
- **THEN** no `#[test] fn parse_line_*` or `#[test] fn parse_buffer_*` function declarations remain

#### Scenario: Snapshot coverage equals pre-change structural coverage
- **WHEN** the snapshot test inputs are enumerated
- **THEN** every input string from a deleted `parse_line_*` / `parse_buffer_*` test is present as a snapshot input
- **AND** the snapshot for each input was captured against the pre-change pulldown spanner at step 2 of the migration

### Requirement: Performance Budgets Enforced by Benches

The repaired bench suite in `tui/benches/editor_parse.rs` SHALL gate the perf contract. Each bench SHALL meet the target listed below. Failing a target SHALL block PR merge.

| Bench | Target |
|---|---|
| `full_parse_5000_lines` | ≤ 15 ms |
| `incremental_paragraph_insert_5000_lines` | ≤ 0.5 ms |
| `incremental_newline_insert_5000_lines` *(new)* | ≤ 0.5 ms |
| `incremental_fallback_5000_lines` | ≈ `full_parse_5000_lines` ± 5 % |
| `wrap_5000_lines` | unchanged from step-1 baseline |
| `full_view_update_5000_lines_incremental` | ≤ 2 ms |
| `full_view_update_5000_lines_backspace` | ≤ 2 ms |
| `full_view_update_5000_lines_first_parse` | ≤ 25 ms |
| `autocomplete_trigger_at_cursor` *(new)* | ≤ 50 µs |

#### Scenario: Incremental paragraph insert under 0.5 ms
- **WHEN** `bench_incremental_paragraph_insert_5000_lines` runs against the post-change parser on the CI hardware
- **THEN** the median sample is ≤ 0.5 ms

#### Scenario: Full view update on single-char insert under 2 ms
- **WHEN** `bench_full_view_update_5000_lines_incremental` runs against the post-change parser
- **THEN** the median sample is ≤ 2 ms

#### Scenario: Autocomplete trigger detection under 50 µs
- **WHEN** the new `bench_autocomplete_trigger_at_cursor` runs against a 5 000-line buffer with the cursor inside a paragraph
- **THEN** the median sample is ≤ 50 µs

#### Scenario: Bench file compiles after step 1
- **WHEN** `cargo check -p kimun-notes --benches` is run after migration step 1
- **THEN** it succeeds
- **AND** the bench imports no longer reference non-existent symbols

### Requirement: Debug-Gated Incremental Verification Assertion

When the environment variable `KIMUN_EDITOR_VERIFY_INCREMENTAL` is set to `1`, every incremental `EditorTree::apply_edit` SHALL be followed by a from-scratch `parse_full` on a clone of the source, and the two trees SHALL be compared for structural equivalence (same node kinds at the same byte ranges). Mismatch SHALL panic with diagnostic output naming the divergent node range. Release builds SHALL not pay the cost when the variable is unset.

#### Scenario: Verification flag catches a synthetic InputEdit bug
- **WHEN** an artificial bug is introduced into `lines_diff_to_input_edit` that produces a wrong `old_end_byte`
- **AND** the test suite is run with `KIMUN_EDITOR_VERIFY_INCREMENTAL=1`
- **THEN** at least one test panics with a tree-mismatch diagnostic that names the divergent node range

#### Scenario: Verification disabled by default
- **WHEN** the test suite is run without `KIMUN_EDITOR_VERIFY_INCREMENTAL` set
- **THEN** no second parse is performed
- **AND** the test suite runs at the post-change baseline cost

### Requirement: Prior incremental-parsed-buffer Change Is Marked Superseded

The openspec change at `openspec/changes/incremental-parsed-buffer/` SHALL be marked superseded by this change. Its proposal SHALL link to `openspec/changes/treesitter-editor-rendering/` so future readers understand the widen/damage scheme was not built.

#### Scenario: Supersession note added
- **WHEN** `openspec/changes/incremental-parsed-buffer/proposal.md` is inspected after step 10 of the migration
- **THEN** a header note records the supersession and links to `openspec/changes/treesitter-editor-rendering/`
