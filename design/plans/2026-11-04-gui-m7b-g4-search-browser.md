# M7b — G4: Ctrl+K search browser (GUI)

Spec: plans/m7/inventory.md §G4 (authoritative; also §0-§5, the search sections, "User rulings", decisions
3/4/9/10/13) + plans/m7/task-d3-report.md (exact search-logic API: logic::query, logic::preview,
logic::pickers::search, resolving source, syntax tables, saved-search helpers; TUI rules to duplicate: no debounce
in the TUI -> the GUI adds one for the preview; each FIND load reads full text of every hit = hot spot).
Reuse (do NOT copy-paste): the ONE picker (`gui/src/workspace/picker.rs`: kit Dialog + Input + virtualised list over
ListCore, PickerKind), shared FILES `entry_row`, modal host (`modal.rs`, ONE modal slot, ModalKind), finder/create
flows (`picker.rs`, `create.rs`), note lifecycle (`note.rs`: open = save-before-switch), follow (`follow.rs`:
`FollowLabel` flash to retire), route performer (`route.rs`), ChordLabels/chord_label, theme.rs.

Build what the inventory G4 section says. Rulings/clarifications (user accepted the inventory recommendations):
1. New `PickerKind::Search` (extend the one picker; it may need a two-pane layout option: results left, preview
   right, preview BELOW when the dialog is narrow). Chord: `SearchNotes` = primary+k (Ctrl+K / Cmd+K), leader
   `f g` / `f r` (lift their NOT_YET) + palette row. Check keymap collisions and the vim rule (Ctrl+K is not one of
   vim's R/C/X/V, but verify); add default + test. Toggle: the chord closes it like the finder.
2. Source = `resolving_search_source(vault, last_paths, open note)`: EMPTY query lists recent notes; a typed query
   runs the core search (fixture coverage for `#tag`, `prop:`, `<note`, `>note`, `lk:`/`fwd:` with the new link-form
   semantics). Latest query wins (abort the previous load). Result rows = FILES rows (shared `entry_row`), plus the
   `Create: <q>` row exactly as the finder does for a non-blank query. Error row for an invalid query using
   `error_reason`. No query-syntax highlighting in the input (decision 4) and no autocomplete (deferred).
3. PREVIEW column: selected note's text with the needles highlighted (`logic::preview` model +
   `preview_highlight` + `logic::query::emphasis_needles`), loaded OFF the UI thread, with a SHORT DEBOUNCE
   (~100-150 ms, constant + test via the test clock/timer) and latest-wins; read-only; scrollable; never blocks
   keystrokes; cap the text size (reuse the attachment preview's cap/line-cut pattern for huge notes); stale
   previews are dropped (arrowing through 50 rows fast shows no stale preview). Preview only reads (GUI reads
   files only). Preview is hidden/blank for the Create row and for no selection.
4. Enter on a note opens it WITH emphasis: the GUI `OpenPath`/open handler applies `set_search_needles` on the
   editor (today ignored) and clears it on edit as the TUI does (find that rule in the editor logic); Enter on the
   Create row creates + opens like the finder. Opening goes through `open_note` (save-before-switch; flush
   failure refuses and keeps the browser open with the error).
5. Query-syntax help: `F1` or a `?` button opens a kit Dialog (content from `logic::query::SYNTAX`) stacked over
   the browser (the ONE allowed stacking case); Escape closes help and returns to the browser; also leader `?`
   cheatsheet if trivial (otherwise report as follow-up).
6. `FollowLabel(name)` (clicking/following a `#tag`) opens the browser prefilled with `#name`; retire the flash in
   follow.rs:53-56 and update the module docs. `RunTagQuery` quoting rule per the D3 report.
7. Performance (explicit user concern): virtualised results; no per-frame allocation beyond visible rows; the
   preview is NOT re-laid-out per frame; each query load must not read full text of every hit on the UI thread
   (loads are off-thread); report measured/expected behaviour at 5k notes (generate a large temp vault in a test
   or a bench-like #[ignore] test and say what you measured). Cache chord hints.
8. Data safety: GUI only reads; opening saves first; no `.md`/`/` hardcoding; one modal rule: opening the browser
   over another modal is refused except its own chord toggle; closing before running a chosen command.
9. Theme: map any new kit widget roles in theme.rs apply_to_kit and extend its test (unmapped roles show white).

Tests (GPUI + real temp vault, current-thread runtime like picker_tests.rs): per inventory G4 "Tests": chord
opens with focus in the query; empty query lists recents; typing runs core search (`#tag`, `prop:`, `<note`);
preview shows the selected note and follows the selection (debounced, latest wins, no stale); Enter opens with
needles emphasised (and cleared on edit); invalid query shows the reason; F1 opens help, Escape returns to the
browser; follow `#tag` opens it prefilled; Escape closes and focus returns; Create row; dirty note flushed
before open; flush failure keeps the browser open.

Report plans/m7/task-g4-report.md: decisions, measured performance, caveats, ~16 step manual checklist (large
vault, operators from docs/content/using-kimun/search.md, emphasis, light/dark, narrow window).
