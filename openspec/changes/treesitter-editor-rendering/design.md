## Context

The TUI markdown editor lives in `tui/src/components/text_editor/` (≈ 6 kLoC across `markdown.rs`, `view.rs`, `word_wrap.rs`, `mod.rs`). Today, every text-mutating frame:

1. `MarkdownEditorView::update` calls `ParsedBuffer::parse(lines)` (full pulldown-cmark pass, builds per-line `ParsedLine` records) and `compute_fence_ranges(lines)` (a second pulldown-cmark pass that re-derives fence ranges).
2. `AutocompleteController` (on the text-revision-gated path) invokes `ExclusionZones::from_text(text)` from `kimun_core::note::content_extractor` — a third pulldown-cmark pass over the same text.
3. `MarkdownEditorView::render` walks the cached `Vec<ParsedLine>` per visible visual row and calls `MarkdownSpanner::render_with` to produce `ratatui` spans.

Cost on a 5 000-line buffer: ≈ 5–20 ms parse + ≈ 1 ms wrap + render overhead. Cursor-only frames already short-circuit via `text_revision` (`view.rs:90`).

A prior openspec change (`incremental-parsed-buffer`) proposed an incremental widen/damage layer on top of pulldown-cmark, but is **not implemented**: its bench (`tui/benches/editor_parse.rs`) imports `parse_incremental::{compute_damage_range, widen_to_safe, WidenResult}`, `ParsedBuffer::parse_range`, `ParsedBuffer::splice`, and `ParsedBuffer.kinds` — none of which exist in `markdown.rs`. `cargo check -p kimun-notes --benches` currently fails. The widen/damage scheme would have to be built from scratch and would be discarded when this tree-sitter change lands. We supersede it.

Codebase boundaries that matter for this design:

- **`ExclusionZones`** is defined in `kimun_core::note::content_extractor` (`pub struct ExclusionZones`, `pub fn from_text`). It is consumed by:
  - `core::note::content_extractor` itself for `is_inside_exclusion_zone` and `is_inside_code_link_or_frontmatter` (used by chunking, link extraction, link character spans).
  - `tui::components::autocomplete::trigger` and `controller` for the editor typing path (the hot caller).
  - `tui::components::autocomplete::trigger` for the search-box flow (a cold caller; no editor `Tree` exists in that context).
  - Tests in `content_extractor.rs`.
  - Therefore `ExclusionZones` stays in core; the editor typing path bypasses it via `EditorTree::node_at_byte` + ancestor walk; the search-box continues to use it because there's no `EditorTree` there.
- **Buffer model** is `Vec<String>` (one entry per logical line). Tree-sitter wants a contiguous byte view; we maintain a `source: Vec<u8>` mirror and a `line_offsets: Vec<usize>` index that stay in sync with `lines` via in-place patching on incremental edits.
- **No code outside `tui/` references `ParsedBuffer`, `ParsedLine`, `Element`, `ElementKind`, `ImagePlaceholder`, or `LineConstructKind`.** Confirmed by grep over `core/`, `rag/`, `tui/` outside `text_editor/`. We can delete them.

Stakeholders: TUI maintainers (editor responsiveness, code clarity), core maintainers (must not regress), end users (zero behaviour change, snappier typing).

## Goals / Non-Goals

**Goals:**
- Replace `pulldown-cmark` inside `tui/src/components/text_editor/` with `tree-sitter` + `tree-sitter-md` as the single parser. Drop `pulldown-cmark` from `tui/Cargo.toml`.
- Collapse today's three pulldown passes (parse, fence-range scan, exclusion-zones) into one persisted `Tree` per `MarkdownEditorView`.
- Incrementality via `Tree::edit` + `Parser::parse(src, Some(&prev))`. Target ≤ 0.5 ms per single-character edit on a 5 000-line buffer.
- Delete `ParsedBuffer` and `ParsedLine`; renderer and autocomplete consume the tree directly through narrow accessors.
- Autocomplete trigger detection on a single keystroke: one `node_at_byte` + ancestor walk + line-regex. Target ≤ 50 µs.
- Render output is byte-identical to the pre-change pulldown-derived output for every snapshot test — `Vec<Span>` per visual row, captured pre-change as the contract.
- Code maintainability: ≥ 1 kLoC removed from `tui/src/components/text_editor/` net. Fewer files doing parse-related work, no per-frame parallel `Vec<ParsedLine>`, no `compute_fence_ranges` second scan, no `ExclusionZones::from_text` on the typing path.

