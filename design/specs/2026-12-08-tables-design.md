# Tables in the editor

Date: 2026-12-08. Status: approved on 2026-12-08. Decision record: `design/adr/0077-tables-draw-as-an-aligned-grid-off-the-cursor.md`. Glossary terms: Table grid and Table scroll in `CONTEXT.md`.

## Intent

Tables are the last element of the extended Markdown that Kimün does not draw. Today the editor parser does not turn on tables, so a table shows as plain text with pipes. The user mostly reads tables, and the raw pipes are hard to scan, because the columns do not line up.

This feature draws a table as an aligned grid in the editor of the terminal app and the desktop app. When the cursor enters the table, the table shows its raw text for editing, as every other styled element does.

The feature also builds one shared Markdown style table for both apps. The user decided on 2026-12-08 to build it together with the next Markdown element. It is candidate 6 of the architecture review of 2026-12-07.

## Goals

- In both apps, the columns of a table line up off the cursor.
- A table wider than the pane stays a grid and scrolls sideways.
- The note text never changes. The padding exists only on screen.
- Both apps take their Markdown colors and flags from one style table.

## Non-goals

- Tables in Ask answers. They use the editor parser but have their own drawing code. They keep the raw pipes in this version. A grid there is the natural next step.
- The Sources reader, the search preview and the find preview. They show plain note text today.
- A grid for a table inside a list item or a blockquote. Rule 14 gives its look.
- Text that wraps inside a cell over several screen lines.
- A command that rewrites the note text so that the raw columns line up.
- A keyboard way to scroll a grid sideways.
- A frame line above or below the table.

## Anti-goals

- The editor must never hide note text. Every character of the table is either drawn in the grid or reachable by moving the cursor into the table.
- The feature must not change how the editor draws any other Markdown, apart from the style table changes listed in this spec. All existing styling tests must still pass.
- The grid must not slow the editor down. The bench limit of 5% from ADR 0076 applies.

## Terms

A table grid is the look of a table off the cursor. Table scroll is the sideways offset of one grid that is wider than the pane. Both are in `CONTEXT.md`. A table has a header row, a delimiter row such as `|---|:---:|`, and zero or more body rows.

## Approaches

Three ways were considered. The user picked B.

- A, styling only. The header draws bold and the pipes draw muted. Nothing moves. Rejected, because the columns still do not line up.
- B, an aligned grid off the cursor. The app pads each cell on screen. If the cursor enters the table, the table reveals its raw text.
- C, a "Format table" command that rewrites the note text with spaces. Rejected for now, because it changes the user's files, needs a new run after each edit, and adds diff noise. It can come later as an extra.

For a grid wider than the pane, the user first saw a fallback to raw text, and then picked sideways scroll instead. Text that wraps inside cells was rejected for this version, because of its cost. ADR 0077 records all of these choices.

## Behavior

### What counts as a table

1. A table is a GFM table, as pulldown-cmark parses it with tables turned on. Escaped pipes `\|` and pipes inside code spans follow GFM.
1a. A wikilink stays whole inside a table row. GFM splits a cell at the pipe of `[[note|alias]]`, but the editor joins the cells that GFM split inside `[[` and `]]`. So the link keeps its look and the row keeps its column count. The user decided this on 2026-12-08, because existing notes hold such links. Core's table parse in `core/src/note/blocks.rs` does not use the cells, so it needs no change. Core does not learn the escaped form `[[note\|alias]]`.
2. A table with only a header row and a delimiter row is still a table and draws as a grid.
3. A table at the top level of the note gets the grid. A table inside a list item or a blockquote gets the look of rule 14.
4. Pipe rows inside a code block, an HTML block or the front matter are not a table, as today.

### The grid

5. When the cursor is outside the table, the table draws as a grid. Each cell is padded on screen to the width of its column. The note text does not change.
6. A cell's width is its drawn width. Inline styling keeps its usual look inside a cell, so `[docs](https://example.com)` counts as 4 cells and a footnote marker counts as its superscript number.
7. Each column follows the alignment of its delimiter cell: `:---` or `---` to the left, `:---:` to the center, `---:` to the right.
7a. The grid trims the spaces around each cell's text and draws one blank cell on each side of it. A row without an outer pipe gets a blank cell in its place, so its columns still line up with the other rows. The column width of rule 5 counts the trimmed text only. This choice is the spec writer's call.
8. A row with more cells than the header draws the extra cells as extra columns. A row with fewer cells gets empty cells on screen only. The editor never hides note text.
9. The pipes draw as thin vertical lines. The delimiter row draws as a rule under the header, with a cross where a column line meets it. Outer pipes draw only where the row has them in the text. The terminal app uses `│`, `─` and `┼`. The desktop app draws thin strokes, as it does for rules and quote bars. Both apps draw the lines in the muted sigil color.
10. The header row uses the Bold role. In the terminal app this means the accent color, and in the desktop app it means weight only (see rule 22).

