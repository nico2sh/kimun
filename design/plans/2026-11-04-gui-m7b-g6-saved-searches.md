# M7b — G6: saved searches (GUI)

Spec: plans/m7/inventory.md §G6 (authoritative; also §0-§5, search sections, "User rulings", decision 10 chords:
F3 = saved searches, primary+d = save query ONLY in FIND / the Ctrl+K browser (never where it collides, e.g. vim)),
plans/m7/task-d3-report.md (logic::saved_search: list source with virtual Backlinks entry, list_saved_searches,
delete, save-search hint enum, `save_hint`/`effective_save_name`; the TUI rules for Persisted/SaveFailed and the
FIND breadcrumb), plans/m7/task-g5-report.md (FIND view: breadcrumb, `apply_query`, the "• edited" marker is NOT
there yet) and task-g4-report.md (Ctrl+K browser, picker). Reuse (do NOT copy-paste): the one picker
(`picker.rs`: kit Dialog + Input + virtualised list over ListCore) and modal host (`modal.rs`, ONE modal slot,
ModalKind), AlertDialog delete pattern (`file_dialogs.rs`/`properties.rs`), create/quick-note dialog patterns
(`create.rs`: OpStatus, background op, error row), FIND (`find.rs`), search browser (`search.rs`),
ChordLabels/chord_label, route performer (`route.rs`: leader `f s` NOT_YET lift), theme.rs.

Build what the inventory G6 section says. Rulings/clarifications:
1. Saved Searches modal (`ModalKind::SavedSearches`): chord F3, leader `f s`, palette row. List = virtual
   "Backlinks" entry (the default backlinks query) + `list_saved_searches` rows; digits 1-9 quick-select when the
   filter is empty (as the TUI; in the GUI a digit typed into the filter must still type: quick-select only
   while the filter field is empty and the key is a digit — verify the TUI rule in saved_searches_modal.rs and
   mirror it); filter Input (fuzzy); delete = kit AlertDialog `Delete "name"?` (danger Delete) stacked over the
   modal (the same allowed stacking case as Properties delete) — the virtual Backlinks entry is not deletable;
   Enter runs the selected search IN FIND (`apply_saved_search`: opens FIND, breadcrumb PINNED to the name);
   Escape closes and focus returns. Load off the UI thread (async core read), newest wins.
2. Save-search dialog (`ModalKind::SaveSearch`): chord primary+d (Ctrl+D / Cmd+D; check keymap collisions and the
   vim rule) available in FIND (when its field has focus or the list has focus) and in the Ctrl+K browser; also
   a `Save…` button in FIND's toolbar and a palette row. Source = FIND or browser (remember which). Name input
   prefilled from the breadcrumb (`effective_save_name`), live hint "creates" / "overwrites" via `save_hint`
   (NEVER a silent overwrite: the hint is visible and the confirm label says "Overwrite" when it would), blank
   name refused, save runs core `save_search` in the BACKGROUND (async), `Persisted` re-pins the FIND breadcrumb
   ONLY for a FIND-sourced save whose name differs from the query (editor.rs:1313-1320 rule) and a
   browser-sourced save never touches FIND's breadcrumb; `SaveFailed` flashes the error and keeps the dialog.
3. FIND breadcrumb: show the pinned saved-search name as FIND's title (the view already has the breadcrumb model)
   with the "• edited" marker after the query is edited away from the saved text and drop it after a re-save
   (TUI rules in `logic::query::breadcrumb`); add it to FIND's title/bar and the sort chip row only if trivial.
4. Persistence is core's (`save_search` writes the vault's `.kimun/` store): the GUI never touches files; no
   `.md`/`/` hardcoding; saved searches written by the GUI must be listed by the TUI's F3 and vice versa (test
   with core calls on a temp vault, both directions).
5. One modal at a time (the save dialog from the Ctrl+K browser: the browser closes first? — the TUI stacks the
   save dialog over the browser; the browser is a modal in the single slot, so do what the host allows without a
   second stacking case: close the browser, remember its query and source, and reopen it with that query after
   save/cancel ONLY if that is cheap; otherwise close it and say so in the report).
6. Performance: virtualised list; lists are small; keep per-key cost lazy (digit handling in the modal only).
7. Theme: map any new kit widget roles in apply_to_kit and extend its test (unmapped roles show white).

Tests (GPUI + real temp vault, current-thread runtime like search_tests.rs / find_tests.rs): list/select/delete
(virtual Backlinks undeletable); digit select; filter; Enter runs it in FIND with the breadcrumb pinned; save new;
overwrite hint + "Overwrite" label (no silent overwrite); blank name refused; breadcrumb "• edited" after an
edit and dropped after re-save; browser-sourced save does not touch FIND's breadcrumb; failure flash keeps the
dialog; saved by the GUI is listed through core `list_saved_searches` and vice versa; F3 / leader `f s` / palette
open it; chord collisions (primary+d vs vim) covered by a keymap test; async (no blocking read on the UI thread).

Report plans/m7/task-g6-report.md: decisions (esp. the browser->save-dialog flow), caveats, ~12 step manual
checklist (save from FIND and from Ctrl+K, reopen the app, the search is there, also listed in the TUI's F3,
edit -> edited marker, delete, overwrite hint).
