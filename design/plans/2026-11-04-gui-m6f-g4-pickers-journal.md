# M6 slice F — G4: finder, link chooser, create dialog, journal, quick note (GUI)

Spec: plans/m6/inventory.md §6 "G4" (authoritative) + plans/m6/task-d4-report.md (picker API, `PickerOpen`,
`Create:` row rule) + plans/m6/task-d3-report.md (`logic::file_ops`: create_note/quick_note/journal/open_journal,
NoteOutcome::announce_and_open). Existing: modal host (`gui/src/workspace/modal.rs`, ONE modal slot, ModalKind),
palette/rename/move/delete dialogs (`palette.rs`, `file_dialogs.rs`, `file_ops.rs`) — reuse their patterns,
note lifecycle (`note.rs` open_note = save-before-switch), FILES drawer (`files.rs`, ListCore pattern), follow
(`follow.rs`: M5b-2 shortcuts to retire), route performer (`route.rs`, NOT_YET blocks to lift).

## Scope and rulings
1. ONE reusable picker component (kit Dialog + InputState filter + virtualised list over `ListCore<FileListEntry>`,
   the FILES pattern; rows with the same note/dir styling as FILES via theme.rs; keyboard: Up/Down/Enter/Esc,
   typing filters; Enter opens via `picker_open`). Used by:
   a. FINDER: `OpenNote` chord (Ctrl+O; Cmd+O macOS — check ActionShortcuts/keymap; add default + test) and
      leader `f f` (route lifted). Rows from `FileFinderProvider` (recency order, fuzzy on typing) with the
      `Create: <q>` row for every non-blank query (TUI rule, D4). Enter on a note opens it through
      `open_note` (save-before-switch); Enter on Create creates via `logic::file_ops::create_note(.., None)` then
      `announce_and_open`, and FILES marker/listing follow like any create. Errors stay in the picker (error row).
   b. LINK CHOOSER: follow target resolves to several notes (`FollowOutcome` Ambiguous) -> picker over
      `LinkResultsProvider` listing EVERY match (substring filter); choosing opens it. Retire the M5b-2
      "first opens + footer says more" shortcut; update follow.rs module docs.
2. CREATE DIALOG (kit Dialog): follow `Missing` and open `NotFound` (a note path that does not exist) open it,
   prefilled with the name/path, confirm "Create" -> `create_note(vault, path, content)` as the TUI create dialog
   (with content: create_note_avoiding_conflicts semantics per D3 report; without: load_or_create) then open.
   Copy per design guides ("Create \"name\"?"). Retire the "nothing is created" shortcut in follow.rs.
3. JOURNAL: `NewJournal` chord (Ctrl+J), leader `n d`, palette row -> `file_ops::journal` + announce_and_open
   (created once; second press opens the existing one). `OpenJournal` route lifted.
4. QUICK NOTE: chord Ctrl+Shift+W (Cmd+Shift+W macOS), leader/palette row -> kit Dialog with a multiline/single
   Input (follow TUI quick_note_modal: Enter on blank closes without creating; Enter saves and closes;
   Shift+Enter saves and opens; typing clears a shown error) -> `file_ops::quick_note`, then `FileOp::Created`
   handling like other creates. Verify chord availability in keymap (collisions) before binding.
5. Leader `n n` (NewNote route) focuses the FILES drawer filter (open the drawer if hidden); route lifted.
6. Modal rules: extend `ModalKind`; one modal at a time; opening a picker over an open modal is refused except the
   chord toggling its own modal closed; close-before-run; file ops close pickers; focus returns to the opener on
   Escape. Pending sequences/dialogs interplay already handled by the host — keep it that way.
7. DATA SAFETY: every open goes through the existing save-before-switch (`open_note`); creating never overwrites
   an existing note; never hardcode `.md` or `/`; all FS in core via logic::file_ops (check-host-fs.py).
   Picker list loads/filters off the UI thread where D4 says blocking; stale results dropped (latest query wins).
8. PERFORMANCE: virtualised list (no per-frame row rebuild/allocation beyond visible rows), cache the chord labels
   shown in hints (see `ChordLabels` pattern), no work per keystroke outside the dialog.

## Tests (GPUI + real temp vault, current-thread runtime like file_ops_tests.rs)
finder filters and opens (and saves the dirty open note first); Create: row creates through core and opens;
ambiguous follow lists every match and opens the chosen; missing follow -> create -> opens; open NotFound ->
create dialog; journal created once (second press opens same); quick note created in the inbox (Enter closes,
Shift+Enter opens, blank Enter creates nothing); `n n` focuses the FILES filter; one modal only; Escape returns
focus; chords present in the default keymap with no collision.

Report: plans/m6/task-g4-report.md: decisions, caveats, ~16 step manual checklist (finder recency order + fuzzy;
follow duplicated name; follow missing name and create; journal twice same day; quick note variants; Escape
everywhere returns focus; light/dark).