This is how a grid looks in the terminal app:

```
 Name   │ Role     │ Since
────────┼──────────┼───────
 Ana    │ editor   │  2021
 Bruno  │ reviewer │  2024
```

### Reveal

11. When the cursor is on any row of a table, the whole table shows its raw text. The pipes and the delimiter row draw muted, and the header stays bold. Inline elements inside the cells follow Reveal as usual.
12. When the cursor leaves the table, the grid comes back.
13. If the find bar moves to a match inside a table, the cursor lands on the match. So the table reveals and the match is in view. Shift with an arrow key that moves the cursor into a table also reveals it.
13a. During a mouse drag, no table reveals or goes back to its grid. The drag selects the text drawn under the pointer, on the grid or on the raw text, as each table looked when the button went down. When the button comes up, the cursor is at the end of the selection, and the tables follow rules 11 and 12 again. So a click in a grid reveals the table on release. This choice is the spec writer's call, because a reveal in the middle of a drag changes the row heights under the pointer.
14. A table inside a list item or a blockquote never gets a grid. It always draws its raw text with muted pipes and a bold header, as in rule 11.

### Wide tables and table scroll

15. A grid row never wraps. Every other row of the note wraps as today. A revealed table wraps as today.
16. If a grid is wider than the pane, the app cuts it at the pane edge. A muted `›` at the right edge shows that the table continues to the right. A muted `‹` at the left edge shows that the table is scrolled.
17. A sideways wheel event or Shift with the wheel over a grid moves its offset. In the desktop app, a sideways trackpad swipe does the same. A plain wheel over a table always scrolls the note up and down. A grid that fits the pane never scrolls.
18. Each table in each editor view keeps its own offset. If the note text changes or the note closes, the offset resets to zero.
19. A click in a scrolled grid puts the cursor on the character that was drawn under the pointer. Then the table reveals, as rule 13a says.
20. Some terminals send no sideways wheel events and no Shift with the wheel. In those terminals, the user reads a wide table by moving the cursor into it.

### The desktop facet view

21. The facet view reuses the editor view, so its table chunks get the grid. A chunk holds the header and one body row. Each chunk sizes its columns from the rows it shows, so two chunks of one table can have different column widths. The facet view has no cursor, so its tables never reveal.

### The shared style table

22. One module in `tui/src/logic` maps each Markdown role and each overlay kind to theme colors plus flags: foreground, background, bold, italic, underline, strike and dim. Each app adapts the result to its own style type. The `check-logic-layer` gate allows this type there.
23. It replaces `role_style` in `tui/src/components/text_editor/markdown_style.rs`, `overlay_style` in `tui/src/components/text_editor/view.rs`, and `role_style` and `run_style` in `gui/src/theme.rs`. All of them read `kimun_notes::settings::themes::Theme`.
24. The Bold role has a per-app switch. The terminal app draws bold text in the accent color. The desktop app draws it with weight only. This difference is deliberate.
25. A done task uses one dim flag. The terminal app adapts it to its dim modifier. The desktop app adapts it to a mix toward the page color. The look of both apps stays as it is.
26. The replace match that is about to change (`PreviewCurrent`) uses the look of the terminal app in both apps: the replace preview background, the cursor color and bold. This is a visible change in the desktop app only, which has no users yet.
27. The table roles of this feature (grid lines, header, cut-edge marks) live in the shared table from the start.
28. The desktop test `roles_mirror_the_tui_table` covers only 5 roles today. It is replaced by tests on the shared table that cover every role and every overlay kind, plus one adapter test in each app.

## Architecture

