# GUI list presentation design

Date: 2026-11-11. Scope: the GUI only. The TUI follows in a later pass. Branch: `worktree-list-presentation`, based on `main`.

## Problem

Three things make the GUI lists less pleasant than they can be.

1. A directory row in FILES has the same height as a note row (`NOTE_ROW_REMS`, 2.75 rem) but shows only a name. The row looks empty.
2. The expandable lists do not look alike. The Sources view shows the text `Expand →` on a hovered row and a header on its reader. FIND has a toolbar button and no row control. SEM cannot expand at all.
3. A reader cannot tell why a result matched without opening it.

## Scope

In scope: the FILES drawer, the FIND drawer view, the SEM drawer view, the Sources view, and the pickers that mix folders with notes.

Out of scope: the TUI, the note browser modal (it already has a telescope-like preview), and grouping results under folder headers.

## Decisions

### D1. Which lists expand

FIND, SEM and the Sources view expand their preview in the drawer. The modal does not change. All three share the **Preview pane** and its three states: Collapsed, Context and Full.

### D2. The expand chevron

Every expandable list uses one control, the **Expand chevron** (see `CONTEXT.md`).

- It shows on the selected row and on the hovered row. No other row shows it.
- It shows `›` when the Right key grows the preview (Collapsed and Context). It shows `‹` in Full, where the Left key shrinks it.
- Clicking it selects its row and steps the preview. It never opens the note.
- The open preview has a one-line header with the note title and the same chevron.
- The tooltip names the action and its key, for example "Expand the preview (→)".
- The FIND toolbar button (`FIND_EXPAND_ID`) is removed. The row chevron and the header replace it.
- The keys do not change: Right grows, Left shrinks, Space cycles. The Sources view keeps Enter as a cycle key.

The Sources view today draws a text label (`Expand →`) as a hover-only row action. The chevron replaces that label for this job.

### D3. Click policy

Each list keeps its current click policy. FIND, SEM and the other result lists open the note on click (`ClickPolicy::Open`). The Sources view selects on click and opens on double-click (`ClickPolicy::Select`).

### D4. SEM rows and preview

- SEM rows keep the matched chunk. Today `chunks_to_entries` drops it.
- A SEM row has the same layout as a FIND row: the title, the filename and one line of context. The context line is the chunk text, cut to the same length as FIND. A similarity score shows on the first line.
- FIND and SEM share one row implementation in the GUI code. The score is the only difference.
- The SEM preview shows the full note, scrolled to the matched section, with the section highlighted. This is how the Sources reader works, so SEM reuses it.
- The row height of SEM equals the row height of FIND.

### D5. Directory rows

Row heights stay uniform in each list. There is no variable-height list and no ADR.

- In FILES, a directory row has two lines. Line 1 is the folder icon and the name. Line 2 is a dim count, for example `12 notes`. The count covers every note at any depth. It does not count attachments or subfolders.
- In every other list that mixes folders with notes, line 2 of a directory row is the parent path, for example `projects/2026`. These lists are flat, and the path says where the folder is.
- The count comes from a new query in core. The query is one grouped index query for all the directories of the listed folder. It runs off the UI thread. The count fills in when it arrives, and the row keeps its layout, so nothing shifts.
- All filesystem and path work stays in core, as `CLAUDE.md` requires. The query takes and returns `VaultPath`.

### D6. Extra improvements

- FIND highlights the matched words in the row context line. It uses the same accent color as the preview.
- The view title shows a result count, for example `Find · 42`. When the page cap cuts the list, the existing "more results" note stays.
- Every drawer list supports Page Up and Page Down. A page is the visible row count, and the row height is fixed per list.

## Work items

Each item must pass the CI gates in the memory note `ci-gates-before-push` before the next item starts. Verify after each item, not after the batch.

1. Core: add the directory note count query with tests (nested directories, empty directory, attachments ignored, case rules).
2. GUI: add the second line to directory rows in FILES (count) and in the mixed lists (parent path).
3. GUI: add the shared expand chevron to `DrawerList` (row and header), with the tooltip and the `‹` and `›` rule. Move the Sources view to it.
4. GUI: move FIND to the chevron and remove the toolbar button. Update the tests that name `FIND_EXPAND_ID`.
5. GUI: keep the chunk in SEM rows, share the row code with FIND, add the score, and add the preview.
6. GUI: highlight matched words in FIND rows.
7. GUI: add the result count to the FIND and SEM titles.
8. GUI: add Page Up and Page Down to the drawer lists.
9. Update `CONTEXT.md`: the Preview pane entry must name SEM, once item 5 is done.

## Risks and open points

- A pointer-only control on a hovered row must not steal the row click. The Sources view already solves this for its row action, so item 3 reuses that code.
- The chunk text makes SEM rows larger in memory. The cut length keeps this small.
- A green GUI test run does not prove that the real app looks right. Each item needs a look at the running app.
- The TUI pass later must use the same rules. The TUI preview also opens below the list, so the `›` and `‹` rule applies there too.
