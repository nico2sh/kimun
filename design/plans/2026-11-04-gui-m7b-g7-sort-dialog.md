# M7b — G7: sort dialog (GUI)

Spec: plans/m7/inventory.md §G7 + decisions 3, 5, 10 (authoritative), plans/m7/task-d3-report.md §G7
(`logic::sort`: `order_of_query`, `query_with_sort`, `directive_of_query`, `sort_chip_label`, `SortState`, `SortField`,
`SortOrder`, `PropertySort`), plans/m7/task-g5-report.md (FIND sort chip is read-only today: `FIND_SORT_ID`, find.rs),
plans/m7/task-g4-report.md (Ctrl+K browser), plans/m7/task-g6-report.md (modal flow patterns, `ModalKind`, Ctrl+D
scoping via `Keymap::is_bound`, browser close/reopen pattern). TUI reference: `tui/src/components/dialogs/sort_dialog.rs`
(row state machine: field / order / property key / group dirs), `logic::files` `sort_state` / `apply_sort_state`
(logic/files.rs ~648-673), `logic::properties` / core `property_keys` for known keys.

Reuse, do NOT copy-paste: modal host (`modal.rs`, ONE slot, `ModalKind`), dialog patterns from `create.rs`/`saved_searches.rs`,
kit `Select`/`Combobox` for field and property key, `theme.rs` (map any new kit widget roles in `apply_to_kit` + extend its
test), `ChordLabels`/`chord_label`, route performer (`route.rs`), palette rows.

Build:
1. `ModalKind::Sort` dialog (kit Dialog) over a `SortState`: Field (name / title / modified / created / property),
   Order (asc/desc), Property key (only when field = property; known keys loaded async via core, typing allowed as in
   the TUI; empty key emits nothing), Group directories (FILES target only). Changes apply LIVE (each change emits to the
   target immediately); Close/Esc keeps the applied state; focus returns to the opener.
2. Targets:
   - FIND: dialog opens on `order_of_query(query)`; apply = `query_with_sort` rewriting the FIND query (a sort IS an edit,
     so the saved-search "• edited" marker rules apply) and re-running. Chip in FIND becomes clickable and opens the dialog.
   - Ctrl+K browser: same query rewrite. Stacking over the browser is decision 3's one allowed stacked case; if the host
     cannot stack cleanly, reuse G6's close-and-reopen-on-same-query flow and say so in the report. Browser "unsorted recents"
     via `directive_of_query` as the TUI.
   - FILES: `logic::files` `sort_state` / `apply_sort_state`, applied live to the FILES view. NO "save as default" (decision 5:
     M9); the dialog states "applies until restart" in a muted hint for FILES. Reuse the FILES list reload path, never block.
     FILES gets a sort chip/button in its header if one is missing (small, muted, like FIND's) opening the dialog.
   - Finder row sort (`with_row_sort`): OUT of scope.
3. Opening: chord `OpenSortDialog` = primary+r SCOPED to lists (rail/drawer focused + inside the Ctrl+K browser; never
   Everywhere/editor: Ctrl+R is vim redo). Which target the chord picks = the focused view (FILES / FIND) or the browser.
   Also palette row "Sort…" (target = focused view, FILES if none) and chip click. Check collisions with a keymap test.
4. Property sort: values fetched async via core (`PropertySort::fetch` equivalent for the GUI — if it requires TUI `AppTx`,
   do the async fetch in the GUI with the same core call and keep the logic in `logic::sort` toolkit-free); results arrive on
   the UI thread, stale responses dropped (newest key wins); missing key sorts last as in the TUI.
5. Rules: GUI only reads; every read async off the UI thread; no `std::fs`; no hardcoded `.md` or `/`; `tui/src/logic`
   must not name UI crates or `crate::{components,app,app_screen}`. NEVER run git write commands. Never invent a GPUI API
   (grep ~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/). Read
   `.agents/skills/gpui-kit/SKILL.md` + `references/coding-guides.md` and the design guides. No subagent spawning. Don't
   delete in /tmp or `example/`.

Tests (GPUI + real temp vault, current-thread runtime like search_tests.rs): each target re-sorts (FILES by modified desc;
FIND query gets the order directive; browser likewise); property sort fetches values and orders, missing last; FILES group-dirs
toggle; chord inert in the editor (keymap test) and works from rail/drawer/browser; palette row opens it; Esc keeps state
and restores focus; FIND saved-search breadcrumb shows "• edited" after a sort; chip click opens it; stale property fetch dropped.

Gates (all 7, report results): fmt, clippy -D warnings, nextest workspace (known failures: extraction_snapshot from stray
example/ files; flaky a_taken_name_cannot_be_confirmed / a_created_note_refreshes_the_listing under load), rustdoc -D warnings,
bench check, check-host-fs.py, check-logic-layer.sh.

Report plans/m7/task-g7-report.md: decisions (esp. browser stacking), caveats, ~10 step manual checklist (sort FILES by
modified desc, FIND by a property, browser by title, chord scoping in editor/vim, group dirs, restart: FILES back to default).
