# 0077. Tables draw as an aligned grid off the cursor

Date: 2026-12-08

## Status

Accepted on 2026-12-08. The spec is `design/specs/2026-12-08-tables-design.md`.

## Context

Tables are the last element of the extended Markdown that the editor does not draw. Today the editor parser does not turn on tables, so a table shows as plain text with pipes. The user mostly reads tables, and raw pipes are hard to scan, because the columns do not line up.

The editor draws each character of the note as one cell, hidden, as itself, or as a substitute glyph (ADR 0076). Columns that line up need blank cells that are not in the note text. The editor also wraps every row, and a wrapped table no longer looks like a table.

## Decision

1. When the cursor is outside a table, the table draws as a table grid. The app pads each cell on screen to the width of its column and follows the alignment of the delimiter row. The pipes draw as thin lines, and the delimiter row draws as a rule under the header. The note text never changes.
2. When the cursor enters a table, the whole table reveals its raw text, with the pipes muted. Only whole-table reveal keeps every row the same shape while the user edits.
3. A grid row never wraps. A grid that is wider than the pane scrolls sideways with the wheel or the trackpad over it. Each table keeps its own offset. A muted mark at a cut edge shows that the table continues.
4. The cell plan owns the padding and the cut-edge marks. A character can now draw as more than one cell. The wrap, the caret, the clicks and the overlays follow the plan, as ADR 0076 requires.
5. A table inside a list item or a blockquote keeps its raw text with muted pipes and a bold header. It does not get a grid in this version.

## Considered options

- Style only: a bold header and muted pipes, with no alignment. Rejected. It costs little, but the columns still do not line up, so scanning stays hard.
- A command that rewrites the note text with spaces so that the raw columns line up. Rejected for now. It changes the user's files, it needs a new run after each edit, and it adds noise to diffs. It can come later as an extra.
- Reveal only the row under the cursor. Rejected. That row stops lining up with the others and changes width on each move up or down.
- If the grid is wider than the pane, fall back to the raw text. Rejected in favor of sideways scroll, because the grid is the point of the feature and wide tables are common.
- Wrap the text inside each cell over several screen lines. Rejected for now. One note row then draws as several screen lines that each hold parts of every cell, which is a large change to the layout.

## Consequences

- The cell plan gets a new kind of draw: a character followed by padding cells. Every walk that reads the plan sees the padding at once.
- The layout gets a new row hint: do not wrap this row. The editor still wraps every other row.
- A keyboard user cannot scroll a grid sideways. Moving the cursor into the table shows the raw text, which wraps as today, so no text is out of reach.
- Some terminals send no sideways wheel events and no Shift with the wheel. In those terminals, a wide grid can only be read by moving the cursor into it.
- The nvim backend draws through the shared display, so it gets the grid and the scroll. Only a hand check covers it.
- A later reading mode or a grid in Ask answers can reuse the table model and the cell plan rules.
