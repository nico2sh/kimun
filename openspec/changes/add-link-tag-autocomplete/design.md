## Context

Kimun is a Markdown-based note app split into a `core` library (file ops, indexing, search, parsing) and a `tui` crate (presentation + interaction). Notes can reference each other with wikilinks `[[Title]]` and can be labeled with inline hashtags `#tag`. Both are already parsed by `core::note::content_extractor` and stored in the SQLite index (`core/src/db`), which exposes search functions such as `search_terms`, `search_note_by_name`, and a hashtag-aware search syntax in the search box.

Today, typing a wikilink or a hashtag is a blind operation: the user has to remember exact note titles and tag spellings, and a typo silently creates a broken link or a new duplicate tag. The information needed for a great autocomplete already exists in the index — it just is not exposed to the editing surface.

The editor is implemented in `tui/src/components/text_editor/` and has two pluggable backends (`Backend::Textarea(ratatui_textarea)` and `Backend::Nvim`). The search box is a single-line input in `tui/src/components/single_line_input.rs` driven by the note browser. All UI is rendered with ratatui.

The user has chosen the UI direction (from the propose-time questionnaire):

1. Floating popup at the cursor (VSCode/Obsidian style).
2. Hashtag/header disambiguation: at column 0, defer the autocomplete until the next character; if that next character is not a space, open the popup (since headers always have `# `). Anywhere else, open immediately.
3. Tab or Enter accepts; Esc dismisses; arrows navigate.
4. Same popup is wired into the search box for `#`.

## Goals / Non-Goals

**Goals:**

- Add a single, reusable autocomplete popup that works in both the editor and the search box.
- Source all suggestions from `core` through new public APIs; the TUI never re-implements search.
- Preserve full Markdown header behavior — never insert anything the user did not explicitly accept.
- Keep keystroke latency imperceptible (target: < 16 ms per filter on a vault of ~10k notes / ~1k tags).
- Support both editor backends. For `Backend::Nvim`, the popup is best-effort and may be a no-op in the first iteration (see Risks).
- Be additive — users who never type `[[` or `#` see no change.

**Non-Goals:**

- Auto-creating tags or notes from accepted suggestions. Accepting only inserts text; whether the target note exists is unchanged from today.
- Fuzzy/ranked AI-style suggestions. Plain prefix + substring matching is enough for v1.
- Snippet expansion, multi-cursor support, or any general-purpose completion framework.
- Autocomplete inside the nvim backend's own buffer (handled by nvim plugins; we just keep the TUI popup turned off there).
- Wikilink autocomplete in the search box (the search syntax has no `[[` operator).

## Decisions

### D1: A single `AutocompletePopup` component, parameterized by trigger

We add one ratatui widget `AutocompletePopup` in `tui/src/components/`, parameterized by a `TriggerKind` (`Wikilink` or `Hashtag`) and a `Vec<Suggestion>`. Both the editor and the `SingleLineInput` host it through a small `AutocompleteHost` trait that the input layer implements. The host is responsible for:

- Computing the current trigger context (`Option<TriggerContext { kind, query, replace_range }>`) from its own buffer state.
- Calling the core query API when the context changes (debounced).
- Routing key events to the popup first when it is open.
- Applying the chosen suggestion to its own buffer.

**Alternatives considered:**

- *Per-surface implementation*: two separate popups, one in editor and one in search. Rejected — same UX, same key handling, same async query plumbing; one widget is simpler to maintain and guarantees consistent behavior.
- *Generic completion framework with providers*: overkill for two trigger types; introduces abstraction we cannot justify until a third trigger appears.

### D2: Trigger detection is a pure function over the buffer + cursor

Trigger detection (do we open a popup? what is the query? what range will be replaced on accept?) is implemented as a pure function `detect_trigger(text: &str, cursor: usize) -> Option<TriggerContext>` in a new module `tui/src/components/autocomplete/trigger.rs`. This keeps the rules unit-testable without instantiating a ratatui widget or an editor.

The function applies these rules (all positions are **byte offsets**; "start of line" means the byte position immediately after the preceding `\n` or position `0` at start of buffer — never a display column on a wrapped line):

