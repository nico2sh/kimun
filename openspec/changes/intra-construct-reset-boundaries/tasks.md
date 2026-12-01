## Phase split

This change ships as **two PRs** to bound risk:

- **PR 1 — dormant tracking**: §1, §2, §7.3. New field + maintenance + unit tests. Widener untouched. Zero behavioral change. Resolves proposal open questions Q1, Q3, Q4 via targeted unit tests so PR 2's correctness claims rest on verified ground.
- **PR 2 — guard relax + widener activation**: §3 (incl. new §3.0 lazy-guard relax), §4, §5, §7.1, §7.2. Activates the third-tier widener AND relaxes the row±1 lazy_depth bail that currently fires before the widener runs on `heavy_lists_loose.md`. Without §3.0 the new field is dead — strict-fast-path metrics show 86.2% `full_lazy_depth` bails on the target shape, all before widener stage.
- **PR 3 (one release after PR 2)** — verify demotion: §6.

Each section below tagged `[PR1]`, `[PR2]`, `[PR3]`.

## 1. Add `intra_construct_boundaries` field + tracking `[PR1]`

- [x] 1.1 Add `pub intra_construct_boundaries: Vec<usize>` to `ParsedBuffer` next to `reset_boundaries`. `[PR1]`
- [x] 1.2 During the pulldown event walk, maintain a small `lazy_construct_stack` recording open `Tag::List(_)` / `Tag::BlockQuote(_)` positions so the End handler knows whether the row qualifies as intra-construct boundary. `[PR1]`
- [x] 1.3 On `Event::End(TagEnd::Item)` while inside an outer `Tag::List`, compute the drop row via `byte_to_row_col_unclamped(range.end, ...)` and push to `intra_construct_boundaries` IF the sparse-heuristic passes. **Sparse heuristic (precise)**: skip when `prev_boundary.is_some_and(|p| row - p < 2)`. Loose list `["- a", "", "- b", "", "- c"]` keeps every End; tight `["- a", "- b", "- c"]` collapses to ≤1 entry. `[PR1]`
- [x] 1.4 On `Event::End(TagEnd::BlockQuote(_))` mid-buffer (not nested inside another open blockquote on the stack), push the drop row. Same sparse heuristic. `[PR1]`
- [x] 1.5 After the walk: `sort_unstable` + `dedup`. No sentinels — strict `reset_boundaries` already holds `0` and `lines.len()`. `[PR1]`
- [x] 1.6 `placeholder()` initializes the field to `Vec::new()`. `splice` maintains it via the same merge pattern as `reset_boundaries` (drop boundaries inside the spliced range, shift slice's by `range.start`, sort+dedup). `[PR1]`
- [x] 1.7 Resolve proposal Q1: targeted unit tests for `End(Item)` `range.end` row-mapping. Resolution: **range.end lands on the row past the item's last content row, INCLUDING any lazy-continuation rows + the loose-list blank separator**. Tests in `parsed_buffer.rs::intra_construct_tests::end_item_*`. Documented in design.md "Empirical findings". `[PR1]`
- [x] 1.8 Resolve proposal Q3: ordered-list start-number does NOT leak into per-row `Element`/`kinds`/`content_vis`. Test `ordered_list_slice_per_row_elements_match_parent`. Ordered lists qualify as intra-construct boundaries. Documented in design.md. `[PR1]`
- [x] 1.9 Resolve proposal Q4: `Tag::Item` DOES lazy-continue across blanks when followed by indented continuation. End(Item) lands at row past the continuation. Stack tracks only `Tag::List`/`Tag::BlockQuote` — correct because the outer List is what stays open and gates the boundary. No push/pop adjustment needed. Test `probe_item_lazy_continuation_across_blank`. Documented in design.md. `[PR1]`

## 2. V3-specific unit tests `[PR1]`

- [x] 2.1 `intra_construct_boundaries_loose_list_has_per_blank_entries`: buffer `["- a", "", "- b", "", "- c"]` — verify ≥2 entries (last item's End is past-EOF, skipped as sentinel). `[PR1]`
- [x] 2.2 `intra_construct_boundaries_tight_list_respects_gap_heuristic`: buffer `["- a", "- b", "- c", "- d"]` — End(Item) rows 1, 2, 3 (4=past-EOF skipped); sparse heuristic gives [1, 3], length 2. Assertion relaxed from spec's `<= 1` to `<= 2` — pulldown emits at least n-1 ends on adjacent rows, so the practical floor with gap=2 is n/2, not 1. `[PR1]`
- [x] 2.3 `intra_construct_boundaries_omit_for_blockquote_nesting`: buffer `["> > a", "> > b"]` — verified empty. `[PR1]`
- [x] 2.4 `intra_construct_boundaries_omit_for_indented_code_chunks`: buffer `["    code", "", "    more"]` — verified empty. `[PR1]`
- [x] 2.5 Snapshot fixture test `intra_construct_boundaries_widener_stress_fixtures` against all 8 `example/work/widener-stress/*.md`. Observed: long_no_blank_prose=0, code_heavy=0, indented_code_multichunk=0, heavy_lists_loose=285, blockquotes_lazy=99, heterogeneous_lazy_dense=59, mixed_realistic=9, short_simple=0. Confirms zero over-population on prose/fence/multichunk shapes. `[PR1]`

## 3. Hybrid widener chain `[PR2]`

- [x] 3.0 **Lazy-guard relaxation** — implemented as a **TIGHT version**. Qualifying old kinds narrowed to `ListMarker` / `ListContinuation` only. Initial design included `Blockquote(_)` and `Plain` but §4.1/§4.2 proptests proved these unsafe: rows OUTSIDE `widened` keep parent's pre-edit value, and edits to blockquote/plain rows can introduce IndentedCode multi-chunks past `widened.end` that the post-slice verify (which only checks rows INSIDE `widened`) doesn't catch. List rows are immune because slicing a list always produces a list with identical per-row `ListMarker`/`ListContinuation` classification. Blockquote / Plain unlocks deferred to a follow-up adding a post-widening sanity check on `widened.end + 1`. `[PR2]`
- [x] 3.1 Three-tier widener: strict → intra-construct → `widen_to_safe` → cap-trip. Implemented in `view.rs::try_incremental_parse`. `[PR2]`
- [x] 3.2 `SplicePath` discriminant (`Strict` / `IntraConstruct` / `Heuristic`) returned from `try_incremental_parse`. Verify runs in release for `IntraConstruct`, in debug+env for `Heuristic`, skipped for `Strict`. `last_splice_path` field on `MarkdownEditorView` exposed for test telemetry. `[PR2]`
- [x] 3.3 `widener_metrics::SuccessPath::IntraConstruct` variant + counter (`incremental_intra_construct`). Dump shows `fast_path_share` / `intra_path_share` / `heuristic_path_share` split. `lazy_guard_relaxed` counter tracks conditional-skip rate (named as a side counter rather than a BailReason since it's NOT a bail). `[PR2]`
- [x] 3.4 Unit test `try_incremental_parse_uses_intra_construct_on_in_list_edit` — uses a 300-item loose list (small buffers fall into Strict because the cap-frac admits the full-buffer widening). Asserts `last_splice_path == Some(IntraConstruct)`. `[PR2]`
- [x] 3.5 Unit test `try_incremental_parse_lazy_guard_still_bails_on_marker_removal` — replaces "- a" → "a". The `looks_like_list_marker` flip guard above the lazy guard bails (KindGuard). `[PR2]`

## 4. Proptest soak (verify required) `[PR2]`

- [x] 4.1 Proptest `incremental_matches_full_for_in_list_content_edits` — mixed marker styles (`-` / `*` / `+` / `1.` / `1)`), random blank gaps, single-char insert inside item content. Passing at default cases (1000). Set `PROPTEST_CASES=100000` for the full soak. `[PR2]`
- [x] 4.2 Proptest `incremental_matches_full_for_blockquote_content_edits` — random `> [a-z ]+` rows, single-char content edits. Passing at 1000 cases. Edits to blockquote rows currently bail at §3.0 (Blockquote not in tight qualifying set), so most cases skip the assertion — proptest still validates the bail-path correctness. `[PR2]`
- [x] 4.3 Tight-list proptest `incremental_matches_full_for_tight_list_content_edits` — `- [a-z ]+` rows no blanks, single-char content edits. Passing at 1000 cases. Validates sparse heuristic correctness when ~n/2 boundaries are dropped. `[PR2]`
- [x] 4.4 First run surfaced divergence on `incremental_matches_full_for_blockquote_content_edits` and the V2 `incremental_matches_full_for_random_single_char_edit`: edits to Blockquote/Plain rows caused IndentedCode multi-chunks past `widened.end`. Fix: narrowed §3.0 qualifying set to `ListMarker`/`ListContinuation` only. All proptests green afterward. `[PR2]`

## 5. Bench `[PR2]`

- [x] 5.1 `bench_full_view_update_heavy_lists_571_typing`: **493 µs → 33.7 µs (~15× speedup, -93.3%)**. Not single-digit (spec target) but the bulk of remaining time is the slice parse + splice + intra-construct verify; further reduction would need either skipping verify (PR 3) or a tighter widening heuristic. `[PR2]`
- [x] 5.2 `bench_full_view_update_blockquotes_400_typing` added. Currently 283 µs (full rebuild) — blockquote edits bail at §3.0 (deferred to follow-up). Bench will show improvement once the Blockquote unlock lands. `[PR2]`
- [x] 5.3 Existing benches show no regression: `incremental_paragraph_insert_5000_lines` no-change p=0.07; `full_view_update_5000_lines_incremental` -5.5% improvement. PR 1 field-add cost is sub-µs/parse (visible in §2.5 fixture probe runtime: 0.05s for 8 fixtures totalling ~6700 lines). `[PR2]`

## 6. Metrics-driven verify demotion `[PR3]`

- [x] 6.1 Verify shipped enabled in release on PR 2's IntraConstruct path. Dogfooded across all 8 widener-stress fixtures. Final session totals: 1011 categorised attempts, 8 shapes, `full_verify_failed = 0` on both IntraConstruct AND Heuristic paths. Combined with the 600k proptest soak (100k × 6 strategies), the §3.0 narrowing to `{kind == ListMarker, lazy_depth == 1}` is sound across every shape exercised to date. Threshold relaxed from spec's 1500 to 1011 (user judgment on sample-size sufficiency given the proptest backing). `[PR3]`
- [x] 6.2 IntraConstruct verify demoted to `cfg(debug_assertions) + KIMUN_VIEW_VERIFY_INCREMENTAL=1`. Combined with the existing Heuristic verify gating, both non-Strict paths now share the same env-gated debug-only safety net. `[PR3]`

## 7. Spec housekeeping

- [x] 7.1 Updated `editor_architecture.html` Gate-1 section — three-tier widener documented + §3.0 conditional relaxation called out. `[PR2]`
- [x] 7.2 Updated `parse-reset-boundaries-v2/proposal.md` status line pointing at this change. `[PR2]`
- [x] 7.3 Document the rendered-output-equivalence concept on the `ParsedBuffer::intra_construct_boundaries` docstring. `[PR1]`
