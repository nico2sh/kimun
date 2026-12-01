## 1. Repair Bench + Capture Baseline

- [x] 1.1 Rewrite `tui/benches/editor_parse.rs` so it compiles against the current API: keep only `bench_full_parse_5000_lines` (using `ParsedBuffer::parse(lines) -> Vec<ParsedLine>` as it exists today) and `bench_wrap_5000_lines` (using `WordWrapLayout::compute` against the current per-line visibility derivation); delete the bodies referencing non-existent `parse_incremental::*`, `ParsedBuffer::parse_range`, `ParsedBuffer::splice`, `ParsedBuffer.kinds`, `WidenResult`.
- [x] 1.2 Run `cargo check -p kimun-notes --benches` — must succeed.
- [x] 1.3 Run `cargo bench -p kimun-notes --bench editor_parse` once on the dev machine; record median numbers into `openspec/changes/treesitter-editor-rendering/baseline-bench.txt`.

## 2. Snapshot Tests for Current Pulldown Output

- [x] 2.1 Confirm whether `insta` is in `tui/[dev-dependencies]`; add it if missing (latest stable, exact-pinned).
- [x] 2.2 Add `tui/src/components/text_editor/snapshot_tests.rs` (module under `#[cfg(test)]`) containing snapshot tests over `MarkdownSpanner::render_with` output. One test per input case: each existing `parse_line_*` / `parse_buffer_*` input string, plus a multi-block corpus enumerated in `spec.md` Requirement "Render Output Byte-Identical".
- [x] 2.3 Serialisation helper: `serialize_render(text: &str, width: u16, theme: &Theme) -> Vec<Vec<SerializableSpan>>` where `SerializableSpan = { style: String /* Debug-formatted */, text: String }`. One outer vec per visual row.
- [x] 2.4 Run `cargo insta test --review` to capture snapshots against the current pulldown implementation. Commit the snapshot files. (Captured via `INSTA_UPDATE=always cargo test` since `cargo-insta` CLI not installed; same effect, 37 snapshots written.)
- [x] 2.5 Verify `cargo test -p kimun-notes` passes with the new snapshots in place against the unchanged code. This is the contract for step 6.

## 3. Add Tree-Sitter Dependencies

- [x] 3.1 Add `tree-sitter = "=0.26.9"` and `tree-sitter-md = { version = "=0.5.3", features = ["parser"] }` to `tui/Cargo.toml` `[dependencies]`. `pulldown-cmark` left in place. `parser` feature enables `MarkdownParser` convenience wrapper (block+inline coordination + shared `InputEdit` application).
- [x] 3.2 Verify the build succeeds on Linux locally (`cargo build -p kimun-notes`).
- [ ] 3.3 Push the dep-add commit to a PR draft; verify Linux + macOS + Windows CI runners all build. If Windows MSVC fails, document required `cc` env vars in a `tui/Cargo.toml` comment above the dep lines. Confirm CI green before proceeding. *(Deferred — needs human-driven CI run; not blocking local impl.)*

## 4. EditorTree Module

- [x] 4.1 Create `tui/src/components/text_editor/treesitter_parser.rs` with `pub struct EditorTree { parser: MarkdownParser, tree: Option<MarkdownTree>, source, line_offsets }` and `pub fn new() -> Self`. (Design simplified: `MarkdownParser` wraps block + inline grammars and applies one `InputEdit` to both trees, so a separate `inline_parser` field is unnecessary.)
- [ ] 4.2 Author `tui/src/components/text_editor/highlights.scm` with captures covering every node kind to be rendered. *(Deferred — authored alongside MarkdownSpanner rewrite in step 6.)*
- [x] 4.3 Implement `EditorTree::parse_full(&mut self, lines: &[String])`.
- [x] 4.4 Implement `EditorTree::apply_edit(&mut self, edit: InputEdit, lines: &[String])`. (`MarkdownTree::edit` propagates to all internal trees; explicit per-block inline reparse not needed.)
- [x] 4.5 Implement `EditorTree::node_at_byte`, `ancestors`, `walk_blocks` helpers. (`node_at_byte` descends into the inline tree when the block leaf is an `inline` node.)
- [x] 4.6 Implement debug-only `KIMUN_EDITOR_VERIFY_INCREMENTAL=1` check: after `apply_edit`, parse from scratch, compare block-tree node ranges; panic on mismatch.
- [x] 4.7 Add unit tests for `EditorTree` (14 tests, all green): empty buffer, single-line, multi-block, multi-byte UTF-8, intra-line insert/delete, newline insert mid-line, line-merge backspace, incremental ↔ from-scratch parity, node_at_byte in inline code / plain paragraph, byte_offset for multi-byte chars, verify-flag behaviour ON+OFF.

## 5. Diff → InputEdit Translation

