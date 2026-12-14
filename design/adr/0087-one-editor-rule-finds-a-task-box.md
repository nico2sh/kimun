# 0087. One editor rule finds a task box

Date: 2026-12-13

## Status

Accepted on 2026-12-13. This is candidate 2 of the architecture review of 2026-12-13 on how the code reads Markdown elements. Plan: `design/plans/2026-12-13-task-box-plan.md`.

## Context

A task box is the `[ ]`, `[x]` or `[X]` right after a list item's marker, then a space, a tab or the line end. Three places decide what a task box is:

1. The box overlay in `derive_content_overlays` (`tui/src/logic/editor/display.rs`). It styles the box and strikes the text after `[x]`. It accepts only `- [ ] `, `- [x] ` and `- [X] ` after any indent, and it does not check for code. The GUI paints the same overlay.
2. The click, `task_marker_at_screen` in `tui/src/logic/editor/editor.rs`. It calls `task_marker_cols`, which reads the line with the container prefix rule of ADR 0086. It skips a row in a fenced code block, but not a row of indented code.
3. Core's `toggle_task` in `core/src/note/tasks.rs`. It asks pulldown-cmark with `ENABLE_TASKLISTS` and flips the box.

The three disagree:

- `* [ ] a`, `1. [ ] a`, `> - [ ] a` and `-\t[ ] a` toggle on a click, but draw no box style.
- A top-level `    - [ ] a` line is indented code. It draws a box, and a click on it does nothing.
- A `- [x] a` line inside a fence draws the done strike.
- A lazy `2. [ ] x` line under a paragraph is paragraph text. Its click target does nothing.
- `ENABLE_TASKLISTS` moves the content column of an item past its box. So under an empty task, as in `- [ ]`, a blank line and `    - [ ] nested`, core reads the nested line as indented code. The editor and the facet view parse without the option and read a nested task. The box draws, and a click in the facet view fails with the message that the note changed.

## Decision

1. One method of the editor display, `task_box(row)`, finds the task box of a row. It returns the char columns of the box, or `None`. The overlay and `task_marker_at_screen` both call it.
2. `task_box` reads the row with `task_marker_cols`, which uses the container prefix rule. The editor parse gates it: the row must have a list sigil, and it must not be a front matter row. The parse gives no list sigil to a row of code or of lazy paragraph text. So these rows have no box.
3. The gate asks only whether the row has a list sigil. It does not compare the sigil end with the box start. The sigil end belongs to the first item on the row. A box after a nested item on the same row starts after that end, as in `> - > 1. [x] a`.
4. The editor parse keeps its parser options. It does not turn on `ENABLE_TASKLISTS`.
5. The done strike runs from the box end to the line end, on each row whose box holds `x` or `X`.
6. Core's `toggle_task` finds tasks as the editor does. It parses without `ENABLE_TASKLISTS`, takes each item's marker with `item_list_marker` (ADR 0085), and reads the box right after the gap. So the list structure is the same in core, in the editor and in the facet view.
7. One agreement test covers notes with several lines. For each row, three answers agree: the overlay columns, the click columns and the box that `toggle_task` flips. All three give the same box, or all three give none.

## Considered options

- Turn on `ENABLE_TASKLISTS` in the editor parse, and record the box span from the `TaskListMarker` event. Rejected: the option removes `[ ]` from the text events. That changes the visible-content mask, the window-parse bench gate and the display oracle. Ask shares the parser options, so it changes there too. The gate of decision 2 gives the same rows for less cost.
- Compare the sigil end with the box start. Rejected: see decision 3.
- Keep `ENABLE_TASKLISTS` in core, and record the nested case as a known limit. Rejected: the box draws and its click fails with a wrong message. The fix in core is small.

## Consequences

- Visible changes in the TUI and the GUI editor, each one tested by the plan:
  - `*`, `+`, `1.`, `1)`, quoted and tab-gap task lines get the box style and the done strike.
  - A top-level `    - [ ] a` line, which is code, loses its box style and its click target.
  - A `- [x]` line inside a fence loses the done strike.
  - A lazy `2. [ ] x` line under a paragraph loses its click target. That click did nothing before.
  - A box with nothing after it on the line, such as `- [ ]`, gets the box style. Its click worked before and still works.
  - A wide gap such as `-  [ ] a` gets the box style.
  - A task line loses its box style and its click target in three places. These are the front matter, an HTML block, and a line after a top-level tab indent. Core reads no task there.
- `is_in_code_block` leaves the click path, because the gate covers code.
- Visible changes in core, for each caller of `toggle_task` such as the facet view:
  - A task nested under an empty task, as in `- [ ]`, a blank line and `    - [ ] nested`, toggles.
  - `- [ ]` on the last row of a note with no final line break toggles. pulldown-cmark read it as text before.

## Amendment, 2026-12-13: the click that flips a box in an editor that edits

Before this amendment, only read-only text flipped a box on a click. In an editor that edits, a plain click on a box places the caret, and nothing flipped the box. A plain click must stay a caret placement, because the user can want to edit the box text.

Decision: in an editor that edits, the modifier click that follows a link also flips a task box.

- In the GUI, this is a primary click (Cmd on macOS, Ctrl elsewhere) with the find bar shut. While the modifier is down, the box shows the pointing hand, as a link does.
- In the TUI, this is a Ctrl or Alt click. The click places the caret, and then flips the box under the caret.
- The flip is an edit of the open buffer, not a call to core. One undo reverts it, the caret stays, and the autosave writes it.
- `Editor::toggle_task_box(row)` reads the box with `task_box`, so the gate of decision 2 also applies to the flip.
- Read-only text keeps the plain click, and core still flips the box there.
- The Nvim backend has no box rule. A Ctrl or Alt click on a box there only follows a link.
