# 0062. The facet view reads as rendered text and toggles tasks

Date: 2026-11-22

## Status

Accepted. Amends ADR-0061, decision 4.

## Context

ADR-0061 made the facet view read-only. A chunk is a read-only editor, so it keeps a caret. The caret caused a visible fault: the row that held it showed as raw markdown, so a first line such as `# CAP Theorem` looked unrendered. A first fix hides the reveal until the first press, but a press still places a caret and reveals the clicked row.

Readers of a collection also want one small edit without a jump to the source note: tick a task. Decision 4 of ADR-0061 left in place editing for a later addition and said the design must not block it.

## Decision

1. **A facet piece has a render mode.** It never shows a caret and never reveals a row as raw source. A press starts a text selection or follows a target. Selection and copy keep working as they do today. The editor and the TUI keep the caret and the reveal.
2. **The render mode allows a short list of edits. The list starts with one: a click on a task checkbox.** The click flips `[ ]` to `[x]`, or back. No other edit is allowed in a piece. Adding an edit to the list needs a new decision.
3. **Core makes the edit.** Core gets one function for the toggle, `toggle_task`. It takes a note path, a source line number, and the line as the caller saw it. It reads the note and finds the task marker on that line. It also makes sure that the line, without its leading whitespace, equals the line the caller saw. A line in a code block is not a task. If all of this holds, it flips `[ ]` and `[x]` and saves the note through the vault. If not, it changes nothing and returns `TaskChanged`. The GUI never writes a file.
4. **A chunk knows which source line each of its lines is.** A chunk keeps every source line and only drops indent, so its lines map one to one onto note lines. `ChunkPlan` gains `first_line`, the source line of its first body line, and `lead_lines`, the number of table header lines that core adds above the body. Line `n` of the chunk text is source line `first_line + n - lead_lines`. We chose line numbers over byte offsets because core drops indent from later lines of a chunk, so a byte offset in the chunk text is not a byte offset in the note.
5. **A stale edit redraws and says so.** After a stale error, the view reads the note again and redraws the chunk. It shows a short message that the note changed. It does not try the edit again.
6. **The save event redraws the chunk.** ADR-0061 already says note content re-derives on the save event. The toggle uses that path, so the checkbox shows its new state after the save and not before. If a note is open in an editor tab with unsaved changes, the toggle must not overwrite them. The toggle is refused with a message until the open note is saved. An editor that holds the note with no unsaved text reloads it after the toggle, because its next save would write the old box back.

## Consequences

The piece keeps the read-only editor. The display gains a setting that reveals no caret row, which the piece turns off for good. A press on a task box asks the workspace to toggle, and any other press stays a text press. Both halves are built. Core tests cover a note that changed, a code look-alike, frontmatter, a nested task and a table lead. GUI tests cover the click, a click off the box, a look-alike in code, a tick that writes and redraws, a stale tick, and a refusal for unsaved text. A click on a link no longer shows the link written out, and it still follows the link.

The stale check makes a toggle safe against a note that changed on disk after the chunk loaded. It costs one read of the note per toggle, which is small.

The TUI has no facet view, so it is not affected.

## Open points

A task in a hidden block has no checkbox, because only drawn text has one. No decision is needed.

The first version is a click only. A keyboard toggle needs its own decision.
