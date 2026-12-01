## ADDED Requirements

### Requirement: Wikilink trigger detection

The editor SHALL detect a wikilink autocomplete trigger when the user types the second `[` of a `[[` sequence and the cursor sits immediately after `[[`. The trigger is considered active as long as the cursor remains inside the wikilink **target** portion — i.e. after `[[`, before the matching `]]`, before any `|` alias separator, and with no newline encountered. Wikilinks of the form `[[target|alias]]` are recognised: the trigger applies to `target` only; the popup deactivates as soon as the cursor moves past a `|` into the alias portion.

#### Scenario: Typing `[[` opens the wikilink popup

- **WHEN** the user has typed `[` and types a second `[` immediately after it (cursor at the right edge)
- **THEN** the autocomplete popup opens, anchored at the cursor position, with an empty query and the full set of notes as suggestions (capped at a sensible limit, e.g. 50)

#### Scenario: Typing characters after `[[` filters suggestions

- **WHEN** the popup is open and the user types `f`, then `o`, then `o`
- **THEN** the popup query becomes `foo` and the suggestion list is filtered to notes whose name matches the prefix `foo` (case-insensitive)

#### Scenario: Typing `|` (alias separator) closes the wikilink popup

- **WHEN** the popup is open with query `Project Plan` (buffer `... [[Project Plan`) and the user types `|`
- **THEN** the popup closes without inserting anything; the user is now writing the alias portion and autocomplete does not apply

#### Scenario: Moving the cursor outside the trigger range closes the popup

- **WHEN** the popup is open and the user presses an arrow key that moves the cursor before `[[`, past a `|` separator, or past the closing `]]`
- **THEN** the popup closes without inserting anything

### Requirement: Hashtag trigger detection with header disambiguation

The editor SHALL detect a hashtag autocomplete trigger when the user types `#` in any context, with the following disambiguation rule for Markdown headers. **"Start of line"** in this spec means the byte position immediately after the preceding `\n` (or position `0` at the start of the buffer) — it is **not** a display column on a soft-wrapped line.

- If the `#` is typed at the start of a line, the popup does **not** open immediately on the `#` keystroke. Instead, it opens only after the user types the next character, **and only if that character is not a space**. A space after `#` at the start of a line is the Markdown header syntax (`# Heading`); any other character makes the token a hashtag (since hashtags cannot contain spaces).
- If the `#` is typed at any position other than the start of a line, the popup opens immediately on the `#` keystroke.

In all cases, the popup remains active as long as the cursor stays inside the tag word (no whitespace, no line break, no opening of inline code or code fence).

#### Scenario: `#` mid-line opens the hashtag popup immediately

- **WHEN** the cursor is mid-line after the text `some note ` and the user types `#`
- **THEN** the hashtag popup opens at the cursor with an empty query and the full set of existing tags as suggestions

#### Scenario: `#` at start of line followed by a space is treated as a header

- **WHEN** the cursor is at the start of an empty line and the user types `#` then ` ` (space)
- **THEN** no autocomplete popup opens, and the text is treated as the start of a Markdown header

#### Scenario: `#` at start of line followed by a letter opens the hashtag popup

- **WHEN** the cursor is at the start of a line and the user types `#` then `p`
- **THEN** the hashtag popup opens with the query `p` and shows tags matching the prefix `p`

#### Scenario: Typing whitespace closes the hashtag popup

- **WHEN** the hashtag popup is open with query `proj` and the user types a space
- **THEN** the popup closes without inserting a suggestion; the literal text `#proj ` remains in the buffer

#### Scenario: `#` inside inline code does not trigger autocomplete

- **WHEN** the cursor is inside an inline code span (between two backticks) and the user types `#`
- **THEN** no popup opens, consistent with how hashtags are excluded from extraction inside code

### Requirement: Suggestion source and ranking

The editor SHALL source suggestions through dedicated core APIs (not by re-implementing search in the TUI).

- Wikilink suggestions come from a "notes matching prefix" query that returns each note's **name** (the filename without extension — this is the string a wikilink actually targets, since wikilinks are stored by filename, not by full vault path) together with its `VaultPath`. Suggestions SHALL be matched and filtered against the name, not the path. The path is carried for disambiguation only.
- Hashtag suggestions come from a "tags matching prefix" query that returns the existing tag labels, ordered by best match and optionally by usage count.
- Both queries SHALL be cancellable and SHALL return quickly enough to be called on every keystroke without blocking the UI (debouncing or a small in-memory cache is acceptable).

