# M7c — D4: Ask and server-status seams (TUI only, behaviour unchanged)

M7c = D4 (this) → G9 (server status + SEM in GUI) → G10 (Ask workspace in GUI). Each its own plan, report, manual gate.
Spec: plans/m7/inventory.md §D4/G9/G10 + decisions 1/1b (user ruling: GUI runs the TUI's `spawn_rag_sync`, only when
`kimun_server_url` is set). Style: design/plans/2026-11-04-gui-m7b-g8-pinned-notes.md (logic seam first).

Goal: everything the GUI needs from Ask / server status is toolkit-free and reachable without `PanelSet`, ratatui or
crossterm. TUI behaviour, wording and tests unchanged.

## Scope (read each source first; keep moves minimal, re-export at old paths where it avoids churn)
1. **Ask job.** `ThreadPanel::spawn_ask` (components/ask_thread.rs ~504-531) → `ask::jobs::ask(client: Arc<RagClient>,
   question, history, turn_id, tx: AppTx)` delivering `AppMessage::Ask(AskData::AnswerReady{turn_id,result})` exactly as
   today (ordinal normalisation via `AskSource::from_chunk` stays inside). `submit` and `regenerate_selected` call it.
   Check `AskData`/`AppMessage` live in `logic::message` (they do) — nothing UI-typed enters `ask/`.
2. **Save/copy payloads.** Verify `ask::save::{suggested_path, note_content}` and the citation-stripping used by copy
   (`ask_thread` copy path) are reachable without the panel; move any panel-local helper (copy text builder, free-path
   resolution `free_note_path` + `FileOp::ShowCreateWithContent` caller) into `ask::save` / `logic::file_ops` as pure or
   vault-async fns. TUI delegates.
3. **Capability → logic.** `RailCaps` (components/activity_rail.rs) + `RagStatus::{llm_available, search_available}`:
   add `logic::rag_caps::Caps { semantic, ask }` with `Caps::from_status(RagStatus)`; `RailCaps` becomes an alias/re-export
   or `From<Caps>`. The flip detection in editor.rs `AppMessage::RagStatus` (ask_was/sem_was vs now) → a pure
   `Caps::changed(prev, next) -> Flip {semantic, ask}` used by the TUI arm. Leader `drawer.semantic` flash texts
   (editor.rs ~1457-1473) → `logic::rag_caps::semantic_unavailable_message(status)` (and the ask equivalent if any), same
   strings.
4. **Ask flow rules out of `PanelSet`.** `AskCoordinator` (app_screen/ask.rs): extract the decisions into
   `logic::ask_flow::AskFlow` (plain state: `showing: bool`, `last_synced_turn: Option<u64>`) with pure transitions
   returning intents: `enter() -> Intent::{Show, SyncSources}`, `leave() -> Intent::Hide`, `after_input(selected_turn,
   citation) -> Option<SyncSources>`, `answer_ready(turn_id, selected) -> bool /*refresh sources*/`, `hide_if_shown`
   (resets `last_synced_turn`, asks the drawer to leave Ask for FILES). `AskCoordinator` keeps only the PanelSet wiring
   and executes the intents. Transition table tested in logic.
5. **SEM row source.** `components/semantic_search.rs` (231 lines): the row source over `ChunkResult` (query → server
   `search` → rows, title/path/heading text, open target) → `logic::views::semantic` (or `logic::semantic`) implementing
   `ListRow`/`RowSource` like the other views; the TUI panel keeps render + keys only. Confirm how `QueryListPanel`
   consumes it; do not change its behaviour.
6. **`spawn_rag_sync` check (no move expected).** `rag::spawn_rag_sync(vault, &settings, tx)` is already terminal-free;
   confirm the GUI can call it (types: `SharedSettings`, `AppTx`) and that it returns the abort-able handle; document in the
   report: how it learns `kimun_server_url`, when it sends `RagStatus`, what it does when the url is unset (the plan for
   G9 relies on "not started"; verify `rag_configured`). If it needs the tokio runtime only, say so. Do NOT change sync
   behaviour. Also verify `rag::rag_client(&settings, &vault)` is reusable from the GUI.
7. **Stub transport for tests.** `server_client::RagTransport` (server_client/mod.rs ~66) behind `RagClient` (~147): add
   (if missing) a public test constructor so GUI/logic tests can build a `RagClient` over a stub transport (cfg(test) is
   not visible across crates → feature-gate or `pub` helper such as `RagClient::with_transport`). Report how G9/G10 should
   build one.

## Rules
TUI-only refactor, tests unchanged and green; new logic modules must not name ratatui/crossterm/gpui or
`crate::{components,app,app_screen}` (check-logic-layer.sh). No wording change in any message. Core untouched. No `.md` or
`/` literals. NEVER run git write commands. No subagent spawning. Don't delete in /tmp or example/.

## Tests
Logic: Caps::from_status for every `RagStatus` variant; flip detection; messages; AskFlow transition table (enter/leave,
answer for selected vs other turn, citation sync, re-enter resyncs after hide_if_shown); ask job with a stub transport
(success maps ordinals, error maps to string, turn id carried); SEM row source over a stub; any moved save/copy helper.
Existing TUI tests for ask_thread/ask_sources/semantic/activity_rail/editor RagStatus arms stay green unmodified (if one
must change, say why).

## Gates (all 7, report)
fmt, clippy -D warnings, nextest workspace (known: extraction_snapshot; flaky a_taken_name_cannot_be_confirmed /
a_created_note_refreshes_the_listing), rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh.

## Report
plans/m7/task-d4-report.md: what moved (old → new path), API for G9/G10 (exact signatures), `spawn_rag_sync` findings,
stub transport recipe, anything left in the TUI that G10 will need (list with line refs: wrap/composer/reader/PreviewPane
bits), risks for G9/G10.
