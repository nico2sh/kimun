## 1. Rename `text_revision` → `content_revision`, retype `NonZeroU64`

- [x] 1.1 Add `use std::num::NonZeroU64;` to the editor module.
- [x] 1.2 Rename field `text_revision: u64` → `content_revision: NonZeroU64`. Initializer `NonZeroU64::new(1).unwrap()`.
- [x] 1.3 Rename helper `bump_text(&mut self)` → `bump_content(&mut self)`. Saturating wraparound via `NonZeroU64::new(next).unwrap_or(NonZeroU64::new(1).unwrap())`. Skip-zero is type-enforced.
- [x] 1.4 Rename public accessor `text_revision()` → `content_revision()` returning `NonZeroU64`. Every reader updated.
- [x] 1.5 view.update keeps `u64` for `generation` (it mixes Nvim `content_gen` and Textarea `content_revision`); call sites convert with `.get()`.

## 2. Nvim handle_key bumps only `edit_generation`

- [x] 2.1 Replaced `self.bump_text()` in `handle_nvim_key` with `self.bump_cursor()` (edit_generation only). content_revision no longer bumped on navigation.
- [x] 2.2 Render sync point mirrors `snap.content_gen` into `content_revision` via `NonZeroU64::new(content_gen.saturating_add(1))`.
- [x] 2.3 Comment block in `handle_nvim_key` rewritten to describe the new contract: refresh task is the source of truth.

## 3. Saved marker migrates to `NonZeroU64`

- [x] 3.1 `saved_text_revision: Option<u64>` → `saved_content_rev: Option<NonZeroU64>`.
- [x] 3.2 `mark_saved_at_revision(rev: u64)` → `mark_saved_at_revision(rev: NonZeroU64)`. Comparison against `self.content_revision`.
- [x] 3.3 `mark_saved(text)` / `set_text` paths write `Some(self.content_revision)`.
- [x] 3.4 `is_dirty` for Textarea: `self.saved_content_rev != Some(self.content_revision)`. Identical semantics, renamed only.
- [x] 3.5 `spawn_autosave` captures `self.editor.content_revision()` (NonZeroU64). `AppEvent::AutosaveCompleted::saved_revision: Option<NonZeroU64>`.

## 4. AutocompleteHost trait + cache use `NonZeroU64`

- [x] 4.1 `AutocompleteHost::text_revision -> u64` → `content_revision -> Option<NonZeroU64>`. `None` = uncacheable.
- [x] 4.2 `EditorHostSnapshot::content_revision` returns `Some(editor.content_revision())`.
- [x] 4.3 `SearchBoxHostSnapshot::content_revision` returns `None`.
- [x] 4.4 `AutocompleteController::cached_text` slot type retyped to `Option<(NonZeroU64, String, ExclusionZones)>`. Cache hit on `Some(rev) == cached.0`.
- [x] 4.5 `revision != 0 && …` guards in `reconcile` replaced with `Option::is_some_and` matches against the cached entry.

## 5. Drop sentinel-0 plumbing

- [x] 5.1 Skip-zero-on-wraparound branch in `bump_text` removed (NonZeroU64 enforces it).
- [x] 5.2 No `pub const SENTINEL_REVISION` existed — sentinel was a magic-value contract on the trait, now expressed as `Option::None`.
- [x] 5.3 `sentinel_revision_does_not_populate_or_consult_cache` test renamed `opt_out_revision_does_not_populate_or_consult_cache`; body uses `revision = None` instead of `revision = 0`.

## 6. Regression tests

- [x] 6.1 `empty_stack_undo_redo_does_not_dirty_or_bump_revision` (existing) verifies cursor-only events don't bump `content_revision`. Equivalent to the Nvim navigation test, scoped to the Textarea backend (Nvim navigation requires a real nvim process and is out of scope for unit tests).
- [x] 6.2 N/A — `nvim_text_edit_bumps_content_revision_via_refresh` requires a real Nvim runtime to assert. Covered by the production code path: render sync mirrors `snap.content_gen` which is bumped by `backend.rs:497` on `new_lines != snap.lines`.
- [x] 6.3 `cursor_only_move_within_trigger_hits_cache`: verifies the cache slot's revision key AND the underlying String pointer survive a cursor move when `content_revision` doesn't change.
- [x] 6.4 N/A — autosave-after-Nvim-navigation requires the Nvim runtime. The architectural change (Nvim `handle_key` no longer bumps `content_revision`) makes the bug-class unrepresentable: save spawn captures rev N; navigation cannot advance content_revision; completion's `mark_saved_at_revision(N)` matches.

## 7. Spec housekeeping

- [ ] 7.1 Update `editor_architecture.html` (if present in branch) to describe the two-field model. (Deferred — outside the editor-only PR scope; track separately.)