#### Scenario: Notes are sourced from core

- **WHEN** the wikilink popup opens with query `meet`
- **THEN** the TUI calls the core "notes matching prefix" API with `meet` and renders whatever it returns; it does not walk the filesystem or duplicate index logic

#### Scenario: Tags are sourced from core

- **WHEN** the hashtag popup opens with query `proj`
- **THEN** the TUI calls the core "tags matching prefix" API with `proj` and renders whatever it returns

#### Scenario: Wikilink suggestion display uses note name, path is secondary

- **WHEN** the wikilink popup opens with query `meet` and the vault contains a note `Meeting Notes` at `work/2026/Meeting Notes`
- **THEN** the suggestion row primary text is `Meeting Notes` (the note name a wikilink will link to) and the path `work/2026/` is shown as dimmed secondary text for context

#### Scenario: Two notes with the same name are both listed and disambiguated visually

- **WHEN** the vault contains two notes named `Meeting Notes` at different paths and the wikilink popup opens with query `meet`
- **THEN** both notes appear as separate rows, both with primary text `Meeting Notes`, each disambiguated by its dimmed secondary path; accepting either inserts the same `[[Meeting Notes]]` text (the user is warned in docs that name collisions create ambiguous wikilinks)

### Requirement: Default highlight on open

When the popup opens, the first suggestion in the list SHALL be highlighted by default. The highlight is never empty while the popup is visible — there is always exactly one highlighted row that Tab / Enter will accept. Up / Down navigation moves the highlight; it never leaves the popup unfocused.

#### Scenario: First suggestion is highlighted when popup opens

- **WHEN** the wikilink popup opens with 5 matching suggestions and the user has not yet pressed any navigation key
- **THEN** the first suggestion is highlighted; pressing Tab or Enter immediately accepts it

#### Scenario: Empty result set keeps popup closed

- **WHEN** the user types `[[zzz` and no note name starts with `zzz`
- **THEN** the popup closes (or never opens) so there is no popup state with a missing highlight; the buffer keeps the literal `[[zzz`

### Requirement: Suggestion acceptance

The editor SHALL allow the user to accept the highlighted suggestion with Tab or Enter, navigate with Up / Down arrow keys, and dismiss the popup with Esc. Accepting a suggestion modifies the buffer as follows:

- **Wikilinks**: replace the text from the start of the wikilink target (just after `[[`) up to the cursor with the chosen note's **name** (filename without extension, not its full vault path), then ensure the next two characters after the inserted name are `]]` (insert them if missing) and place the cursor just after `]]`. If a `|alias]]` suffix already exists after the cursor (rare — happens if the user reopened the popup mid-edit of a wikilink), preserve it: the alias and existing `]]` remain unchanged, and only the target portion is replaced.
- **Hashtags**: replace the text from just after the triggering `#` up to the cursor with the chosen tag label, leave the cursor immediately after the tag, and insert no trailing whitespace.

The popup closes immediately after acceptance.

#### Scenario: Tab accepts wikilink suggestion and closes brackets

- **WHEN** the popup is open with the suggestion `Project Plan` (vault path `work/2026/Project Plan`) highlighted, the buffer contains `... see [[proj` and the user presses Tab
- **THEN** the buffer becomes `... see [[Project Plan]]` (note name only, no path) and the cursor is placed just after the final `]`

#### Scenario: Enter accepts hashtag suggestion

- **WHEN** the popup is open with the suggestion `projects` highlighted, the buffer contains `... about #pro` and the user presses Enter
- **THEN** the buffer becomes `... about #projects` and the cursor is placed just after the `s`

#### Scenario: Esc dismisses the popup without changing the buffer

- **WHEN** the popup is open and the user presses Esc
- **THEN** the popup closes and the buffer is unchanged (the literal characters the user typed remain)

#### Scenario: Arrow keys navigate the popup, not the editor

- **WHEN** the popup is open with 5 suggestions and the user presses Down
- **THEN** the highlighted suggestion moves to the next item, and the editor cursor does not move

### Requirement: Search box hashtag autocomplete

The search input SHALL support the same hashtag autocomplete popup as the editor, using the identical trigger detection (with the column-0 disambiguation rule), suggestion source, and key bindings. Wikilink autocomplete (`[[`) does **not** apply to the search box.

