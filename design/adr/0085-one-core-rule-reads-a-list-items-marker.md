# 0085. One core rule reads a list item's marker

Date: 2026-12-13

## Status

Accepted on 2026-12-13. The owner accepted decisions 2, 3 and 4 on 2026-12-13. Plan: `design/plans/2026-12-13-list-marker-plan.md`.

## Context

A list item starts with a marker. The marker has an indent, then a bullet or a number, then a gap before the text. A bullet is `-`, `*` or `+`. A number ends with `.` or `)`. The gap holds spaces or tabs. Seven places in the code read this marker. Each place has its own copy of the rule.

Places that read a parsed item (they get the range of a pulldown-cmark `Start(Tag::Item)` event):

1. The facet view blocks, `core/src/note/blocks.rs`.
2. The Ask revise match, `item_prefix` in `core/src/note/rendered_match.rs`.
3. The editor parse, `tui/src/logic/editor/markdown/parsed_buffer.rs`, with `list_marker_len` and `leading_ws_byte_len` in `tui/src/logic/editor/markdown/mod.rs`. The GUI editor and the Ask panel read the result of this parse.

Places that read one line without a parse:

4. `strip_block_markers` in `core/src/note/content_extractor.rs`.
5. `is_list_marker` in `tui/src/logic/editor/markdown/block_opener.rs`. If an edit changes the parse of a row, this function tells the editor.
6. Smart Enter in `tui/src/logic/editor/markdown_edits.rs`. It uses `list_marker_len` to continue a list.
7. `task_marker_cols` in `tui/src/logic/editor/editor.rs`. It finds the box of a task line for the task toggle.

pulldown-cmark does not always start an item's range at its marker. A nested item can start inside its indent. A tab-indented item can start at the line break at the end of the line above. The places in the first group handle this in different ways. On 2026-12-13 this caused a bug in the editor and in the facet view. A tab-indented item lost its bullet, and a facet chunk started on the wrong line. The branch `nico2sh/render-issues` fixes both bugs, each in its own place.

The copies also disagree on which markers they accept. The TUI result in the table comes from a probe on 2026-12-13. The other results come from a reading of the code.

| Input | pulldown-cmark | Editor parse and smart Enter | Task toggle | `strip_block_markers` | `item_prefix` |
|---|---|---|---|---|---|
| `- a` | item | item | item | item | item |
| `1) a` | item | not an item | item | item | item |
| `-\ta` (tab gap) | item | not an item | not an item | item | item |
| `1.\ta` | item | not an item | not an item | item | item |
| `-   a` (3 spaces) | text at column 4 | gap of 1 space | gap of 1 space or more | gap of the whole run | gap of the whole run |

So the editor draws no list styling for `1) a` or `-\ta`, and smart Enter does not continue those lists. The index and the Ask revise read them as list items.

## Decision

1. One core module, `kimun_core::note::list_marker`, holds the rule. It answers with the indent range, the marker range, the marker kind and the gap range. It has two entries:
   - `item_list_marker(text, item_range)` for a place that has a parsed item. It finds the marker from the item range and handles the pulldown-cmark offsets in one place.
   - `line_list_marker(line)` for a place that reads one line without a parse.
2. pulldown-cmark is the reference. The rule accepts the markers that pulldown-cmark reads as list items: `-`, `*`, `+`, and 1 to 9 digits with `.` or `)`. A space, a tab or the line end follows the marker.
3. The gap ends at the content column of CommonMark. A gap of 1 to 4 columns is all gap. A gap of 5 columns or more counts as 1 column, because the rest starts an indented code block. A tab counts to the next tab stop of 4 columns.
4. Smart Enter continues `1) a` with `2) ` and `-\ta` with `-\t`. It keeps the marker style that the user typed.
5. The seven places call the rule. If nothing else uses `list_marker_len` and `leading_ws_byte_len`, they go away. Each place keeps the rules that are its own. Examples are the indent limit of `is_list_marker` and the quote prefix of `task_marker_cols`. Another example is the dedent of an empty item in smart Enter.
6. One table of list cases lives in `core/tests/fixtures/list_marker_cases.rs`. Each test that checks a place reads it with `include!`, as the tag placement cases of ADR 0082 do. The table holds tabs, mixed indents, deep nesting, `)` numbers, tab gaps and wide gaps. It also holds empty items, CRLF line ends, items in a quote and items after frontmatter.
7. Three kinds of test keep the places in step:
   - An oracle test compares the rule with pulldown-cmark. It runs each case and a generated grid of indents, markers, gaps and nesting. The content column of the rule must equal the start of the first event inside the item.
   - Each place has one agreement test over the case table. The facet block starts at the marker. `rendered_span` finds the indexed line of each item. The editor's sigil end equals the gap end on the marker row.
   - A new case in the table reaches every place at once.

