# 0041. The editing engine knows nothing of markdown, of ratatui, or of input

Date: 2026-07-30

## Status

Accepted

The boundary decision for ADR-0039. Records why a change that set out to build
"a markdown text editor on ratatui" produced a crate containing neither markdown
nor ratatui.

## Context

The obvious reading of "extract our editor into a reusable crate" is that the
crate contains the editor: text, wrap, markdown, painting, keys. That reading is
wrong here, and the reason is visible in kimün's own vocabulary.

The things that look like "markdown rendering" are product decisions with kimün's
name on them. **Reveal** — dropping the styling of the line under the cursor —
is a choice about how a note-taking app should feel. So are the **blockquote
bar**, the **code box** hugging the block instead of banding the width, the
eight **overlay kinds** and their declared paint order, the **placeholder parse**
that keeps typing responsive on large buffers, and the eight-colour **Theme**.
None of them generalise; every one of them would have to become crate API, and
the second consumer would want different answers to all of them.

Meanwhile the parts that *are* general — a rope, a cursor, a selection, a
history, motions, wrapping, a viewport, cell mapping — contain no markdown at all.

There is one genuine coupling, and it runs the other way from the obvious
reading: **wrap needs to know what markdown hides.** Sigils are concealed, so a
row's rendered width is not its text width, and a blockquote's gutter insets its
continuation rows. Wrap that ignores this breaks lines in the wrong places.

## Decision

The crate owns the **edit buffer** and the **Layout**. Markdown, painting, input
and search stay in kimün. Four explicit no-s:

**1. No markdown.** The single coupling is inverted into data: layout takes
per-row hints — which characters are hidden, how much left inset the row carries
— computed by kimün from its own parse and passed in. No trait, no callback, no
inversion of control. **Reveal** then falls out for free: the cursor's row is
simply given its raw hint, and the crate never learns the word.

**2. No renderer.** The crate returns visual lines, the cursor's screen cell, the
scroll offset, and screen↔logical mapping, in its own plain geometry types.
Kimün's spanner paints, as it does today, and converts at the edge. `ratatui` is
not a dependency; `unicode-width` and `unicode-segmentation` are, because
terminal cell measurement is not a renderer.

**3. No input.** Keys never reach the crate. The **plain** backend grows an
explicit key→operation table instead of delegating to a widget's `input()`. This
is what makes ADR-0038's fourth invariant structural: there is no library keymap
to secretly bind Ctrl+U, and the crate holds no opinion about what any key does.
Mouse handling splits the same way — the crate maps a cell to a **Position**,
kimün decodes the event.

**4. No search and no registers.** Kimün's find bar keeps the regex, the smart
case, the line-scoped matching and `n`/`N`; the vim engine keeps the **unnamed
register**; the **OS clipboard** stays with `arboard`. The crate returns the text
in a range and nothing more. Search state only had to live *inside* `TextArea`
because undo reconstructed the widget and silently dropped
`set_search_pattern` — the blocker ADR-0037 cited when it rejected owning a
snapshot stack. Owned history removes it.

Mutations are three primitives — `insert(pos, text)`, `delete(range)`,
`replace(range, text)` — inside a transaction. Everything above composes from
them: deleting a word is `delete(cursor..word_end())`, auto-surround is two
inserts, indenting a block is N inserts in one transaction. There is no `edit()`
closure and no `&mut` escape hatch, because there is no foreign widget to hand
out; ADR-0037 and ADR-0038 both listed that hatch as the one leak still live by
choice, and it now simply has nowhere to go.

Motions live in the crate and **return a `Position` rather than moving the
cursor**. An operator can then ask where `w` would land without moving first —
which is what CONTEXT's **span kind** and its vim-inclusive→half-open `+1`
conversion are wrestling with — and word motions take a character-class
function, so `w` and `W` become one implementation with two classifiers instead
of the library's small-word motions plus vim's four hand-rolled WORD walkers.

## Considered Options

- **Ship markdown in the crate**, as originally framed. Rejected: Reveal, the
  code box, the blockquote bar, the overlay kinds, the placeholder parse and the
  theme are all kimün product decisions, and making them crate API taxes every
  one of them for a second consumer who does not exist. ADR-0039's motive was
  owning our contract, not generality.
- **A `RowShape` trait the crate queries per row.** Rejected: vertical scrolling
  needs the total visual-line count, so full-buffer layout is required anyway and
  the laziness that motivates a callback never materialises. Data in is testable
  with hand-written hints; a trait is not.
- **The crate paints, taking styled spans from a trait.** Rejected: the trait
  would have to carry gutters, synthetic spans (image placeholders), code-box
  backgrounds and overlay restyling — kimün's entire L3 shape as public
  interface.
- **The crate owns text but not layout.** Rejected: it would hold the cursor
  without knowing which visual line the cursor is on, which is precisely today's
  split — and today's split is why `↑`/`↓` skip a soft-wrapped paragraph and
  cannot be fixed from either side.
- **A default keymap behind a feature flag.** Rejected: it needs an event
  abstraction in the dependency set and would be enabled by no one, so nothing
  would test it.
- **A rich operation set** mirroring today's call sites (`insert_char`,
  `delete_word`, `indent_lines`, …). Rejected by ADR-0037's own argument against
  a delegating method per library operation: an interface as wide as the thing it
  hides. As a bonus, ADR-0038's remaining live surprise — `indent_lines` building
  a group larger than it needs — disappears, since indenting a block is one
  transaction rather than 2N entries.

## Consequences

- The crate is honestly a *model*, not a widget. A second consumer writes its own
  painting. That is the price of not exporting kimün's opinions, and reuse was
  a side effect of this change, never its motive.
- Selection is one anchor and a charwise range; linewise-ness stays vim's, since
  it is a property of a motion (**span kind**), not of the buffer. Selection
  lives *in* the buffer rather than beside it, because "a search never extends a
  selection" has to be an invariant of whatever owns both.
- The transaction carries a *list* of edits from the start. Nothing uses more
  than one range yet; it is the cheap half of the insurance against multi-cursor
  being a rewrite rather than an addition.
- v1 ships only what kimün calls, which the vim engine's `Motion` enum settles:
  grapheme, word and WORD (both directions, both starts and ends), line bounds
  and first/last non-blank, file bounds and goto-line, paragraph, find-char, and
  **matching bracket** — `%` is a motion kimün already has, so bracket matching is
  in, not out. No horizontal scroll, no folding, no autoindent, no multi-cursor,
  no macros. Markdown-aware list continuation stays in kimün's `block_opener`,
  where it belongs.
- Vim's **text objects** (`iw`, `ci"`, `da(`) stay in kimün. The primitives they
  need — word boundaries, the matching bracket, scanning for a quote — are here,
  but which whitespace `aw` swallows and whether `i(` includes the brackets are
  vim's rules, in the same way `SpanKind`'s inclusive-to-half-open conversion is.
- A position in this crate sits *between* clusters, as it does in every editor
  that is not vim. Vim's cursor sits *on* a character, so the last column of a row
  is addressable here and is not there. That adaptation belongs to the vim
  engine, which already does it against the incumbent.
- The crate's name carries no `kimun` prefix, and that is load-bearing: it is
  what makes a `Theme` or a `VaultPath` appearing inside it look wrong at a
  glance.