- Walk backwards from `cursor - 1` until we hit either `[[`, a `#`, a whitespace, or the start of line / start of buffer.
- If we find `[[` first with no intervening whitespace or newline:
  - If we have already walked past a `|` character (i.e. cursor is inside the alias portion of `[[target|alias]]`): return `None`. Autocomplete only operates on the target.
  - Otherwise: `Wikilink` trigger; query is the text between `[[` and the cursor (or between `[[` and the `|` if a `|` is found before the cursor); replace_range is `[start_after_brackets, cursor_or_pipe)`.
- If we find `#` first with no intervening whitespace:
  - If the `#` is at the start of a line AND the cursor equals the position immediately after the `#` (nothing typed yet): return `None` — wait for the next character. Header-disambiguation rule.
  - If the `#` is at the start of a line AND the character right after the `#` is a space: return `None` — this is a header.
  - Otherwise: `Hashtag` trigger; query is the text between `#` and the cursor; replace_range is `[start_after_hash, cursor)`.
- Exclusion zones: if the cursor is inside an inline code span, fenced code block, frontmatter, or already-closed wikilink, return `None`. **D2a (decision)**: add a new `pub fn is_inside_exclusion_zone(text: &str, byte_offset: usize) -> bool` in `core::note::content_extractor` that wraps the existing `pub(crate)` range helpers (`code_char_ranges`, `md_link_char_ranges`, `md_wikilink_char_ranges` at `core/src/note/content_extractor.rs:284,321,333`). The TUI calls this new public function from `detect_trigger`. This keeps the exclusion truth in one place and avoids re-implementing parser logic in the TUI.

This pure function is the single source of truth for "are we autocompleting right now?" — used by both the editor host and the search box host.

**Alternatives considered:**

- *Wire the trigger off keystroke events* (e.g. "when user types `[` and previous char was `[`, open popup"). Rejected — it can't recover state after cursor moves, paste, undo, etc. Recomputing from buffer + cursor is robust to all edits.

### D3: New core APIs for prefix queries

Add two new functions in `core` (likely on the existing `NoteVault` / db module):

```rust
// In core (signatures illustrative; exact module placement TBD in tasks)
pub async fn suggest_notes_by_prefix(&self, prefix: &str, limit: usize)
    -> Result<Vec<NoteSuggestion>>;

pub async fn suggest_tags_by_prefix(&self, prefix: &str, limit: usize)
    -> Result<Vec<TagSuggestion>>;

// `name` is the note's filename without extension — this is the string a wikilink
// targets, since wikilinks are stored by name, not by full vault path
// (see core/src/db/mod.rs: "wikilinks stored without path"). Prefix matching is
// against `name`. `path` is the full VaultPath, returned only for UI disambiguation
// when multiple notes share the same name.
pub struct NoteSuggestion { pub name: String, pub path: VaultPath }
pub struct TagSuggestion  { pub label: String, pub usage_count: u32 }
```

Both are backed by SQL queries against the existing index. Notes use a case-insensitive prefix `LIKE` on the existing `noteName` column (see `core/src/db/mod.rs:248`) with exact-prefix matches floated first, then alphabetical by name.

Tags are computed dynamically — the `labels` table has no `usage_count` column today (verified `core/src/db/mod.rs:281-288`), so `suggest_tags_by_prefix` runs roughly:

```sql
SELECT name, COUNT(*) AS cnt
FROM labels
WHERE name LIKE ?1
GROUP BY name
ORDER BY cnt DESC, name ASC
LIMIT ?2
```

This avoids a schema migration and keeps the count always accurate. `usage_count` on `TagSuggestion` is populated from the `cnt` aggregate.

`limit` caps the result set (default 50). The TUI applies a tighter visible window (default 8 rows) for rendering and scrolls within the fetched result set; the popup is height-bounded and shows a directional overflow indicator (`▲` / `▼` glyph plus optional `(n more)` counter) whenever items exist outside the visible window. See spec requirement "Bounded popup size with scroll and overflow indicator".

Returning `VaultPath` (not `PathBuf`) for notes respects the project rule that core's public API uses vault paths for note operations.

**Alternatives considered:**

- *Reuse `search_terms`*: the existing function targets a search syntax with operators, ordering, breadcrumbs, etc. A dedicated prefix API is simpler, cheaper, and keeps the autocomplete code path independent from search-syntax evolution.
- *Stream results*: not worth the complexity for a small bounded `limit`.

### D4: Debounce on the TUI side, not core

The TUI host debounces queries (~30 ms) so rapid typing produces at most one in-flight request per trigger context. The most recent query result wins; older results are dropped if they arrive late. Core APIs themselves stay synchronous-in-flavor (`async` but eager).

