# Design — Decouple `text_revision`

## Today's coupling

```text
                  ┌──────────────────────────┐
text_revision  ───┤  autocomplete cache key  │
   (one u64)      │  (cached_text slot)      │
       │          └──────────────────────────┘
       │
       │          ┌──────────────────────────┐
       └──────────┤  autosave correlation    │
                  │  (mark_saved_at_revision)│
                  └──────────────────────────┘
```

Both consumers read the same field, with conflicting bump policies.

## After

```text
content_revision : NonZeroU64  ────►  autocomplete cache key
   (text actually changed)        AND  autosave correlation
                                  AND  is_dirty marker

edit_generation  : u64         ────►  view cache invalidation
   (any input we consumed)
```

`content_revision` is the single source of truth for "is the buffer
different from the last save / cache snapshot". `edit_generation`
(existing field) keeps its today's role: bump-on-anything so the
view layer can short-circuit cursor-only renders without touching
the parser. The earlier draft proposed `mutation_token` for save
correlation — that re-introduces the original Nvim bug where
navigation keys invalidate save completion. Save correlation must be
content-only.

## Bump matrix

| Event                                  | content_revision | edit_generation |
|----------------------------------------|------------------|-----------------|
| Textarea: typed char / paste / delete  | bump             | bump            |
| Textarea: cursor move (arrow/home/end) | no               | bump            |
| Nvim: text-mutating key (i/o/dd/p)     | bump (via refresh) | bump          |
| Nvim: navigation key (h/j/k/l)         | no               | bump            |
| Nvim: refresh task observes new lines  | bump             | no (no input)   |
| `set_text` (programmatic load)         | bump (if content differs) | bump   |

The Nvim backend bumps `content_revision` from its reverse-refresh
task — *only* when `snap.lines` actually changed — so the "is text
different" question is answered by the backend rather than guessed by
the dispatch layer. The editor reads the snapshot's `content_gen`
at every render sync point (existing code path) and mirrors it into
its `content_revision` field. No new channel needed.

## Why `NonZeroU64` for `content_revision`

Lets us drop the magic-value sentinel in the autocomplete-host trait
(`text_revision() -> u64`, where 0 means "do not cache"). The host
returns `Option<NonZeroU64>` instead. None = uncacheable (search-box
modal). Type-checked, no skip-zero-on-wraparound dance, no `revision
!= 0 && …` guard at the call site.

## Migration steps

1. Rename `text_revision` → `content_revision`, retype to
   `NonZeroU64`. Field initializer `NonZeroU64::new(1).unwrap()`.
   Helper `bump_content` replaces `bump_text`. `edit_generation`
   stays as-is.
2. Nvim: `handle_key` drops its unconditional content bump (keeps
   `edit_generation` bump). The render sync point mirrors
   `snap.content_gen` into `content_revision`.
3. `saved_text_revision: Option<u64>` → `saved_content_rev:
   Option<NonZeroU64>`. `mark_saved_at_revision` takes
   `NonZeroU64`.
4. `AutocompleteHost::text_revision` → `content_revision` returning
   `Option<NonZeroU64>`. `SearchBoxHostSnapshot` returns `None`.
   Drop `revision != 0 && …` guards.
5. Drop the skip-zero-on-wraparound branch in the old `bump_text`.

Steps 1-2 land first because they touch the most code; 3-5 are
mechanical follow-ups.