**Non-Goals:**
- Replacing `pulldown-cmark` in `core/src/note/content_extractor.rs`. Core's parser stays. Indexing is not on the typing path; cost is irrelevant to this change.
- Incremental `WordWrapLayout`. Stays full-rebuild. `wrap_5000_lines` bench gates regressions; a follow-up change is filed only if wrap becomes the new bottleneck.
- Switching the buffer model to a rope (`ropey`). Separate architectural change.
- Adding editor features (folding, smart wrap, multi-cursor).
- Supporting GFM extensions beyond what `tree-sitter-md` ships (tables, strikethrough, task lists are upstream; out of scope to extend).
- Modifying any `core/` public type. `ExclusionZones` stays exactly where it is.

## Decisions

### Decision 1 — Parser: `tree-sitter` crate + `tree-sitter-md` grammar (MDeiml's upstream)

`tree-sitter-md` is the maintained de-facto markdown grammar for tree-sitter (used by Helix, Neovim, `nvim-treesitter`). It ships a block-level grammar and a separate inline grammar; both are needed (block for paragraphs, fences, lists, blockquotes, HTML blocks; inline for emphasis, strong, code spans, autolinks, links inside paragraphs/headings). Both are incremental.

Alternatives:
- Hand-rolled incremental parser — multi-month effort, defeats the win.
- Helix's fork of `tree-sitter-markdown` — diverges from upstream; tracking churn isn't worth it.
- Stay on `pulldown-cmark` + build widen/damage layer — the discarded prior change. Smaller win, more code to maintain, throws away the win when we move to tree-sitter later.

Crate is pinned with `=x.y.z` (not `^`) so a transitive grammar bump can't silently change snapshot output. Upgrading the crate is a deliberate PR with snapshot diff review.

### Decision 2 — `EditorTree` owns the parser, the tree, and the source-bytes mirror

A new module `tui/src/components/text_editor/treesitter_parser.rs` exports:

```rust
pub struct EditorTree {
    parser: tree_sitter::Parser,         // block grammar
    inline_parser: tree_sitter::Parser,  // inline grammar
    tree: Option<tree_sitter::Tree>,
    source: Vec<u8>,                     // mirror of `lines` joined by '\n'
    line_offsets: Vec<usize>,            // line_offsets[row] = byte index of row's first char
}

impl EditorTree {
    pub fn new() -> Self;
    pub fn parse_full(&mut self, lines: &[String]);
    pub fn apply_edit(&mut self, edit: tree_sitter::InputEdit, lines: &[String]);
    pub fn node_at_byte(&self, byte: usize) -> Option<tree_sitter::Node>;
    pub fn ancestors<'a>(&'a self, node: tree_sitter::Node<'a>)
        -> impl Iterator<Item = tree_sitter::Node<'a>>;
    pub fn walk_blocks(&self) -> impl Iterator<Item = tree_sitter::Node>;
    pub fn row_spans(&self, row: usize, line: &str, theme: &Theme,
                     /* …same render args as today… */) -> Vec<ratatui::text::Span>;
}
```

`MarkdownEditorView` holds one. `ParsedBuffer` and `ParsedLine` are gone.

Alternative: stash the tree inside `ParsedBuffer`. Rejected because `ParsedBuffer` is the type we are deleting.

### Decision 3 — `lines_diff_to_input_edit` is the only diff layer

In `parse_incremental.rs`:

```rust
pub fn lines_diff_to_input_edit(
    old: &[String],
    new: &[String],
    cursor_row_hint: usize,
) -> Option<tree_sitter::InputEdit>;
```

Returns `Some(edit)` for the typing cases that map to a single contiguous byte range:

- intra-line insert (single line modified, line count unchanged)
- intra-line delete (likewise)
- newline insert mid-line (line count +1, one line splits into two)
- newline insert at line end (line count +1, blank inserted after cursor row)
- backspace at column 0 (line count −1, two lines merge)
- append at end of buffer (line count +1)

Returns `None` to force `EditorTree::parse_full` for:

