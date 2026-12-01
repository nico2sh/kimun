# 0010. SearchList gains an in-place row-mutation seam for the file list

Date: 2026-06-09

## Status

Accepted

## Context

`SearchList` is the one module behind every query-input-over-a-list surface in
the TUI. Its rows are populated exclusively by re-running a **Row source**
(`reload()` / `navigate()`); there is no way to touch a single row. Reflecting
a vault change — create, delete, rename, move — has always meant a full
listing rebuild (`SidebarComponent::refresh_if_showing` → `navigate` →
`browse_vault`). `CONTEXT.md` documents the Row source as *the* seam that
supplies rows, and "rebuild from source" is the module's working assumption.

The **open-note marker** and its title-sync break that assumption for one
surface. The FILES drawer must:

- flag the row of the note currently open in the editor, and
- keep that row's title in step as the note is edited — the title is the
  note's first body line, recomputed by `save_note`, and autosave fires on a
  short interval while the note stays open.

Driving those through full reloads would re-query the directory on *every
autosave*, rebuild and re-rank the whole list, and visibly reorder rows as the
first line is typed. That is wasteful and jarring for a one-row text change.

## Decision

Add one narrow, generic method to `SearchList`:

```rust
pub fn update_rows(&mut self, mutate: impl FnMut(&mut R) -> bool) -> bool
```

It applies `mutate` to each row; if any call returns `true` it re-runs
`recompute_display()` and returns whether anything changed. `SearchList` stays
ignorant of `FileListEntry` and vault paths — the **sidebar** layers the
path-matched operations on top (`update_note_row`, the rename update, and the
marker re-stamp), matching by `is_like`.

Targeted updates **do not re-sort**: a mutated row keeps its position, so a row
never jumps while its first line is being typed. The filter is still re-applied
(`recompute_display`), so a row may drop out if it stops matching an active
type-to-filter query. Strict sort order self-corrects on the next full reload.

The split is deliberate:

- **Targeted `update_rows`** — autosave/`try_save` title sync, same-dir note
  rename (`EntryRenamed`), and re-stamping the **open-note marker** after a
  load. Frequent or single-row; position-stable.
- **Full reload** (unchanged) — `EntryCreated`, `EntryDeleted`, `EntryMoved`
  (cross-dir add/remove), and directory `EntryRenamed`. Structural changes
  where rows appear, disappear, or reorder en masse.

## Consequences

- `update_rows` is the first API that mutates `SearchList` rows outside the Row
  source. New callers must justify why a full reload is wrong; the default for
  structural changes stays "reload from source." A second unrelated in-place
  mutator is a review smell — revisit this ADR if one appears.
- Because `is_open` rides on the row and a reload rebuilds rows without it, the
  sidebar must re-stamp the marker after every load completes. That re-stamp is
  itself an `update_rows` call.
- The listing can sit briefly out of strict sort order after a title change or
  rename, until the next navigate/reload. Accepted in exchange for position
  stability while editing.