#### Scenario: `#` in search box opens hashtag popup

- **WHEN** the search box has focus and the user types `#proj`
- **THEN** the hashtag popup opens with query `proj` and shows matching tags from the vault index

#### Scenario: Accepting in search box inserts tag into query

- **WHEN** the popup is open in the search box with suggestion `projects` highlighted and the user presses Tab
- **THEN** the search input becomes `#projects` and the search query is re-evaluated as if the user had typed the full text manually

#### Scenario: `[[` in search box does nothing special

- **WHEN** the search box has focus and the user types `[[`
- **THEN** no autocomplete popup opens; the characters are treated as plain search text

#### Scenario: Hashtag autocomplete works after the search exclusion prefix `-`

- **WHEN** the search box contains `foo -#proj` and the cursor is at the end (the existing search syntax treats `-#` as "exclude this label", per the existing `-` operator-prefix rule)
- **THEN** the hashtag popup is open with query `proj`; accepting the suggestion `projects` produces `foo -#projects`, preserving the leading `-`

### Requirement: Non-blocking popup behavior

The autocomplete popup SHALL be non-blocking: while it is visible, the user can continue to type and the popup re-filters live; the user can also ignore it entirely and finish the wikilink or hashtag by hand. The popup must never swallow characters or commit a selection the user did not explicitly choose.

#### Scenario: User finishes wikilink manually

- **WHEN** the wikilink popup is open with query `foo` and the user types `]` then `]`
- **THEN** the popup closes, no suggestion is inserted, and the buffer contains the literal `[[foo]]` the user typed

#### Scenario: User finishes hashtag manually

- **WHEN** the hashtag popup is open with query `proj` and the user types a space
- **THEN** the popup closes, no suggestion is inserted, and the buffer contains the literal `#proj ` the user typed

### Requirement: Popup rendering

The popup SHALL render as a floating box anchored at the trigger position (just after `[[` or `#`), with bounded height: it shows at most a configurable maximum number of suggestion rows at once (default 8) regardless of how many suggestions match. The popup must not obscure the cursor; if the natural anchor position would clip off-screen at the bottom, the popup SHALL render above the cursor instead.

#### Scenario: Popup repositions when near bottom of screen

- **WHEN** the popup is triggered on the last visible line of the editor
- **THEN** the popup renders above the cursor instead of below it

### Requirement: Bounded popup size with scroll and overflow indicator

The popup SHALL cap the number of visible suggestion rows at the configured maximum (default 8). When the suggestion list is longer than the visible window:

- The list SHALL be scrollable: pressing Down on the last visible row scrolls the window so the next item becomes visible; pressing Up on the first visible row scrolls in the opposite direction.
- The popup SHALL render a visual overflow indicator showing that more suggestions exist below and/or above the current visible window. Acceptable forms: a `▼` / `▲` arrow glyph at the bottom / top of the popup, a `(n more)` counter line, or a thin scroll-track on the right edge — at least one direction-aware indicator MUST be present whenever hidden suggestions exist in that direction.
- The popup SHALL never grow vertically beyond the configured maximum, even when the screen has more room available, so it does not visually dominate the editor.
- The highlighted row SHALL always stay within the visible window after navigation (i.e. the window scrolls to follow the highlight).

#### Scenario: Popup caps at the visible row limit

- **WHEN** the popup opens with 30 matching suggestions and the configured max visible rows is 8
- **THEN** the popup renders 8 suggestion rows, the highlight is on the first item, and a "more below" indicator is shown

#### Scenario: Scrolling down past the visible window

- **WHEN** the popup shows rows 1–8 with the highlight on row 8 and the user presses Down
- **THEN** the popup scrolls so it shows rows 2–9, the highlight stays on the row that is now showing item 9, and the indicator continues to reflect remaining items above and below

#### Scenario: Scrolling back to the top hides the "more above" indicator

- **WHEN** the user scrolls all the way back so row 1 is visible
- **THEN** the "more above" indicator is no longer shown; the "more below" indicator remains while items exist below the window

#### Scenario: Few suggestions render without indicator

- **WHEN** the popup opens with 3 matching suggestions and the configured max visible rows is 8
- **THEN** the popup renders exactly 3 rows, no overflow indicator is shown, and the popup does not pad to the max height