- first parse (no previous `Tree`)
- multi-region paste (more than one damaged contiguous range)
- `set_text` from elsewhere in the host
- any case where the diff scan around `cursor_row_hint` does not produce a single contiguous range within ± a small window (configurable; default 16 lines either side, larger than any realistic single edit)

`InputEdit { start_byte, old_end_byte, new_end_byte, start_position, old_end_position, new_end_position }` is computed using `line_offsets`. Newline edits set `new_end_position.row` ≠ `start_position.row`.

Alternative: full UTF-8 diff library. Rejected — over-general; the typing case is the 99 % case and bounded scanning around the cursor hint is sufficient.

### Decision 4 — `ParsedBuffer`, `ParsedLine`, `MarkdownSpanner` are rewritten as tree-backed free functions

Per the brainstorming choice (full rewrite, option B):

- `ParsedBuffer` (unit struct) **deleted**.
- `ParsedLine`, `Element`, `ElementKind`, `ImagePlaceholder`, `LineConstructKind` **deleted**.
- `MarkdownSpanner` becomes a thin module: free functions that take `&EditorTree`, the row's text, and the existing rendering arguments (cursor column, force-raw flag, width, theme) and produce `Vec<Span>`. Internally they run a `tree_sitter::QueryCursor` against the embedded `highlights.scm`, scoped to the row's byte range.
- Per-row visibility mask (today's `content_vis` on `ParsedLine`) is computed inline by the spanner from the tree, since it is only consumed by `WordWrapLayout::compute` and the rendered-position cache in `view.rs`.
- `view.rs`'s `render` loop changes from `let parsed = &parsed_cache[vl.logical_row];` followed by `MarkdownSpanner::render_with(content, logical_line, parsed, …)` to `MarkdownSpanner::render_row(&self.editor_tree, vl.logical_row, content, logical_line, …)`. Same arguments minus the `ParsedLine` reference.

The fact that `ParsedLine` is internal to the editor module is the lever that lets this rewrite be self-contained. No other crate is touched.

### Decision 5 — Hashtag classification via `highlights.scm` `text` captures + Rust-side ancestor filter

`tree-sitter-md` has no `hashtag` node — markdown does not define one. The current pulldown spanner detects hashtags by regex over text-event contents and skips any inside code spans / links / etc. New approach:

1. `highlights.scm` captures `(text) @text`.
2. For each `@text` match, run the existing hashtag regex against the captured byte range.
3. For each regex hit, walk `Node::parent()` upward. If any ancestor's `kind()` is in `{ code_span, code_block, fenced_code_block, indented_code_block, link_destination, link_label, link_reference_definition, html_block }`, reject.
4. Surviving matches emit a hashtag-styled span.

Cost: O(tree depth) per match, with depth typically < 10 for markdown.

Alternatives:
- Fork the grammar to add a `hashtag` node — high maintenance, breaks on upstream releases.
- Pre-process source to inject markers — corrupts byte offsets used by `InputEdit`.

### Decision 6 — Autocomplete trigger reads the tree directly; `ExclusionZones::from_text` is removed from the editor path

Today `autocomplete/trigger.rs`'s `detect_trigger_with_zones` takes `zones: Option<&ExclusionZones>`. Today's `autocomplete/controller.rs` caches `(text_revision, text, ExclusionZones)` and calls `ExclusionZones::from_text(&text)` on every text-revision change — a third full pulldown pass over the buffer.

After this change:

```rust
pub fn detect_trigger_with_zones(
    text: &str,
    cursor: (usize, usize),  // (row, col) in lines
    opts: TriggerOptions,
    tree: Option<&EditorTree>,
) -> Option<TriggerContext>;
```

Body:
1. Compute cursor byte offset from `tree`'s `line_offsets`.
2. `let node = tree.node_at_byte(cursor_byte);`
3. Walk ancestors: if any kind is in the suppression set above plus `frontmatter`, return `None`.
4. Otherwise run the existing trigger regex against `text[line_start..cursor_byte]`.

The `cached_text: Option<(u64, String, ExclusionZones)>` field in `controller.rs` loses its `ExclusionZones` slot; cache becomes `Option<(u64, String)>` or is removed entirely if the per-revision gate is sufficient (decide during impl). `text_revision`-gated reuse is preserved.

Search-box mode (a non-editor caller) keeps using `ExclusionZones::from_text` because it has no `EditorTree`. The fork is small and localised in `trigger.rs`.

### Decision 7 — Render-output snapshots are the regression gate

`parse_line_*` and `parse_buffer_*` tests assert on `ParsedLine` fields that no longer exist. They are deleted. Replaced by snapshot tests under `tui/src/components/text_editor/snapshots/` covering:

- Every existing structural test's input string.
- A multi-block corpus (heading, paragraph, fenced code, blockquote, list, link, autolink, hashtag-in-paragraph, hashtag-in-code, hashtag-in-link, setext heading, HTML block).
- A long-line wrap case.

Snapshot tool: `insta` (added to `tui` dev-deps if not already present — verified during impl).

Snapshot format: `Vec<SerializableSpan>` per visual row, where `SerializableSpan = { style_repr: String, text: String }`. Style is serialised via its `Debug` impl, which is stable.

`trigger.rs` tests are kept and migrated to construct an `EditorTree` per test instead of `ExclusionZones`. Assertions on which trigger fires at which cursor position are unchanged.

### Decision 8 — Bench targets

`tui/benches/editor_parse.rs` is currently broken (imports nonexistent types). Step 1 of the migration repairs it against the existing `ParsedBuffer::parse` API. Step 9 retargets it against `EditorTree`.

| Bench | Today | Target |
|---|---|---|
| `full_parse_5000_lines` | 5–20 ms | ≤ 15 ms |
| `incremental_paragraph_insert_5000_lines` | n/a | ≤ 0.5 ms |
| `incremental_newline_insert_5000_lines` *(new)* | n/a | ≤ 0.5 ms |
| `incremental_fallback_5000_lines` | n/a | ≈ full ± 5 % |
| `wrap_5000_lines` | unchanged | unchanged (regression-only) |
| `full_view_update_5000_lines_incremental` | n/a | ≤ 2 ms |
| `full_view_update_5000_lines_backspace` | n/a | ≤ 2 ms |
| `full_view_update_5000_lines_first_parse` | n/a | ≤ 25 ms |
| `autocomplete_trigger_at_cursor` *(new)* | n/a | ≤ 50 µs |

CI runs the bench suite on the PR; missing a target fails the PR.

### Decision 9 — Single-PR migration, multi-commit, no feature flag

The change touches a tightly coupled set of files and there is no realistic per-user opt-in. The full swap lands in one PR, multiple commits in the order under "Migration Plan". Risks are mitigated by:
- Step 2 commits render-output snapshots BEFORE the parser swap, so step 6 is a refactor under a stable snapshot contract.
- Step 4 lands `EditorTree` + its own unit tests before any caller depends on it.
- `KIMUN_EDITOR_VERIFY_INCREMENTAL=1` debug-gated correctness check runs in CI on a separate job.

Alternative considered: cargo feature `tree-sitter-editor` that toggles between two implementations. Rejected — double maintenance, divergence on edge cases.

## Risks / Trade-offs

- **`tree-sitter-md` MSVC build fails on Windows CI** → CI matrix already includes Windows. A dedicated CI step before step 3 lands confirms green. If MSVC fails, document required `cc` env vars in a `tui/Cargo.toml` comment; do not fall back to a pure-Rust grammar (none of comparable quality exists).
- **Snapshot churn from grammar upgrade** → Crate is pinned with `=x.y.z`. Upgrades are deliberate PRs.
- **`InputEdit` translation bug corrupts the tree** → `KIMUN_EDITOR_VERIFY_INCREMENTAL=1` env-gated assertion: after each `apply_edit`, run a `parse_full` on a clone and assert structural equivalence (same node kinds at same byte ranges). CI runs the editor test suite with the flag set.
- **Inline grammar reparses too aggressively** → Tree-sitter's incremental API marks the dirty subtree; inline reparse is scoped to that subtree. Confirmed during step 4; if not, fall back to a per-edit `dirty_block_set` derived from the `apply_edit` damage range.
- **Hashtag post-filter cost dominates trigger latency** → `autocomplete_trigger_at_cursor` bench gates this. Parent walk is O(tree depth).
- **`source: Vec<u8>` in-place patching has subtle byte-vs-UTF-8 boundary issues** → tree-sitter operates on bytes throughout; `lines` contain UTF-8 strings whose `len()` is bytes. Patching is byte-exact. Unicode multi-byte characters work because `InputEdit` byte offsets come from `line_offsets[row] + col_byte` where `col_byte` is computed from the line's byte content, not from `chars().count()`. Tests cover a multi-byte-character edit case.
- **`ExclusionZones` divergence between core and TUI** → editor mode uses tree-sitter (TUI), search-box mode uses `ExclusionZones` (core/pulldown). They classify markdown differently for edge cases. Mitigation: render-output snapshots include each case relevant to autocomplete; if a divergence creates a real user-visible difference, file a follow-up change to unify (likely also via core's adoption of `tree-sitter`, but explicitly out of scope here).
- **Editor maintains `source: Vec<u8>` + `Vec<String>` redundantly** → 2× memory for the buffer text. Acceptable; the alternative is a rope, which is its own change.

## Migration Plan

Each step lands as one commit on the same PR branch. The branch stays in a passing state after each commit.

1. **Repair bench**: rewrite `tui/benches/editor_parse.rs` to compile against today's `ParsedBuffer::parse(lines) -> Vec<ParsedLine>` API. Keep `bench_full_parse_5000_lines`, drop the rest (they reference unimplemented types). Record baseline numbers in `openspec/changes/treesitter-editor-rendering/baseline-bench.txt`.
2. **Snapshot tests for current output**: add `insta` to dev-deps if absent. Add snapshot tests for `MarkdownSpanner::render_with` output covering each rendered node kind and a multi-block corpus. Commit the snapshots from the pulldown-based implementation.
3. **Add deps**: `tree-sitter = "=…"`, `tree-sitter-md = "=…"` to `tui/Cargo.toml`. Confirm Linux + macOS + Windows CI builds green.
4. **Land `EditorTree`**: `treesitter_parser.rs` + `highlights.scm` + unit tests for `parse_full`, `apply_edit`, `node_at_byte`, `ancestors`, `walk_blocks`. No external API change yet.
5. **Land `lines_diff_to_input_edit`** + unit tests in `parse_incremental.rs`.
6. **Switch `MarkdownEditorView`**: hold `EditorTree`, drop `parsed_cache`, drop `fence_ranges`, delete `compute_fence_ranges`. Spanner becomes tree-backed. Render loop reads from the tree. Snapshot tests from step 2 must pass byte-identically; any divergence requires explicit snapshot regen in the same commit with a one-line note in the commit message.
7. **Switch autocomplete**: `detect_trigger_with_zones` consumes `EditorTree`; `controller.rs` drops the `ExclusionZones` cache slot; `host.rs` adds the accessor. `trigger.rs` tests migrated.
8. **Delete dead code**: `ParsedBuffer`, `ParsedLine`, `Element`, `ElementKind`, `ImagePlaceholder`, `LineConstructKind`, the `parse_line_*` / `parse_buffer_*` tests. Remove `pulldown-cmark` from `tui/Cargo.toml` and all `use pulldown_cmark::*` from `markdown.rs`.
9. **Bench retarget**: rewire bench imports to `EditorTree`, add `bench_incremental_newline_insert_5000_lines` and `bench_autocomplete_trigger_at_cursor`. Tighten targets per Decision 8. Record `post-bench.txt`.
10. **Mark `incremental-parsed-buffer` superseded**: amend its proposal header with a note pointing here.
11. **Final verification**: `cargo test --workspace` green; `cargo test --workspace` with `KIMUN_EDITOR_VERIFY_INCREMENTAL=1` green; `cargo bench -p kimun-notes --bench editor_parse` meets every target; manual smoke test on a large note (open, type, scroll, wikilink autocomplete, hashtag autocomplete, multi-line paste, undo).

**Rollback**: revert the PR. External TUI API and core are unchanged; no migration of user data or settings.

## Open Questions

- `insta` already in dev-deps? Confirm during step 2; add if missing.
- Does `tree-sitter-md`'s incremental dirty-subtree marking cover the inline grammar correctly, or do we need a manual dirty-block tracker for inline reparses? Determine during step 4.
- Exact pinned versions of `tree-sitter` and `tree-sitter-md` — left to step 3 to set against current latest crates.io.
- Whether to keep `cached_text` in `controller.rs` at all, or drop the entire tuple now that `ExclusionZones` is gone. Decide during step 7; default is to drop if the per-revision gate is sufficient.