- [x] 5.1 Create `tui/src/components/text_editor/parse_incremental.rs` exporting `pub fn lines_diff_to_input_edit(old: &[String], new: &[String], cursor_row_hint: usize) -> Option<tree_sitter::InputEdit>`.
- [x] 5.2 Implement the diff scan via byte-string common-prefix / common-suffix on `old.join('\n')` vs `new.join('\n')`. Returns `None` if `old` is empty (first parse), if there is no diff, or if the diff start position is more than `SEARCH_WINDOW_LINES` (=64) lines from `cursor_row_hint`. Naturally collapses non-contiguous edits into one widened bounding edit — caller can still apply, tree-sitter reparses the wider range.
- [x] 5.3 Cover the typing cases: intra-line insert, intra-line delete, newline insert mid-line, newline insert at line end, backspace at col 0 (line merge), append at end of buffer, append at start of buffer.
- [x] 5.4 Cover the fallback cases: first parse (old empty), no-diff, far-from-cursor, plus widened-edit handling for whole-buffer replacement and multi-byte char replacement.
- [x] 5.5 Unit tests for each case in 5.3 and 5.4 with explicit `InputEdit` field assertions. (12 tests, all green.)

## 6. Switch MarkdownEditorView to EditorTree

- [ ] 6.1 Add `editor_tree: EditorTree` field to `MarkdownEditorView`. **REVERTED** — bench showed `tree-sitter-md` MarkdownParser's incremental reparse runs every inline subtree, costing 358 ms per single-character edit on the 5 000-line baseline (vs 7 ms full pulldown). See `post-bench.txt`.
- [ ] 6.2 `MarkdownEditorView::update` Gate 1 calling `apply_edit` / `parse_full`. **REVERTED** with 6.1.
- [ ] 6.3 Rewrite `MarkdownSpanner` as free functions over `&EditorTree` + row: `visible_positions(tree, row, line, cursor_col, force_raw)`, `render_row(tree, row, line, content, start_col, is_first_visual_line, cursor_col, force_raw, width, theme)`, `rendered_cursor_col(tree, row, line, ...)`. Internals run a `tree_sitter::QueryCursor` against `highlights.scm`, scoped to the row's byte range.
- [ ] 6.4 Implement hashtag post-filter in the spanner: for each `(text)` capture, run the existing hashtag regex; for each hit, walk `Node::parent()` chain and reject if any ancestor kind is in `{ code_span, code_block, fenced_code_block, indented_code_block, link_destination, link_label, link_reference_definition, html_block }`. Surviving hits emit a hashtag-styled span.
- [ ] 6.5 Update `MarkdownEditorView::update`'s Gate 2 to derive `rendered_cache` rows from `MarkdownSpanner::visible_positions(&self.editor_tree, row, line, …)` instead of from `ParsedLine.content_vis`.
- [ ] 6.6 Update `MarkdownEditorView::render` to call `MarkdownSpanner::render_row(&self.editor_tree, vl.logical_row, …)`. Remove `parsed_cache` and `fence_ranges` field accesses.
- [ ] 6.7 Delete `compute_fence_ranges` from `view.rs`. Delete the `parsed_cache: Vec<ParsedLine>` and `fence_ranges: Vec<Range<usize>>` fields from `MarkdownEditorView`.
- [ ] 6.8 Run snapshot tests from step 2 — every snapshot must pass byte-identically. Any divergence requires `cargo insta review` accept with a one-line rationale in the commit message.
- [ ] 6.9 Run all existing tests in `view.rs` — must pass unchanged.

## 7. Switch Autocomplete to EditorTree

- [ ] 7.1 `detect_trigger_with_tree`. **REVERTED** — building or rebuilding the tree on every popup query at 350 ms per parse is worse than the pulldown `ExclusionZones::from_text` cached path (7–15 ms). Tree query itself was fast (1.93 µs) but the tree is the cost.
- [ ] 7.2 `AutocompleteHost::editor_tree`. **REVERTED** with 7.1.
- [ ] 7.3 Controller tree path. **REVERTED** with 7.1.
- [ ] 7.4 Search-box still uses `ExclusionZones`. Unchanged from main.
- [ ] 7.5 Trigger tests not migrated.
- [x] 7.6 Trigger / controller tests pass unchanged (no functional change after revert).

## 8. Delete Dead Code

- [ ] 8.1 Delete the `pub struct ParsedBuffer`, `pub struct ParsedLine`, `pub struct Element`, `pub struct ImagePlaceholder`, `pub enum ElementKind`, `pub enum LineConstructKind` declarations from `markdown.rs`.
- [ ] 8.2 Delete every `#[test] fn parse_line_*` and `#[test] fn parse_buffer_*` function from `markdown.rs`.
- [ ] 8.3 Delete every `use pulldown_cmark::*` import from `markdown.rs`.
- [ ] 8.4 Remove the `pulldown-cmark` dependency from `tui/Cargo.toml`.
- [ ] 8.5 Run `cargo build -p kimun-notes` — must succeed.
- [ ] 8.6 Run `cargo tree -p kimun-notes` — confirm `pulldown-cmark` no longer appears under any TUI-only dependency path. The `core` crate still depends on it; that path is acceptable.
- [ ] 8.7 Run `cargo test -p kimun-notes` — must pass.
- [ ] 8.8 Confirm `core/src/note/content_extractor.rs` still uses `pulldown-cmark`; `core` tests pass unchanged.

