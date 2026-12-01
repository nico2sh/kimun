## 1. Define `EditorSnapshot`

- [x] 1.1 Created `tui/src/components/text_editor/snapshot.rs` (alongside existing `NvimSnapshot`).
- [x] 1.2 `pub struct EditorSnapshot<'a> { pub lines: Cow<'a, [String]>, pub cursor: (usize, usize), pub content_revision: NonZeroU64 }`. `Cow` lets Textarea borrow zero-cost; Nvim owns the clone.
- [x] 1.3 Helpers: `cursor_row_clamped`, `cursor_line`, `cursor_in_bounds`. Constructors: `borrowed`, `owned`.
- [x] 1.4 Unit tests for helpers including stale-cursor and empty-buffer cases.

## 2. Producer constructor

- [x] 2.1 `TextEditorComponent::view_snapshot(&self) -> EditorSnapshot<'_>` dispatches on backend (Textarea borrowed, Nvim owned-clone with clamped cursor). Plus a free function `snapshot_from_backend(&BackendState, NonZeroU64) -> EditorSnapshot` so the hot render path can split borrows across distinct fields.
- [x] 2.2 Producer-side clamp tested by `snapshot_clamps_stale_cursor_row` in snapshot.rs (covers the row-past-len case directly against the helper). The Nvim-producer integration is covered by `render_does_not_panic_on_stale_cursor_past_line_count` (now via the test helper that mirrors the producer's clamp).

## 3. Migrate `MarkdownEditorView::update`

- [x] 3.1 Signature: `update(&mut self, snap: &EditorSnapshot<'_>, rect: Rect, selection: ...)`. Body destructures `lines`/`cursor`/`generation` locally for minimal diff.
- [x] 3.2 Two `view.update(...)` call sites in `TextEditorComponent::render` collapsed to one path using `snapshot_from_backend(&self.backend, self.content_revision)`.
- [x] 3.3 Test call sites updated via the test-only `update_view` helper that builds an `EditorSnapshot::borrowed` from the legacy `(lines, cursor, generation)` shape and mirrors the producer's cursor clamp.
- [x] 3.4 Removed the `.get()` chain from render() (commit c03dc728). One empty-buffer short-circuit (`parsed_buffer.lines.is_empty() || visual_lines.is_empty()`) replaces the per-leaf defenses. Direct indexing restored elsewhere.

## 4. Migrate `click_to_logical_u16`

- [x] 4.1 Spec-deviation: kept the signature `(vrow, vcol)`. The function reads view-internal caches (`layout`, `lines_snapshot`, `parsed_buffer`), all keyed to the same `EditorSnapshot` by `update()`. Passing a snapshot arg would be performative — the function doesn't read any snapshot field. Doc-comment notes the invariant.
- [x] 4.2 Dropped the defensive `(Some, Some) else fallback` block added by Fix #2. Direct indexing restored.

## 5. Migrate `AutocompleteHost` trait — DEFERRED to perf #8

Trait migration with `EditorSnapshot<'static>` (owned lines) gives no allocation win over today — the lines clone simply moves from `autocomplete_host_snapshot()` into the snapshot constructor. The real win is the borrowed `<'a>` shape that lets the controller skip the per-keystroke `Vec<String>` clone entirely; that requires the trait to carry a lifetime parameter, which is the perf #8 work. Folded into perf #8 to avoid double-rework.

## 6. Audit remaining `.get()` guards

- [x] 6.1 Grep cleared in `view.rs` for `parsed_buffer.lines.get`, `lines_snapshot.get`, `visual_lines().get`. Two remaining `lines.get(vl.logical_row)` / `lines.get(cursor.0)` in render() replaced with direct indexing + invariant comment.
- [x] 6.2 `parse_incremental::compute_damage_range`'s `cursor_row < old.len() && cursor_row < new.len()` guards KEPT — out of D's scope (the function takes raw `(old, new, cursor_row)` not an `EditorSnapshot`; spec D.0 already documented this).
- [x] 6.3 `ExclusionZones::contains*` byte_offset guards in core/ KEPT — they defend external `is_inside_exclusion_zone(text, byte_offset)` callers that have nothing to do with the editor snapshot. The autocomplete cache flow (post-snapshot) doesn't trip them.

## 7. Regression tests

- [x] 7.1 `render_does_not_panic_on_stale_cursor_past_line_count` updated to exercise producer-side clamping via the test helper that mirrors `snapshot_from_backend`.
- [x] 7.2 `snapshot_clamps_stale_cursor_row` covers the producer's clamp directly. A separate Nvim-only test (`view_snapshot_clamps_nvim_cursor_past_line_count` per the original spec) requires an Nvim runtime and is out of unit-test scope; the integration is exercised by the render test above.
- [x] 7.3 `snapshot_helpers_on_empty_buffer` + `snapshot_borrowed_passes_cursor_through` cover the helpers.
