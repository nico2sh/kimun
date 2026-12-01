# M7a — G3: attachment view (GUI)

Spec: plans/m7/inventory.md §G3 (authoritative; also §0-§5, "User rulings": in-window read-only view with an
"Open externally" button; INLINE rendering of attachments in the note is a LATER feature — do NOT build it).
Reuse: TUI `open_attachment` (tui/src/app_screen/editor.rs ~436-460) and core `AttachmentContent`; G3 file-op
pipeline (`gui/src/workspace/file_ops.rs`: flush before leaving the open note, `note_held`/one-op-at-a-time),
note lifecycle (`note.rs`), FILES drawer (`files.rs`: attachment rows currently open externally), follow
(`follow.rs`: after the core link-forms change a followed link that is an attachment returns
`FollowOutcome::OpenFile(PathBuf)` and the GUI hands it to the OS via the Opener; remote URLs stay external),
route facts (`route.rs` RouteFacts), picker/finder rows (`picker.rs`), theme.rs (kit theme already mapped).

Build what the inventory G3 section says. Rulings/clarifications:
1. The editor area shows an attachment VIEW instead of the editor: header with name + vault path, metadata
   (size, modified), a preview for text files (read-only, scrollable, size-capped with a "truncated" note; use
   core AttachmentContent / its size limits), a message for binary/unsupported types (images: show the metadata
   only now — inline/preview rendering of images is a later feature; say so in the report), and an
   `Open externally` button (+ the existing `FollowLink` chord when the view has focus) calling the system opener
   (the same Opener abstraction follow.rs uses; tests record instead of opening).
2. Opening an attachment: FLUSH the open note first (G3 pipeline), refuse on failure like opening another note;
   stop the autosave tick; `NoteHost.note = None` (NO autosave target; do NOT copy the TUI's
   `session.set_path(attachment)`); FILES marker on the attachment row (decision 2: marker follows the shown
   attachment) and cleared when a note opens. Opening a note (finder, FILES, links, follow) leaves the
   attachment view and restores the editor. Footer/title show the attachment name.
3. Doors: FILES attachment row (change from external to this view), follow resolving to a VAULT attachment
   (`FollowOutcome::OpenFile` for vault files) -> the view; finder/Ctrl+K rows that are attachments (finder rows
   are notes only today: check, add nothing if there are none). Remote URLs and non-vault paths still go to the OS.
4. Route facts: an attachment shown means "no open note" (`RouteFacts`/`NO_NOTE` for note-scoped commands: save,
   properties, file-ops chords act on... follow decision 2: file ops (F2 rename/move/delete) MAY target the shown
   attachment if the G3 file-ops pipeline already supports non-note paths cheaply; otherwise say "No note open").
   Pick the safer/simpler and report it. No chord may write to an attachment.
5. Data safety: the view only READS (check-host-fs.py); no autosave/save can write while it is shown (test it);
   large files are never loaded whole (cap); no `.md`/`/` hardcoding; load off the UI thread, newest wins.
6. Performance: no per-frame work beyond the visible preview lines (use the virtualised/uniform list pattern for
   the text preview); cache chord hints.

Tests (GPUI + real temp vault, current-thread runtime): FILES attachment row shows the view with correct
metadata; no autosave writes while shown (advance a tick, file untouched, no note target); open externally calls
the recorded opener; following a link to a vault attachment shows it, a remote URL still goes external; opening
a note returns to the editor and clears the FILES marker; dirty open note is flushed before the attachment
opens; flush failure refuses; leader `n r`/properties on it says "No note open" (or the chosen rule); text
preview truncation; binary file shows metadata only.

Report plans/m7/task-g3-report.md: decisions, caveats, ~12 step manual checklist (png, pdf, txt, extension-less
file; preview scrolls; open externally; back to a note; FILES marker; follow a link to an attachment).