## 9. Bench Retarget + New Benches

- [x] 9.1 Bench file now includes `treesitter_full_parse_5000_lines` + `treesitter_incremental_paragraph_insert_5000_lines` against the new `EditorTree` API. (Full view-update + backspace + fallback variants deferred to Phase-2 follow-up because they need the tree-backed `parsed_cache` derivation.)
- [ ] 9.2 `bench_incremental_newline_insert_5000_lines` — deferred to Phase-2 follow-up (needs view-side tree-derived parsed_cache for the full path under measurement).
- [x] 9.3 `bench_autocomplete_trigger_at_cursor` added: 5 000-line buffer, cursor placed after `[[fo` mid-buffer, times one `detect_trigger_with_tree` call.
- [x] 9.4 Bench run captured in `post-bench.txt`.
- [ ] 9.5 Full target check vs `spec.md` deferred to Phase-2 (most targets are about the view-side tree-derived parsed_cache).

## 10. Mark Prior Change Superseded

- [ ] 10.1 Edit `openspec/changes/incremental-parsed-buffer/proposal.md`: add a header note `> **Superseded by [treesitter-editor-rendering](../treesitter-editor-rendering/)** — the widen-and-damage scheme was never built; tree-sitter's native incremental API replaces it.` at the top of the file.

## 11.0 Status: Investigation closed — follow-up filed

This change ships the scaffolding + perf finding. The actual parser swap is filed as a separate change: see `openspec/changes/treesitter-editor-lazy-inline/` which proposes a block-only + lazy-inline strategy to address the cost cliff found here.



This change was built incrementally against the existing pulldown stack
(groups 1–5) plus a tentative wire-in (groups 6–7). Group 6 + 7 were
REVERTED after benching revealed that `tree-sitter-md`'s `MarkdownParser`
incremental reparse runs the inline grammar across every inline subtree
of every paragraph; on the 5 000-line stress baseline that is ≈ 350 ms
per edit — 45× slower than pulldown's full parse and unshippable as the
typing path.

What ships from this change:
- `tui/benches/editor_parse.rs` repaired (compiles, captures baseline).
- 37 render-output snapshot tests against the current pulldown spanner
  (the byte-identity contract for any future swap).
- `tui/src/components/text_editor/treesitter_parser.rs` + 14 unit tests,
  `tui/src/components/text_editor/parse_incremental.rs` + 12 unit tests.
  Both modules are pub but currently UNUSED in production code paths;
  they remain available for a follow-up design that addresses the perf
  blocker.

What does NOT ship:
- Replacing `ParsedBuffer::parse` derivation (group 6) — blocked by perf.
- Wiring `EditorTree` into `MarkdownEditorView::update` — blocked by perf.
- Switching autocomplete trigger to `EditorTree` — blocked by perf.
- Deleting `ParsedBuffer` / `ParsedLine` / pulldown dep (group 8).
- Marking `incremental-parsed-buffer` superseded (group 10).
- Final integration verification (group 11.1–11.6).

Follow-up change(s) needed to make the swap viable:
1. Avoid `MarkdownParser`'s eager per-paragraph inline parse — use raw
   `tree_sitter::Parser` with block grammar only on the typing path; run
   the inline grammar lazily per visible row.
2. OR cache inline subtrees keyed by their parent block byte range so
   unchanged paragraphs reuse them.
3. OR hand-roll a smaller markdown subset.

## 11. Final Verification

- [ ] 11.1 Run `cargo test --workspace` — all green.
- [ ] 11.2 Run `cargo test --workspace` with `KIMUN_EDITOR_VERIFY_INCREMENTAL=1` set — all green.
- [ ] 11.3 Run `cargo bench -p kimun-notes --bench editor_parse` — every target met.
- [ ] 11.4 Manual smoke test against `core/testdata`: open a large note (≥ 1 000 lines), type sustained text for 30 seconds, scroll vertically, trigger wikilink autocomplete (`[[`), trigger hashtag autocomplete (`#`), paste a 50-line block, undo, redo, save, reopen. No visible regressions vs `main`.
- [ ] 11.5 PR description includes a `baseline-bench.txt` ↔ `post-bench.txt` delta table.
- [ ] 11.6 PR title: `TUI editor: replace pulldown-cmark with tree-sitter-md for incremental rendering`. Body links the change folder.
