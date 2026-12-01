# Atomic `EditorSnapshot` to retire stale-cursor guards

## Why

The branch adds defensive `.get()` guards in at least three places
because `cursor`, `lines`, and derived caches (`parsed_buffer.lines`,
`layout.visual_lines`, `ExclusionZones.text_len`) are passed around
as **separate values** and can drift out of sync for a frame:

- `view.rs render()` — guards `lines.get()`, `visual_lines.get()`,
  `parsed_buffer.lines.get()` against the cursor (commit `c03dc728`).
- `view.rs click_to_logical_u16` — same guard pattern (added in this
  review).
- `parse_incremental::compute_damage_range` — guards `cursor_row <
  old.len()` and `cursor_row < new.len()`.
- `core/note/content_extractor::ExclusionZones::contains*` — re-checks
  `byte_offset > self.text_len` because zones cache the buffer's
  length and the buffer itself can shrink underneath them.

Each guard was added in response to a panic. The shared root cause is
that the Nvim backend delivers `(lines, cursor, content_gen)` as one
`NvimSnapshot` struct, but downstream code immediately unpacks it and
passes the pieces around as independent values. Anywhere along that
chain, a stale `cursor.0` can outlive its `lines`.

Tests cover render only (`render_does_not_panic_on_stale_cursor_…`)
and now mouse-click. Every NEW read of cursor-indexed state (selection
highlight, breadcrumb, inline image preview) is one missed `.get()`
away from a panic.

## What Changes

Introduce an atomic `EditorSnapshot` struct that is the **only** way
to read cursor + buffer + revision together:

```rust
pub struct EditorSnapshot<'a> {
    /// `Cow` so the Textarea backend can borrow its lines directly
    /// (zero-cost) while the Nvim backend hands us an owned clone
    /// (the lines live behind `Arc<Mutex<NvimSnapshot>>`, so a
    /// borrowed view would have to hold the `MutexGuard` for the
    /// snapshot's lifetime — awkward and prevents readers from
    /// being `&self` methods).
    pub lines: std::borrow::Cow<'a, [String]>,
    pub cursor: (usize, usize),
    /// Content identity at snapshot construction. `NonZeroU64`
    /// per [[decouple-text-revision]]. Used as the autocomplete
    /// cache key.
    pub content_revision: std::num::NonZeroU64,
}

impl<'a> EditorSnapshot<'a> {
    /// Cursor as a row index guaranteed in-bounds for `lines`,
    /// clamped to the last row when stale.
    pub fn cursor_row_clamped(&self) -> usize;

    /// Cursor row's logical line. Empty when `lines` is empty.
    pub fn cursor_line(&self) -> &str;

    /// True when the cursor refers to a row that exists in `lines`.
    pub fn cursor_in_bounds(&self) -> bool;
}
```

Producers (`TextEditorComponent::view_snapshot`) build the struct.
Consumers (view.rs, click handler, autocomplete host) take
`&EditorSnapshot<'_>` and never `(lines, cursor)` separately.

`parse_incremental::compute_damage_range` keeps its today's
`(old, new, cursor_row)` shape — `old` is the view's stored
`lines_snapshot` (owned, prior frame), not a real producer snapshot.

The downstream `.get()` guards become unnecessary because the
snapshot guarantees the cursor / lines relationship at construction
time: a stale Nvim cursor is clamped at the producer, not at every
consumer.

Note: the original D draft also referenced a `mutation_token` field;
that concept was dropped in A.0 (see
[[decouple-text-revision]]). `EditorSnapshot` carries
`content_revision` only.

## Capabilities

### Modified Capabilities

- `editor-rendering`, `autocomplete-controller`: same observable
  behavior, fewer panic sites.

## Impact

- **TUI editor**: new `EditorSnapshot` struct in `text_editor/`.
  `MarkdownEditorView::update` signature: `(lines, cursor, …)` →
  `(snapshot, rect, selection)`. `AutocompleteHost::buffer_text` etc.
  receive the same shape.
- **Nvim backend**: `NvimBackend::snapshot()` clamps cursor to
  `lines.len()-1` at the moment of snapshot construction.
- **Stale-cursor guards retired**: 8+ `.get()` calls across view.rs
  and content_extractor.rs revert to direct indexing, with a comment
  pointing at the `EditorSnapshot` invariant.
- **Tests**: existing stale-cursor regression tests stay (they now
  exercise the producer-side clamping); panic surface is structurally
  smaller.

## Performance impact

None. Constructing the snapshot is a struct literal with borrows.
Borrowed shape avoids the existing `lines_snapshot.to_vec()` cost
(see related [[arc-lines-snapshot]] perf change for that).