- The editor parser turns on tables. `PARSER_OPTIONS` in `tui/src/logic/editor/markdown/mod.rs` is also read by `tui/src/components/text_editor/markdown/spanner.rs` and by the Ask answer renderer. Ask answers must keep their raw pipes (non-goals). The planner decides how, for example with a separate option set for Ask.
- The parse marks the rows of a table and the cell ranges of each row, with the column alignments. A table ends at a blank line, which is already a re-parse boundary in `expand_to_reset_boundary`.
- The column widths depend on every row of the table, as the code box width depends on every row of its block. The display keeps the widths per table, next to `code_box_width`. When a parse lands, the display rebuilds or patches them.
- The cell plan (ADR 0076) owns the grid. A character can draw as itself followed by padding cells, and a pipe can draw as a line glyph. The cut-edge marks also come from the plan. The four walks read the plan, so the caret, the clicks, the overlays and the paint agree.
- The layout gets a row hint that says "do not wrap this row", next to the hints it already takes. The display sets it for every grid row.
- The table scroll offset lives in the display state of each editor view. The renderer cuts each grid row at the offset. The click mapping and the overlays apply the offset.
- The wheel input reaches the offset in each app. The terminal app reads crossterm sideways scroll events and Shift with the wheel. The desktop app reads the sideways delta of gpui scroll events.
- The desktop app paints the grid lines as strokes, as `row_paint.rs` paints rules and quote bars.
- The nvim backend draws through the shared display (`snapshot_from_backend` in `tui/src/components/text_editor/mod.rs`), so it gets the grid and the scroll with no extra code.
- All of this is display logic over note text. Core's table parsing in `core/src/note/blocks.rs` stays as it is.

## Testing

- Parser: tests for rules 1 to 4 and rule 1a, a ragged table (rule 8) and the alignments (rule 7). Tests for a re-parse after an edit inside a table, and after an edit that adds or removes a table.
- Cell plan: tests that the padding, the line glyphs and the cut-edge marks agree in all four walks. Tests for a cell with a link, a code span and a footnote marker (rule 6).
- Display: tests for whole-table reveal (rules 11 and 12) and the no-wrap hint. Tests for the offset, its reset (rule 18), and a click in a scrolled grid (rule 19).
- Style table: the tests in rule 28.
- Each app: a test for the scroll input and a render test of a small grid.
- Benches: the editor benches before and after, with the 5% limit from ADR 0076. A new bench with a large table is the planner's call.
- Hand checks in both apps on a real note with tables: a narrow table, a wide table with scroll, the cursor entering and leaving, the find bar landing in a table, and the desktop facet view.
- A hand check of the nvim backend: a table off the cursor, the cursor entering and leaving, and a wheel scroll on a wide table. No automatic test can cover this backend.

## Docs

- Update `docs/content/using-kimun/tui.md` and `docs/content/using-kimun/desktop-app.md` with how tables look, how to edit them, and how to scroll a wide table.
- The user writes the release note.

## Left to the planner

- How Ask answers keep their raw pipes after the editor parser turns on tables.
- How the display finds the tables whose widths need a rebuild after an edit.
- The exact stroke width and spacing of the grid lines in the desktop app, within the gpui-kit design guides.
- The step size of one sideways wheel event.
- Whether a large-table bench is needed.
- The task order. The shared style table can come first, because the table roles then go straight into it.

## Amendment, 2026-12-08: planner decisions

The user made two decisions while the plan was written.

- An outer pipe on the delimiter row draws as `├` on the left and `┤` on the right in the terminal app. So the rule joins the outer lines. This adds two glyphs to the list in rule 9.
- pulldown-cmark drops every cell past the header's column count, so it does not parse inline Markdown in those cells. A row with more cells than the header draws its extra cells as extra columns of raw text, for example `**b**` with its stars. Ragged rows are rare, so this version accepts it.

The planner also settled one conflict. The example grid under rule 10 starts the first column with one blank cell. Rule 7a asks for a blank cell in place of the missing outer pipe. It also asks for a blank cell on each side of the cell text. That gives two blank cells before the text. The plan follows the text of rule 7a.

## Amendment, 2026-12-08: a wikilink alias in the header row

This amendment adds a limit to rule 1a. The user decided it during the build.

A header row and its delimiter row must have the same GFM cell count, or the lines stay a paragraph. GFM counts the alias pipe of `[[note|alias]]` as a cell break. So a header such as `| [[a|b]] | c |` makes a table only under a delimiter row with three cells, such as `|---|---|---|`. Rule 1a joins the link, so the header has two cells, but the delimiter row has three.

The grid then draws one more rule segment under the header than the header has columns. This is a known cosmetic limit, and the editor accepts it. The case is rare, and no note text is hidden. The build adds no code to join the delimiter cells. In a scrolled grid, the extra delimiter cells stay out of the scroll range: the delimiter row keeps a `›` that no scroll clears, and only rule segments stay hidden, never note text.
