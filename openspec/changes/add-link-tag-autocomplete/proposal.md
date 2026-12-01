## Why

Typing wikilinks and hashtags today requires the user to remember exact note titles and existing tag spellings, then type them by hand. Misspellings silently break links or create duplicate tags. An inline autocomplete suggesting matching notes and tags as the user types `[[` or `#` would make linking and tagging fast, discoverable, and consistent — while preserving Markdown header syntax for `#` at column 0.

## What Changes

- Add an inline floating autocomplete popup in the text editor that triggers on `[[` (wikilinks) and `#` (hashtags) and lists matching notes / existing tags.
- Reuse the same popup in the search box for `#` (tag) queries; wikilinks are not relevant in search.
- Disambiguate `#`: if the cursor is at column 0, do **not** trigger autocomplete on the bare `#` (it may be a Markdown header). Trigger once a non-space character follows the `#` — at which point it is unambiguously a hashtag, since headers require a space after `#`.
- Accept selection with Tab or Enter; dismiss with Esc; navigate with arrow keys.
- For wikilinks, accepting a suggestion inserts the note name and auto-closes the `]]`.
- For hashtags, accepting inserts the tag text up to the trigger word boundary.
- The popup is non-blocking: the user can keep typing to refine the filter, or ignore it and continue writing — it disappears when the trigger context no longer applies (whitespace ends the word, cursor moves out, etc.).
- Core exposes new query APIs for "notes matching prefix" and "tags matching prefix" so suggestions are sourced from the index rather than computed in the TUI.

## Capabilities

### New Capabilities

- `editor-autocomplete`: inline autocomplete popup behavior for wikilinks and hashtags in the editor and search box, including trigger detection, suggestion sourcing from core, and disambiguation between hashtags and Markdown headers.

### Modified Capabilities

<!-- None — no existing openspec specs in this repo yet. -->

## Impact

- **Core** (`core/`): new public query APIs to fetch note-title prefix matches and tag prefix matches. Lives alongside existing search/index code. Must continue to return `VaultPath` for note references.
- **TUI editor** (`tui/src/components/text_editor/`): new autocomplete state machine (trigger detection, active range, selection index), new floating popup widget, key-event routing changes so Tab / Enter / Esc / arrows are intercepted while the popup is active.
- **TUI search box** (`tui/src/components/single_line_input.rs` / note browser search provider): wire the same popup to `#` triggers in the search input.
- **Indexing**: existing tag and note indexes are reused; no new persistent storage. May need a small in-memory cache to keep suggestions snappy on every keystroke.
- **No breaking changes**: this is purely additive UI; users who never type `[[` or `#` see no difference.