### D5: Key event interception while popup is open

The editor and the search box already have their own key dispatch. When the popup is open, the host calls `popup.handle_key(event)` first; the popup returns an outcome:

- `Consumed(Action::None)` — keystroke was navigation, swallow it.
- `Consumed(Action::Accept(suggestion))` — apply suggestion to host buffer, close popup.
- `Consumed(Action::Dismiss)` — close popup, do not change buffer (Esc).
- `NotHandled` — host processes the key as usual (and then recomputes the trigger context, which may close the popup naturally).

This keeps the popup's input model self-contained and avoids each host re-implementing arrow / Tab / Enter / Esc handling.

### D6: Wikilink acceptance auto-closes brackets

When the user accepts a wikilink suggestion, the host inserts the chosen note's **name** (`NoteSuggestion.name` — filename without extension, never the full path) and, if the next two characters in the buffer are not already `]]`, inserts `]]` after it. Cursor lands after `]]`. This matches Obsidian behavior, removes the friction of typing the closing brackets after picking from a popup, and stays consistent with how core stores wikilink targets (by name, not by path). When two notes share the same name, the popup lists both rows with their paths shown as dimmed secondary text so the user can pick the right one visually, but the inserted text is identical for both — name collisions are an existing vault-design concern, not something autocomplete tries to solve.

We do **not** auto-close brackets on the opening `[[` keystroke itself — that would interfere with users who type out wikilinks manually and is a separate scope.

### D7: Editor backend handling

Only `Backend::Textarea` gets the autocomplete in v1. For `Backend::Nvim`, the embedded neovim instance owns its input; we keep the popup disabled there and document the choice. Nvim users already have their own completion ecosystem. This is recorded as an Open Question for follow-up.

## Risks / Trade-offs

- **[Risk] Trigger detection is subtle and easy to get wrong** (inside code spans, inside frontmatter, inside other wikilinks, on Windows CRLF lines). → Mitigation: keep `detect_trigger` pure and unit-test it heavily, including all the edge cases already covered by `content_extractor`'s hashtag tests. Reuse exclusion predicates from `content_extractor` rather than re-implementing them.
- **[Risk] Per-keystroke queries cause UI jank on big vaults.** → Mitigation: debounce; cap result set at 50; SQL `LIKE 'prefix%'` over indexed columns is sub-millisecond at the scales we expect. Add a small LRU on prefix → results in the TUI for repeated keys.
- **[Risk] Accepting a tag/note that no longer exists by the time the query lands.** → Mitigation: this is fine — we only insert text. The reference may resolve later if the note is created, exactly as today.
- **[Risk] Header disambiguation rule surprises users who do type `#header` without a space** (some Markdown variants accept it). → Mitigation: the rule matches CommonMark; if a user types `#h` at column 0, we open the popup *and* the text is also a valid header in the lax parsers — accepting a suggestion does no harm, and Esc keeps the literal text. The cost of the false positive is one Esc keystroke.
- **[Trade-off] One popup shape instead of context-specific UIs.** A specialized "tag chip" UI could be richer (color, usage count badge), but a uniform list keeps cognitive load low and code small. Usage count can still appear as a right-aligned hint in the list.
- **[Trade-off] Wikilink autocomplete is editor-only.** Skipping it in the search box keeps search-syntax surface area unchanged.

## Migration Plan

- **Rollout**: feature is additive and has no persisted state changes. Ship behind no feature flag — if it misbehaves it can be disabled by reverting the host wiring (one match arm in the editor key dispatcher, one in the search box).
- **Rollback**: revert the PR; index schema is untouched. Users lose autocomplete but retain all current editor / search behavior.
- **Data**: no migrations.

## Open Questions

- Should the popup show a preview of the note's first line or breadcrumb under each wikilink suggestion? (Adds value but doubles row height; decide during UI polish.)
- Should we implement basic substring fallback if no prefix match exists, or strictly prefix-only? (Recommendation: prefix-first sort, then substring as fallback within the same `limit`.)
- Nvim backend: add a `kimun://autocomplete` companion (RPC) to surface our popup, or leave to nvim's own completion plugins? (Defer to follow-up change.)
- For hashtags, do we sort by usage count or alphabetically? Recommendation: usage count desc, with alphabetical as tiebreaker, for tags. For notes, alphabetical by title with exact-prefix matches floated to the top.
