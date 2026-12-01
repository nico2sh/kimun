## 1. Populate `reset_boundaries` in `ParsedBuffer::parse`

- [x] 1.1 Added `pub reset_boundaries: Vec<usize>` to `ParsedBuffer`.
- [x] 1.2 Pulldown walk records depth via `+1 at sr` / `-1 at er` (no `+1`, because pulldown's `range.end` already lands in the row AFTER the block). Post-walk prefix sum → boundary at every row where depth==0 AND kind==Blank, plus sentinels `0` and `lines.len()`. Sort + dedup.
- [x] 1.3 `parse_range` reuses the same code via `Self::parse(&lines[range])` — boundaries are slice-local in `0..range.len()`.
- [x] 1.4 `splice` merges the slice's boundaries into the existing set: drops boundaries inside `range`, shifts slice boundaries by `range.start`, re-adds 0 and `lines.len()` sentinels, sort + dedup. `debug_assert!` that the result starts at 0 and ends at lines.len().

## 2. Property-test the boundary invariant

- [x] 2.1 `expand_to_reset_range_is_provably_equivalent_to_fresh_parse` proptest in `tui/tests/incremental_property.rs`: for every random buffer + single-char edit, the `expand_to_reset_boundary` range's `parse_range` output matches the slice of a fresh full parse.
- [x] 2.2 Regression seeds from `incremental_property.proptest-regressions` continue to pass under the boundary invariant proptest (no new regressions filed during this work).

## 3. Add `expand_to_reset_boundary` and switch widening

- [x] 3.1 Implemented `expand_to_reset_boundary(boundaries, lines_len, damaged) -> WidenResult` in `parse_incremental.rs`. End-fallback fixed to `lines_len` (spec draft had `unwrap_or(0)` which would produce inverted ranges).
- [~] 3.2 **Partial:** `try_incremental_parse` STILL calls `widen_to_safe`, not `expand_to_reset_boundary`. Proptest at 10k+ cases found the boundary detector misses pulldown's lazy IndentedCode-inside-blockquote extension across blank rows — edits at a damaged row can extend an IndentedCode block across the post-edit row R+1, invalidating R+1's pre-edit boundary status. The boundary set is sound for typical prose buffers but unsafe for the full proptest corpus. A more sophisticated detector is needed (excluding boundaries adjacent to open IndentedCode / blockquote contexts).
- [x] 3.3 Verified the divergence via proptest under `KIMUN_VIEW_VERIFY_INCREMENTAL=1`; revert documented inline in `try_incremental_parse`.

## 4. Remove the structural-marker pre-guard — DEFERRED

Blocked on §3.2: the structural-marker guard catches some of the edge cases the boundary detector misses, so removing it before fixing the detector would regress correctness. Once the detector is robust per §3.2, this becomes the natural cleanup.

## 5. Demote the undamaged-row verify to debug-only — DEFERRED

Blocked on §3.2: the post-slice verify is the correctness backstop for cases the boundary detector misses. Demoting it before the detector is robust would surface the proptest-found divergences as silent miscompilation in release.

## 6. Remove `widen_to_safe` — DEFERRED

Blocked on §3.2.

## 7. Bench

- [x] 7.1 Existing `editor_parse` benches re-run. The boundary detection adds ~0 cost in the hot path: it only runs during `ParsedBuffer::parse` (full rebuild path), and adds a single linear pass over `lines` during that already-O(n) parse. Bench numbers on a 5000-line buffer post-change:
    - `incremental_paragraph_insert_5000_lines`: ~250µs
    - `full_view_update_5000_lines_incremental`: ~405µs
    - `full_view_update_5000_lines_first_parse`: ~5.95ms
    - `full_view_update_5000_lines_backspace`: ~405µs

## Status summary

This change shipped the **infrastructure** (`reset_boundaries` field, `expand_to_reset_boundary`, `splice` merge logic, proptest harness) but did NOT switch the production widening path or remove any of the existing guard tower. The widening is dormant until a stronger boundary detector is built. The follow-up work is captured as `parse-reset-boundaries-v2` (or similar) once the detector handles:

- IndentedCode lazy extension across single blank lines.
- Blockquote lazy continuation across blank rows.
- Loose-list lazy continuation across single blanks.
- HTML-block type 1/2/6/7 lazy extension.

The proptest harness in §2 is reusable for that v2.
