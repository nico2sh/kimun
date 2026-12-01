# Decouple `text_revision` into cache-key + save-token

## Why

`TextEditorComponent::text_revision` is overloaded today: it is BOTH the
autocomplete cache key ("buffer text changed since I last looked")
**and** the autosave correlation token ("did the buffer get further
edits while my save was in flight?").

The two concerns have incompatible semantics:

- The cache key wants to flip **only when buffer text actually changed**
  — otherwise the controller's `cached_text` slot invalidates on every
  cursor move and the cache becomes useless.
- The save token wants to flip **on any state mutation an autosave
  might miss** — even pure navigation keys on the Nvim backend, because
  the backend's reverse-refresh task could have produced a mutation
  the autosave does not yet know about.

The branch's commit history shows the resulting ping-pong:

- `9dab9c3e fix(editor): nvim path bumps cursor counter, not text_revision`
- `9f808459 fix(editor): nvim path bumps text_revision so autosave loses no edits`

…both pulling the lever in opposite directions, neither actually
solving the underlying conflation. The current state (Nvim
unconditionally bumps `text_revision` on every keystroke including
navigation) "works" only because no current consumer reads
`text_revision` cross-backend for cache purposes.

The next consumer that uses `text_revision` as either signal in the
wrong context will reintroduce the bug.

## What Changes

Rename `text_revision` → `content_revision`, type as
`NonZeroU64`, and enforce its content-only contract for every
backend:

- `content_revision: NonZeroU64` — bumps **only** when the buffer's
  text content changes. Backends assert this discipline:
    - the Textarea backend bumps on every text-mutating shortcut /
      insertion / deletion (unchanged from today);
    - the Nvim backend bumps from its reverse-refresh task only when
      `snap.lines` actually changed (today the editor bumps on EVERY
      Nvim keystroke including navigation; this is the bug).
- `edit_generation: u64` — existing field, kept as-is. Bumps on
  every input event (text or navigation). Drives view-cache
  invalidation. Nvim's `handle_key` keeps bumping this; that is the
  right place for the "any input happened" signal.

Both autosave correlation AND autocomplete cache invalidation key on
`content_revision`. The earlier spec drafts proposed a separate
`mutation_token` for save correlation; that is wrong — keying save
correlation on an any-input counter re-introduces the original
Nvim-navigation-invalidates-completion bug. Save correlation must be
content-only.

`AutocompleteController::cached_text` keys on `content_revision`. The
conservative-bump comment in `handle_nvim_key` (mod.rs:1117-1138)
goes away.

## Capabilities

### Modified Capabilities

- `editor-rendering` (implicit): no observable user behavior change.
  Internal counter discipline only.

## Impact

- **TUI editor**: `text_revision` renamed to `content_revision` and
  retyped as `NonZeroU64`. `bump_text` renamed `bump_content`. Nvim's
  `handle_key` stops bumping content_revision (keeps bumping
  edit_generation). The reverse-refresh task is the source of truth
  for Nvim content changes via `snap.content_gen`.
- **Autocomplete host trait**: `text_revision` →
  `content_revision`. Returns `Option<NonZeroU64>` — `None`
  expresses "uncacheable" (search-box modal) cleanly, replacing
  today's magic-value-0 convention.
- **Drop sentinel-0 plumbing**: the skip-zero-on-wraparound trick in
  `bump_text` (mod.rs:989), the `revision != 0 && …` guards in
  autocomplete `reconcile`, and the magic constant in
  `SearchBoxHostSnapshot` all go away.
- **Tests**: existing Nvim navigation tests now assert
  content_revision STAYS while edit_generation BUMPS. New tests
  verify cache survival on Nvim navigation.
- **No external API change**: PR only touches editor internals.

## Performance impact

None. Both counters are u64 increments. Identical cost to the current
single counter; the autocomplete cache STOPS thrashing on Nvim
navigation, recovering the cache-hit ratio the host-snapshot caching
was designed for.
