# 0091. A person's save checks the note version

Date: 2026-12-14

## Status

Accepted on 2026-12-14. This is candidate 3 of the architecture review of 2026-12-14 on the split between core and the frontends. It amends `design/adr/0002-backup-on-automated-edits.md`. Plan: `design/plans/2026-12-14-checked-save-plan.md`.

## Context

The note session (`NoteSession` in `tui/src/logic/session/mod.rs`) saves a person's typing for the TUI and the GUI. It writes through `NoteVault::save_note` with no check, and the last writer wins. The module doc says so. Autosave runs every 5 seconds by default. If another program changes an open note, the next autosave overwrites that change, and nothing tells the person.

The session does not keep a version of the text that it read. It discards the hash that `save_note` returns. The check in `begin_reload` covers only property writes that the app makes itself. When the buffer holds unsaved typing, the session shows a message and the next autosave overwrites the property change.

Other writers already check. Ask's `OverwriteNote` and `DeleteNote` take an expected hash and refuse with `VaultError::NoteChanged`. The task toggle refuses with `TaskChanged`. The CLI and the MCP server take a backup before a destructive write (ADR-0002). The person in the editor is the only writer with no check and no backup.

An nvim plugin or a web app on top of core meets this case more often than the TUI. Its user often edits the same files in other tools. If core has no checked save, each app must build one, and the check and the write are then not one step.

## Decision

1. The **Note version** is the XxHash64 hash of a note's text, as the bytes are on disk. It is the hash that the index stores and that `save_note` returns. The modified time is not the version, because a sync tool changes it without changing the text.
2. Core gives the version an opaque type, `kimun_core::NoteVersion`. It is `Copy` and `Eq`. Callers cannot build one from a number.
3. Core adds two methods to `NoteVault`. The existing methods do not change.
   - `load_note_versioned(path)` gives the text and its `NoteVersion`.
   - `save_note_checked(path, text, version)` compares `version` with the note on disk. If the two are equal, it writes the text and gives the new `NoteVersion`.
4. `save_note_checked` refuses in two cases, and writes nothing:
   - The note has another version. The error is `VaultError::NoteChanged`.
   - The note is not on disk. The error is the new `VaultError::NoteGone`. Today the next save creates the note again at the old path, with no message.
5. Core makes the check and the write under the per-note lock, as Ask's overwrite does. The lock is in memory, so it covers one process only. Another program can still write between the check and the write. That window is a few milliseconds long.
6. `NoteContentData::version()` gives the `NoteVersion` of a plain `save_note`. A caller that overwrites on purpose can then keep checking after that save.
7. `VaultPath::conflict_copy()` gives the path for a conflict copy: `todo.md` becomes `todo-conflict.md` in the same folder. If that name is taken, the existing `get_name_on_conflict` rule adds a number.
8. Every save of the note session uses the check: autosave, the explicit save, nvim's `:w`, and the flush before a switch, a close or a file operation. The session keeps the version it read or saved last.
9. When a save refuses with `NoteChanged`, the session keeps the person's text. Autosave stops for that note until the person chooses. The TUI and the GUI both offer three choices:
   - Reload loads the text on disk and drops the unsaved typing.
   - Overwrite writes the person's text over the outside change, as every save did before this decision.
   - Keep both writes the person's text to the conflict copy from rule 7, and then loads the text on disk.
10. When a save refuses with `NoteGone`, the apps offer two choices. Save again writes the person's text at the old path. Discard closes the note without a save.
11. A flush that refuses stops the switch, the close or the file operation, and the choice from rule 9 or rule 10 opens. In the GUI, a failed flush already stops these steps. In the TUI, a conflict now stops them, and a failed save that is not a conflict still lets a note switch go on.
12. The app's own property writes count as outside changes. If the buffer holds unsaved typing, the next save refuses and the choice from rule 9 opens. This replaces the message that asks the person to reopen the note. If the buffer has no unsaved typing, the session reloads the note as it does now and takes the new version.
13. At save time, the session looks for outside changes. It does not look at other times. A note with no unsaved typing keeps the old text until the person opens it again. A file watcher belongs to candidate 4 of the review.
14. The CLI, the MCP server and Ask keep their own rules: `--force` with a backup, and the optional hash string. Making Ask's `expected_hash` a `NoteVersion` is a later cleanup.

## Considered options

- Keep last-writer-wins and document it. Rejected: a person loses an outside change with no message, and every app on core inherits the loss.
- Use the modified time as the version. Rejected: it has whole seconds here, and a sync tool changes it without changing the text. It gives false conflicts and misses real ones.
- Change `load_note` and `save_note` to carry the version. Rejected: every caller changes, which includes the CLI, the index tools and the tests. New methods keep this change small.
- Take a backup of the outside text before Overwrite, as ADR-0002 does for automation. Rejected: Overwrite is a choice that the person makes after the app shows the conflict. Keep both is the choice that loses nothing.
- Use `get_name_on_conflict` alone for the copy, which gives `todo_0.md`. Rejected: that name does not say why the file exists.
- Look for outside changes with a file watcher now. Rejected: that is candidate 4. The check at save time protects the text without it.

## Consequences

- CONTEXT.md defines the Note version.
- ADR-0002 is amended: a person's save is protected by the version check, not by a backup.
- A person no longer loses an outside change with no message. A conflict now interrupts the person with a choice.
- A refused flush now stops a switch for a reason that did not exist before. The person must choose before the app opens the other note.
- A note that another program deleted or moved is no longer created again with no message.
- In the GUI, the conflict modal replaces another open dialog, and the input typed there is lost. The TUI parks that dialog and restores it.
- Two processes can still write in the window between the check and the write. Core has no file lock.
- Core 0.13 gains `NoteVersion`, two methods, one error variant and one path rule. `VaultError` gains a variant, so a caller that matches every variant must add an arm. Core 0.13 is already a breaking release.