## Considered options

- Keep a fix in each place and add tests per place. Rejected: the places already drifted, and each new case needs seven fixes.
- Add a CI script that refuses `Tag::Item` outside the core module, as `.github/scripts/check-host-fs.py` does for filesystem calls. Rejected for now: `core/src/note/walk.rs` reads `Tag::Item` for structure and not for the marker, so the script needs an allow list. The agreement tests catch the failures that matter.
- Make the editor parse the reference. Rejected: the editor parse is the place with the most drift, and the index follows pulldown-cmark.
- A proptest generator in core. Rejected for now: core has no proptest dependency. A fixed grid of combinations covers the same shapes and gives the same result on every run.

## Consequences

- Visible changes in the editor, the GUI editor and the Ask panel, each one tested by the plan:
  - `1) a`, `-\ta` and `1.\ta` draw as list items. A `-`, `*` or `+` marker draws as a bullet.
  - The sigil of an item with a wide gap, such as `-   a`, runs to the content column. So a wrapped line of that item lines up with its text.
  - Smart Enter continues `1)` lists and tab-gap lists.
  - The task toggle works on a task line with a tab gap, such as `-\t[ ] x`.
- The facet view, the Ask revise match and the index do not change, apart from the two fixes on `nico2sh/render-issues`. The agreement tests prove it.
- The rule reads columns from the start of the line, also inside a quote. The oracle test has quote cases to make sure that this matches pulldown-cmark.
- The plan has a performance gate for the editor parse, because the rule runs once for each list item in the window parse.

## Amendment, 2026-12-13: empty items and bare markers

The build of the plan found two cases that the Consequences did not name.

- An empty `-` item draws as a bullet off the caret line. pulldown-cmark reads a lone `-` as an empty list item. The exception is a `-` under a paragraph line. Decision 2 accepts a marker followed by the line end, so the editor parse gives that row a sigil. Tests: `a_bare_marker_gets_a_sigil_end` and `a_bare_marker_draws_a_bullet_off_the_caret`.
- Smart Enter on a bare marker keeps the old behavior. A bare marker is a row that holds only `-`, `*`, `+`, `1.` or `1)`, with no space after it. Enter on that row inserts a plain newline and keeps the marker. Smart Enter does not clear or dedent it. A bare `-` under a paragraph is a setext heading underline, and a user who typed only the marker did not start an item yet. A wide-gap empty item, such as `-  `, clears or dedents as `- ` does. Test: `smart_enter_leaves_a_bare_marker_alone`.
- A list item in a quote draws its bullet beside the quote gutter. Off the caret row, the `>` stays hidden, and the row reads `• a`, `1. a` or `• [ ] t`. On the caret row, the row draws raw. A tab right after the `>` is read as part of the quote, so `>\t- a` is an item with a one-space gap. Tests: `a_quoted_list_item_draws_its_bullet_beside_the_gutter` and the `>\t- a` table row.

Two known limits stay:

- The task toggle reads tab stops from the text after the `>` prefix, not from the line start. The result differs only for a tab gap near 5 columns inside a quote.
- `is_list_marker` now also reads a tab-indented line as a list marker line. This can cause one extra full parse. It never leaves a stale parse.

## Amendment, 2026-12-13: the quote prefix moves to ADR 0086

ADR 0086 (accepted on 2026-12-13) gives the container prefix of a line one core rule. That rule replaces the local quote prefix of `task_marker_cols` that decision 5 keeps. The other local rules of decision 5 stay. The first known limit of the amendment above, the tab stops after the `>`, closes with ADR 0086.
