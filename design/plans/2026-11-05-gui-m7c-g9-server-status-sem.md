# M7c — G9: server status + SEM view (GUI)

Spec: plans/m7/inventory.md §G9 + decisions 1/1b (user ruling: the GUI runs the TUI's `spawn_rag_sync`, only when
`kimun_server_url` is set). API and findings: plans/m7/task-d4-report.md (READ IT FULLY: signatures of `logic::rag_caps`,
`logic::views::SemanticSource`, `spawn_rag_sync` behaviour, stub-transport recipe, risks). Patterns: plans/m7/task-g5-report.md
(FIND + TAGS views over `DrawerList`), task-r1/n1/r2 reports (show_modal/Slot, lane_row, tasks::joined, toasts — use them,
no copies). TUI reference: `tui/src/components/semantic_search.rs` (spec, input, "Searching…", Enter opens, right-click
menu), `tui/src/app_screen/editor.rs` RagStatus arm (~1333) and `OpenDrawerView` SEM flash.

## Build
1. **Sync lifecycle.** When the workspace opens a vault and `rag::rag_configured(&settings)`, call
   `rag::spawn_rag_sync(vault, &settings, tx.clone())` on the window runtime; keep exactly ONE handle on the workspace; abort
   it on drop/workspace close (and before any respawn). No URL → nothing started, status stays Disabled. The GUI has no
   vault switch yet (M8/M9): note in the report where a respawn hook must go.
2. **Status in the workspace.** Add `rag_status: RagStatus` (default Disabled) and handle `AppMessage::RagStatus(status)`:
   `Caps::from_status` + `Caps::changed` → on a flip, rebuild the rail (below) and `cx.notify()`. Store the full `Caps`
   (semantic AND ask) — G10 consumes `ask`; G9 draws only SEM. `AppMessage::ServerUpdate` stays ignored here (M10), say so.
   Footer: a muted `RagStatus::label()` segment ("rag: online" …) in the status row, hidden when `None`/Disabled, TUI parity;
   keep the narrow-window rule (path first, then save state, this segment cut first).
3. **Dynamic rail.** `RAIL_VIEWS` const → `shell_layout::rail_views(caps) -> Vec<DrawerView>`: Files, Find, [Semantic if
   caps.semantic], Tags, Links, Outline, [Ask only when G10 lands — leave a clearly marked hook, not drawn in G9], Config
   pinned last (match the TUI ITEMS order; check `tui/src/components/activity_rail.rs` ITEMS). Update every user of
   `RAIL_VIEWS` (workspace.rs rail cursor/indices, files.rs, file_ops.rs, route.rs, sort.rs and tests) to use the dynamic
   list; `rail_cursor` must stay valid when the list shrinks/grows (clamp, keep the same view under the cursor when
   possible). An ACTIVE or placed SEM view stays put when its capability drops — only the rail cell goes (TUI rule);
   persisted `[gui.views.semantic]` placement must survive when the server is off (ADR-0050 §5: unknown/unplaced ids kept) —
   test a round trip with the server off. Opening SEM while unavailable (leader/palette) flashes
   `rag_caps::semantic_unavailable_message(status, configured)` and does not open.
4. **SEM view** `gui/src/workspace/semantic.rs`: query input (kit Input) + `DrawerList` over `ListCore` driven by
   `SemanticSource::new(vault, settings)` (lazy install on first reveal, like the TUI `ensure_source`); rows = FILES-style
   note rows (`lane_row`/`entry_row` reuse, whichever FIND/TAGS use); `LOCAL_FILTER = false` (no local re-filter);
   debounce is inside the source; "Searching…" while loading; blank query = empty state hint ("Type to search by meaning");
   no client/error = no rows plus a muted line from the status ("Server offline" etc., from `RagStatus::label`/messages —
   wording only from existing strings, do not invent new user-facing text beyond the hint). Enter / double-click opens the note
   (the existing open path, save-before-switch); right-click = FILES entry menu (`menu_target`); Esc returns focus to the
   editor; arrows/Home/End from `DrawerList`. Title "Semantic search" (`view_name`). Focus the input when the view opens, like FIND.
5. **Routes.** Leader `drawer.semantic` / any `LeaderRoute` for the SEM drawer lifted in route.rs (open via the rail-open
   path, gated as in 3); palette leaf shows enabled/blocked with the message as the blocked reason (follow how G5/G6 blocked
   rows state their reason). No new chord unless the TUI default keymap has one for SEM — check `ActionShortcuts`/settings
   defaults first; if it does, bind it in the GUI keymap with a test, else none.
6. **Tests** (GPUI + real temp vault, current-thread runtime like search_tests.rs; stub transport per the D4 recipe, add
   `async-trait` as a gui dev-dependency; a test constructor `SemanticView::with_client(..)` or a `#[cfg(test)]` injection
   point — keep production construction on `SemanticSource::new`): status → rail (SEM cell absent on Disabled/Offline/
   Unauthorized/NotConfigured, present on Online/Syncing with or without llm), flip drops the cell but keeps a placed view;
   cursor clamp; persisted placement survives server off; typing a query lists one row per note in server order after the
   debounce (advance ≥250 ms), blank query makes no call, error → no rows + message; Enter opens the note; right-click menu;
   unavailable open flashes the exact message and does not open; `spawn_rag_sync` not started without a URL (assert
   `None` path via `rag_configured`); one handle only (second spawn attempt is refused/aborts the first); footer label shows
   and hides. Keymap/palette tests as applicable.

## Rules
GUI only reads files; every read/network call async off the UI thread (tokio); never block. No hardcoded `.md` or `/`.
`tui/src/logic` must not name UI crates. Reuse R1 helpers (`show_modal`, `lane_row`, `tasks::joined`, `vault_or_flash`,
toasts via `flash`/`flash_error`). If a kit widget is added, map its colour roles in gui/src/theme.rs `apply_to_kit` and
extend its test. NEVER run git write commands. No subagent spawning. Never invent a GPUI/kit API (grep
~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/; read `.agents/skills/gpui-kit/SKILL.md`,
`references/coding-guides.md`, design guides). Don't delete in /tmp or example/. Do not start a real server or network call in
tests. Build on the uncommitted R1/N1/R2 tree; do not revert it. Keep skills-lock.json out.

## Gates (all 7; read exit codes yourself, never claim clean from a truncated tail)
fmt, clippy -D warnings, nextest workspace (known: extraction_snapshot; flaky a_taken_name_cannot_be_confirmed /
a_created_note_refreshes_the_listing), rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh.

## Report
plans/m7/task-g9-report.md: files table, decisions, where every read/network call runs, caveats (respawn hook for M8/M9,
two apps syncing one vault, ServerUpdate ignored), manual checklist (needs a real kimün server for the online path: say how to
run `kimun-server`; and the no-URL path: rail has no SEM, no footer segment; the offline path: set a bad URL → SEM absent,
footer "rag: offline"; online with embedder: SEM appears, search lists notes, Enter opens, right-click menu; leader/palette
open when unavailable flashes the message; kill the server mid-session → cell disappears, placed view stays; restart the app
with SEM placed and server off → layout intact).
