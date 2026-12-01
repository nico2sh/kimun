## 1. Core: prefix query APIs

- [x] 1.1 Add `NoteSuggestion { name: String, path: VaultPath }` (where `name` is the filename without extension — the wikilink target form) and `TagSuggestion { label: String, usage_count: u32 }` types in core (place alongside existing search result types).
- [x] 1.2 Implement `suggest_notes_by_prefix(prefix, limit) -> Result<Vec<NoteSuggestion>>` in the db module, with a case-insensitive SQL prefix match against the **note name** column (not the path), ordered with exact-prefix matches first then alphabetical by name, capped at `limit`. When two notes share the same name they SHALL both appear as separate rows; do not deduplicate.
- [x] 1.3 Implement `suggest_tags_by_prefix(prefix, limit) -> Result<Vec<TagSuggestion>>` against the `labels` table. The `labels` table has no `usage_count` column today; compute it per-query via aggregation, e.g. `SELECT name, COUNT(*) AS cnt FROM labels WHERE name LIKE ?1 GROUP BY name ORDER BY cnt DESC, name ASC LIMIT ?2`. Map `cnt` into `TagSuggestion.usage_count`. No schema migration.
- [x] 1.4 Expose both from the public `NoteVault` (or equivalent facade) so the TUI can call them without reaching into internal modules.
- [x] 1.5 Add unit tests: empty prefix returns top-N; case-insensitive matching; result respects `limit`; no panics on weird input (empty vault, unicode prefix, very long prefix).

## 2. Autocomplete trigger detection (pure)

- [x] 2.1 Create `tui/src/components/autocomplete/mod.rs` and `trigger.rs`.
- [x] 2.2 Define `TriggerKind { Wikilink, Hashtag }` and `TriggerContext { kind, query, replace_range, anchor_col }`.
- [x] 2.3 Implement `detect_trigger(text: &str, cursor: usize) -> Option<TriggerContext>` per design D2.
- [x] 2.4 Implement the column-0 disambiguation rule for `#`: no trigger if cursor is exactly after a column-0 `#`; no trigger if the char after a column-0 `#` is space; otherwise trigger.
- [x] 2.5 In `core::note::content_extractor`, add `pub fn is_inside_exclusion_zone(text: &str, byte_offset: usize) -> bool` that wraps the existing `pub(crate)` helpers `code_char_ranges`, `md_link_char_ranges`, `md_wikilink_char_ranges` (at `core/src/note/content_extractor.rs:284,321,333`) plus frontmatter detection. The TUI's `detect_trigger` calls this public function — do not duplicate the logic in the TUI.
- [x] 2.6 Unit tests covering every scenario in `specs/editor-autocomplete/spec.md` plus: `#` at column 0 after blank line vs. mid-paragraph; `[[` inside a wikilink (nested); CRLF handling; trigger preserved across cursor moves that stay in range; trigger cleared when cursor leaves range.

## 3. Autocomplete popup widget

- [x] 3.1 Define `Suggestion { display: String, secondary: Option<String> }` and `AutocompleteState { kind, query, items: Vec<Suggestion>, highlighted: usize, scroll_offset: usize, max_visible_rows: usize, anchor: (u16, u16) }`.
- [x] 3.2 Implement `AutocompletePopup` ratatui widget rendering a floating list anchored at the trigger position; bound the popup height at `max_visible_rows` (default 8) regardless of available screen space; auto-flip above the cursor when there is no room below.
- [x] 3.3 Implement scroll behavior: navigating past the visible window adjusts `scroll_offset` so the highlight stays in view; render a directional overflow indicator (`▲` glyph at top when `scroll_offset > 0`, `▼` glyph at bottom when more items exist below the window, optional `(n more)` counter); never render the indicator or padding when total items ≤ `max_visible_rows`.
- [x] 3.4 Implement `handle_key(KeyEvent) -> PopupOutcome { Consumed(Action), NotHandled }` with bindings: Up/Down navigate (with scroll), PageUp/PageDown jump by `max_visible_rows`, Home/End jump to first/last, Tab/Enter = `Accept`, Esc = `Dismiss`, all other keys = `NotHandled`.
- [x] 3.5 Visual treatment: highlighted row inverted; show query in a subtle header; show secondary text (e.g. tag usage count, note path) right-aligned and dimmed.
- [x] 3.6 Unit tests: scroll-follows-highlight invariant; overflow indicators appear/disappear at edges; popup with <max items shows no indicator and shrinks to content; PageDown/End wrap behavior matches spec.

