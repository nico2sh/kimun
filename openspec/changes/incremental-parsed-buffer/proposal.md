> **REVIVED.** The follow-up tree-sitter attempts (`treesitter-editor-rendering`, `treesitter-editor-lazy-inline`) both failed perf gates by 25–180×:
> - pulldown full parse on 5 000-line buffer: **7.74 ms**
> - `tree-sitter-md` `MarkdownParser` incremental edit: 358 ms
> - `tree-sitter-md` block grammar only, incremental: 167 ms
>
> Tree-sitter-md is not viable for kimun's editor parse path. Pulldown stays. This change's widen-and-damage approach — re-parse only the damaged line range plus a conservative safety widening — is the path forward.
>
> Bench harness from the tree-sitter investigation ships in `tui/benches/editor_parse.rs` and is the regression gate for this change.

## Why

Every text-mutating keystroke in the TUI editor currently triggers a full-buffer pulldown-cmark parse via `ParsedBuffer::parse(lines)`, plus a full rebuild of the per-line rendered-position mask and the word-wrap layout (`view.rs:88`, `view.rs:135`, `view.rs:166`). The cost is linear in buffer size: under ~1 ms for a 100-line note, **5–20 ms per keystroke for a 5 000-line note** — measurable as typing lag.

Cursor moves, idle frames, and no-op keys already skip all of this work (gated on the `text_revision` counter introduced earlier on `tui_perf`). What remains is the typing path itself.

The pulldown-cmark parser does not expose an incremental API; switching to a different parser (e.g. tree-sitter-markdown) is a large rewrite that would also affect the core indexer. We can get most of the win without changing parsers by re-parsing **only the lines that an edit actually damaged**, plus a conservative safety widening to preserve cross-line markdown context (fenced blocks, lists, blockquotes, setext headings).

## What Changes

- Introduce a real `ParsedBuffer` struct holding both `lines: Vec<ParsedLine>` and `kinds: Vec<LineConstructKind>` with a `splice` method that enforces row-count invariants. Replaces today's `Vec<ParsedLine>` return type from `ParsedBuffer::parse`.
- Add a new `tui/src/components/text_editor/parse_incremental.rs` module owning `LineConstructKind`, `compute_damage_range`, `widen_to_safe`, and the cap constants. Keeps `markdown.rs` focused on pulldown-cmark parsing primitives and `view.rs` focused on render orchestration.
- On every text-mutating keystroke, `view.update`'s Gate 1 runs `try_incremental_parse` first: diff the cursor-row hint (±`CURSOR_HINT_WINDOW`-line window) against `lines_snapshot`, widen to safe construct boundaries via `kinds`, call `ParsedBuffer::parse_range`, splice the result.
- Fall back to a full `ParsedBuffer::parse(lines)` when the diff cannot be cheaply isolated, the widened range exceeds `MAX_INCREMENTAL_FRACTION` / `MAX_INCREMENTAL_LINES`, or the edit toggles a structural marker that the widening cannot bound (rare; an unclosed fence opening at the top of the buffer reaches end-of-doc → cap-trip → full parse).
- Derive `fence_ranges` from `parsed_buffer.kinds` instead of the separate `compute_fence_ranges` string scan. One detector instead of two.
- Track per-line construct kind (`Blank`, `Plain`, `FenceMarker`, `FenceContent`, `IndentedCode`, `ListMarker`, `ListContinuation`, `Blockquote(u8)`, `SetextUnderline`, `HtmlBlock`, `Heading`) in the same pulldown-cmark event pass so safe-boundary widening is O(damaged_range), not another full scan.
- `rendered_cache` stays per-line (unchanged from today's Gate 2). `WordWrapLayout` stays full-rebuild in v1 — but the criterion bench reports wrap-time separately so a v2 wrap-incremental change can be triggered if wrap becomes the new bottleneck (see design G4).
- Correctness: a single-line incremental output is byte-identical to the corresponding slice of a fresh full-buffer parse for every `ParsedLine` field AND every `LineConstructKind`. Enforced by a required `proptest` harness and a debug-only env-gated assertion (`KIMUN_VIEW_VERIFY_INCREMENTAL`).

## Capabilities

### Modified Capabilities

- `editor-rendering` (implicit, no existing openspec spec): the `MarkdownEditorView` parse cache becomes incrementally maintained for the dominant typing case while preserving its current full-rebuild fallback.

### New Capabilities

- (None — purely a perf change behind the existing `view.update` API.)

## Impact

- **TUI editor** (`tui/src/components/text_editor/`):
  - `parse_incremental.rs` *(new file)*: `LineConstructKind`, `WidenResult`, `compute_damage_range`, `widen_to_safe`, `fence_ranges_from_kinds`, cap constants (`MAX_INCREMENTAL_FRACTION`, `MAX_INCREMENTAL_LINES`, `CURSOR_HINT_WINDOW`).
  - `markdown.rs`: `ParsedBuffer` becomes `struct { lines: Vec<ParsedLine>, kinds: Vec<LineConstructKind> }`; `parse` populates both in a single pulldown-cmark pass; add `parse_range(lines, range) -> ParsedBuffer` and `splice(&mut self, range, other: ParsedBuffer)` methods. `ParsedLine::parse` keeps the synthetic-list-parent trick verbatim — the widening rule (G1) is what makes `parse_range` correct over a slice.
  - `view.rs`: drop `compute_fence_ranges`. Drop the `lines.len() != self.parsed_cache.len()` release guard (the splice debug-assert replaces it). Field rename: `parsed_cache: Vec<ParsedLine>` → `parsed_buffer: ParsedBuffer`. New `try_incremental_parse` orchestrator. New env-gated correctness assertion.
- **Core** (`core/`): no change. pulldown-cmark stays as the parser.
- **Indexing**: no change. The indexer already does whole-doc parses on save; not on every keystroke.
- **No breaking changes**: the editor's external API (`update`, `render`) is unchanged. Per-frame behaviour for cursor moves, idle frames, and full-buffer replaces (`set_text`) is unchanged.
- **Performance target**: per-keystroke parse cost is O(damaged_lines × avg_chars) instead of O(total_chars). Criterion bench targets on a 5 000-line buffer:
  - `parse_time` on a paragraph-interior single-char insert: < 1 ms.
  - `parse_time + wrap_time` combined: < 5 ms (the snappy-typing budget; if wrap alone exceeds 1 ms, a v2 wrap-incremental change is triggered per G4).
  - Worst-case fallback (large paste, structural edit, `set_text` reload): equals today's full-parse cost ± 5 %; never slower.
