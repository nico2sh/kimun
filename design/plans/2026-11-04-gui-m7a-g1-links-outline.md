# M7a — G1: LINKS and OUTLINE drawer views (GUI)

Spec: plans/m7/inventory.md §G1 (authoritative; also §0-§5, "User rulings", reusable GUI blocks) +
plans/m7/task-d1-report.md (exact `logic::views` API: `link_entries` async, `OutlineModel::sync` sync with
`Editor::revision()`/`text()`, `resolve`). Existing to reuse: FILES drawer (`gui/src/workspace/files.rs` list
pattern, shared `entry_row`), drawer/rail model (`shell_layout.rs`, placements), note lifecycle (`note.rs`
`open_note` = save-before-switch; autosave completion hook), route performer (`route.rs`), FILES row context menu
(Rename…/Move…/Delete…, G3 `FilesEvent::FileOp` path), modal host, `ChordLabels`, theme.rs helpers,
`status_row.rs` footer.

Build what the inventory G1 section says. Rulings/clarifications:
1. One reusable drawer-list component (not two copies) driving LINKS and OUTLINE now and TAGS/FIND later
   (M7b): virtualised rows, selection, keyboard (Up/Down/Enter, Home/End as FILES), mouse click select +
   double-click/Enter activate, themed focus/selection, `.w_full()` rows, no per-frame allocation beyond visible
   rows, stable ElementIds from domain keys (not indexes).
2. LINKS: tabs Backlinks / Outgoing / Unlinked (header segmented control; keys b/o/u and Left/Right when the
   list has focus — single letters would be typed into nothing here since the list has no text input, but keep
   them inactive when the view lacks focus); 2-line rows (title + filename); Enter/double-click opens via
   `open_note` (saves the dirty note first; refused-save handling as existing); row context menu = the FILES
   note menu; refresh on open-note change (open, rename-follow, gone -> empty "No note open") and on reveal;
   load with `link_entries` off the UI thread, newest load wins, stale results dropped.
3. OUTLINE: indented headings from `OutlineModel::sync(note, Some(revision), text)`; sync on reveal, after each
   successful autosave while shown, and before a jump; Enter -> `resolve` -> `Editor::jump_to_row` + focus the
   editor; missing heading -> flash "heading … is no longer in the note". Keep the model on the Workspace
   (or the view entity), never re-sync per frame.
4. Routes: leader/palette `LinksTab(tab)` selects the tab and shows LINKS (today it only shows the view);
   `FindHeadings` shows OUTLINE; lift the NOT_YET blocks. Footer backlinks count becomes clickable -> LINKS on
   Backlinks (status_row.rs). Yank row (`YankRow` chord/palette) copies path / heading text via the GUI clipboard
   if the chord exists; skip if it is not already an ActionShortcuts action.
5. Rail: LINKS and OUTLINE entries stop drawing "Coming soon" (workspace.rs placeholder); other views (FIND,
   TAGS, CFG) keep the placeholder. Placement/persistence of these views work through the existing model; check
   `[gui.views]` ids exist for them.
6. Data safety: opening from a list goes through the same save-before-switch as the finder; the views only
   READ (check-host-fs.py); no `.md`/`/` hardcoding.
7. Performance: virtualised; OUTLINE cheap when the revision is unchanged; no work on note typing while the
   view is hidden; LINKS reload only on the events above (not per keystroke/autosave unless a rename/switch).

Tests (GPUI + temp vault, current-thread runtime like file_ops_tests.rs / picker_tests.rs): per inventory G1
"Tests" list — backlinks/outgoing/unlinked rows; tab keys + click; Enter opens and saves the dirty note first;
LINKS follows a note switch and a rename; OUTLINE nested headings, Enter jumps the caret, deleted heading flashes;
OUTLINE updates after an autosave; footer backlinks click shows LINKS; leader `l o` shows Outgoing; placeholder
gone for these two views; hidden views do no work.

Report plans/m7/task-g1-report.md: decisions, caveats, ~14 step manual checklist (inventory G1 manual gate).