## 4. Host integration trait

- [x] 4.1 Define `trait AutocompleteHost` with methods: `buffer_text() -> &str`, `cursor_byte_offset() -> usize`, `apply_replacement(range, new_text, place_cursor_at)`, `screen_anchor_for(byte_offset) -> (u16, u16)`.
- [x] 4.2 Implement an `AutocompleteController` that owns the popup state, calls `detect_trigger`, fires (debounced) core queries on context change, and handles async result merging (drop stale).

## 5. Editor wiring (textarea backend only)

- [x] 5.1 In `tui/src/components/text_editor/mod.rs`, instantiate the `AutocompleteController` next to the textarea state.
- [x] 5.2 Implement `AutocompleteHost` for the textarea backend, including screen-anchor computation (account for word wrap / scroll offset). Note: `ratatui_textarea::TextArea` exposes cursor as `(row, col)`, **not** byte offset; the host implementation must convert between `(row, col)` and a byte offset in the joined buffer text so `detect_trigger` (which works on byte offsets) and `apply_replacement` (which writes back into the textarea) both work correctly. Add a small helper + unit test for the conversion.
- [x] 5.3 Route key events through the controller first when the popup is open, then fall through to the textarea backend.
- [x] 5.4 On `Accept`, replace `replace_range` with the suggestion's text. For wikilinks, the inserted text is `NoteSuggestion.name` (not the full path) — additionally insert `]]` if not already present at the cursor, and place the cursor after `]]`. For hashtags, leave the cursor at the end of the inserted tag.
- [x] 5.5 Disable autocomplete entirely when `Backend::Nvim` is active.
- [x] 5.6 Render the popup as the last drawable layer in `view.rs` so it sits above the editor content.

## 6. Search box wiring

- [x] 6.1 Implement `AutocompleteHost` for `SingleLineInput` (only the hashtag trigger needs to be active — wikilink kind is ignored).
- [x] 6.2 Wire the controller into the note-browser search box and route key events through it before the input's own handler.
- [x] 6.3 On `Accept`, replace the trigger range in the input value with the chosen tag label and re-run the search as if the user had typed it.

## 7. Manual verification

- [ ] 7.1 In a real vault, type `[[me` in the editor and confirm the popup appears, lists matching notes by **name** (with the path shown as dimmed secondary text), and Tab inserts `[[Meeting Notes]]` (note name only, no path) with cursor after `]]`.
- [ ] 7.1a Confirm two notes sharing the same name both appear as separate rows in the popup, each disambiguated by its dimmed path.
- [ ] 7.2 Type `# Heading` at the start of a new line and confirm no popup interferes; type `#tag` mid-line and confirm popup appears with existing tags.
- [ ] 7.3 At column 0 type `#p` and confirm popup appears (column-0 + non-space rule).
- [ ] 7.4 At column 0 type `# ` and confirm no popup and the line is treated as a header.
- [ ] 7.5 Inside a fenced code block, type `#anything` and confirm no popup.
- [ ] 7.5a Type `[[some|alias` in the editor and confirm the popup closes when the `|` is typed; popup does not reopen while typing the alias.
- [ ] 7.6 In the search box, type `#proj`, accept a suggestion with Tab, and confirm the search results update.
- [ ] 7.6a In the search box, type `foo -#proj`, accept a suggestion, and confirm the buffer becomes `foo -#<chosen>` — the `-` exclusion prefix is preserved.
- [ ] 7.7 With the popup open, press Esc and confirm the literal text remains untouched.
- [ ] 7.8 On a vault with ~10k notes, confirm typing latency is not noticeable.

## 8. Docs

- [x] 8.1 Add a short section to user docs (`docs/`) describing the autocomplete trigger characters, the disambiguation rule, and the key bindings.
