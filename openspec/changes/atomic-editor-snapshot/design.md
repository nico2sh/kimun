# Design — `EditorSnapshot`

## Today's drift surface

```text
NvimBackend::snapshot() ──► NvimSnapshot { lines, cursor, content_gen, … }
                                  │
              unpacked into individual fields by consumers
                                  ▼
   ┌──────────────┬──────────────────┬───────────────────┐
   ▼              ▼                  ▼                   ▼
 view.rs       click handler   parse_incremental   autocomplete host
   │              │                  │                   │
   │              │                  │                   │
   ▼              ▼                  ▼                   ▼
 .get()        .get()             cursor < lines.len()  byte_offset > text_len
```

Every leaf defends locally because the producer's atomicity is
discarded at the parent's first borrow.

## After

```text
NvimBackend::snapshot() ──► EditorSnapshot { lines: &[..], cursor, … }
                                  │
                       passed as &EditorSnapshot
                                  ▼
   ┌──────────────┬──────────────────┬───────────────────┐
   ▼              ▼                  ▼                   ▼
 view.rs       click handler   parse_incremental   autocomplete host
                       (no leaf-level guards)
```

The snapshot's constructor is the *only* place that owns the "cursor
must be in-bounds for these lines" invariant. Producers clamp; readers
trust.

## Producer-side clamp

The snapshot constructor lives on `TextEditorComponent` (one entry
point for both backends) and dispatches on the backend:

```rust
impl TextEditorComponent {
    pub fn view_snapshot(&self) -> EditorSnapshot<'_> {
        match &self.backend {
            BackendState::Textarea(ta) => {
                let cursor = cursor_tuple(ta);
                // Textarea owns its lines and is single-threaded —
                // borrow directly; no clone.
                EditorSnapshot {
                    lines: Cow::Borrowed(ta.lines()),
                    cursor, // textarea-owned: always in-bounds
                    content_revision: self.content_revision,
                }
            }
            BackendState::Nvim(nvim) => {
                let snap = nvim.snapshot.lock().unwrap_or_else(|p| p.into_inner());
                let cursor_row = snap.cursor.0.min(snap.lines.len().saturating_sub(1));
                // Lines live behind a `Mutex`; clone so we can drop
                // the guard before returning. Same cost as today's
                // `snap.lines.clone()` in the render path — D's
                // perf win is on the Textarea path (#7).
                let cloned = snap.lines.clone();
                let rev = NonZeroU64::new(snap.content_gen.saturating_add(1))
                    .unwrap_or(NonZeroU64::new(1).unwrap());
                EditorSnapshot {
                    lines: Cow::Owned(cloned),
                    cursor: (cursor_row, snap.cursor.1),
                    content_revision: rev,
                }
            }
        }
    }
}
```

The `Cow::Borrowed` variant ties its lifetime to `&self`, so the
returned snapshot may not outlive a mutating call on the editor —
exactly the constraint we want.

## Reader call site, before/after

Before:

```rust
pub fn render(&mut self, lines: &[String], cursor: (usize, usize), …) {
    if let Some(parsed) = self.parsed_buffer.lines.get(cursor.0)
       && let Some(vl) = self.layout.visual_lines().get(cursor_vrow)
    { … }
}
```

After:

```rust
pub fn render(&mut self, snap: &EditorSnapshot<'_>, …) {
    // snap.cursor.0 is guaranteed in-bounds for snap.lines.
    let parsed = &self.parsed_buffer.lines[snap.cursor.0];
    let vl = &self.layout.visual_lines()[cursor_vrow];
    …
}
```

…provided the view's own caches (`parsed_buffer`, `layout`) are also
kept in lockstep with the snapshot. That is already true:
`update(snap)` rebuilds them from `snap.lines`, so any internal cache
is consistent with the snapshot it was built from. The drift was
between the *external* `cursor` and *external* `lines`; once they
are one value, the internal caches inherit the invariant.

## `ExclusionZones` integration

`ExclusionZones::from_text(text)` already records `self.text_len =
text.len()`. The `contains*` defensive checks against `byte_offset >
self.text_len` exist because callers might query with an offset
derived from a *different* (newer) buffer text.

After this change, the cache is keyed on the snapshot's
`content_revision`: a controller that holds a cached `ExclusionZones`
checks `cached_rev == snap.content_revision` before serving any
`contains` query. The internal `text_len` guard becomes a
debug-assert.

## Migration strategy

1. Add `EditorSnapshot` type in `text_editor/snapshot.rs`. No
   consumers yet.
2. Add `TextEditorComponent::view_snapshot()` (dispatches on backend
   internally — single producer entry point).
3. Switch `MarkdownEditorView::update` signature. Update all callers.
4. Switch `click_to_logical_u16` signature. Update mouse-event
   handler.
5. Switch `AutocompleteHost::buffer_text` / `cursor_offset` /
   `content_revision` to `buffer_snapshot(&self) -> EditorSnapshot`.
   The cache key already aligns with [[decouple-text-revision]].
6. Once all readers consume `EditorSnapshot`, audit the `.get()`
   guards and remove the ones the invariant subsumes.

`parse_incremental::compute_damage_range` is intentionally NOT in
this migration — its `(old, new, cursor_row)` shape is correct:
`old` is the view's stored `lines_snapshot` (previous frame, owned),
which is not produced by `view_snapshot()`. Tying it to
`EditorSnapshot` would force the view to retain two snapshots per
update for no benefit.

Each step is an independent PR.
