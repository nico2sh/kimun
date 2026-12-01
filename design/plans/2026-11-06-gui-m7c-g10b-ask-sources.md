# M7c — G10b: Sources view ASK, reader, clickable citations (GUI). Last M7 slice.

G10a (done, gated) built the Thread. G10b adds the drawer view ASK = **Sources view** (CONTEXT.md: Sources view, Source reader):
ranked sources of the selected turn, a reader that shows the whole note with the retrieved section highlighted, clickable `[n]`
citations in the Thread, the rail cell, leader `a y`/`a s` (TUI `AskStep::Source`), and the drawer/Thread sync rules in `AskFlow`.

Read first: plans/m7/task-g10a-report.md (hooks list, decisions), plans/m7/task-d4-report.md (`AskFlow` API: `enter/leave/
hide_if_shown/synced/after_input/answer_ready`, "Left in the TUI" list for ask_sources.rs), plans/m7/task-g9-report.md (`rail_views
(caps)`, `hosts()`, Caps), task-g5-report.md and gui/src/workspace/find.rs (the precedent for a drawer view with a preview: FIND
drives `logic::preview::PreviewModel`; copy that approach — reader = the same preview component with a range highlight, NOT a new
one), task-r1 report (`lane_row`, DrawerList). Grep every `// G10b:` in gui/src (ask.rs, route.rs, shell_layout.rs,
semantic_tests.rs) — each marks a spot to fill. TUI spec/wording (verbatim strings): `tui/src/components/ask_sources.rs`
(SourceRow, set_turn/refresh/reset, focus_source, open_reader, note-load lifecycle + stale drop, `locate::section_range`
highlight), `tui/src/components/ask_thread.rs` (`click_turns`, `citation_at_column`), `tui/src/app_screen/ask.rs`,
`tui/src/app_screen/editor.rs` (`perform_ask_step` Source arm ~2071, `open_ask_workspace`, `ensure_ask_workspace`),
`tui/src/ask/{locate,citations,mod}.rs`, `tui/src/logic/ask_flow.rs`.

## Build
1. **Sources view** `gui/src/workspace/ask_sources.rs` (+ `_tests.rs`): a drawer view over `DrawerList<SourceRow>` (rows built
   synchronously from the turn's `AskSource`s, `Filter` = none unless the TUI filters: it has a fuzzy filter input over
   "heading path" — mirror it if DrawerList can host the input like FIND/SEM, else say so). Row = rank + heading
   (`display_heading`) + path, via `lane_row` (rank number in the lane), journal date if the TUI shows it. Title "Sources" (TUI
   title). Empty state = TUI strings (no turn / thinking / no sources). Keys: DrawerList's (arrows/Home/End), Enter or double-click
   opens the **reader** on that source, Esc returns focus to the Thread composer, the yank-row chord yanks what the TUI yanks. API:
   `set_turn(turn_id, sources)` (no-op on same id — keeps selection and reader), `refresh(turn_id, sources)` (always
   rebuilds, collapses the reader), `reset()`, `focus_source(ordinal)` (ordinal → row by matching, never `ordinal - 1`; clears the
   filter; collapses the reader), `open_reader(index)`.
2. **Source reader**: below/over the list like FIND's preview (same expand cycle: Collapsed → Context → Full if FIND has it).
   Load = `vault.get_note_text(path)` on tokio, off the UI thread, keyed by path AND ordinal, stale loads dropped (a source switch or
   new turn before the load lands must not clobber), cached per path; result routed through `AppMessage::Ask(AskData::ReaderNote
   {path, text})` (existing message; fill the `// G10b: ReaderNote` arm) or a direct gpui task if the existing G5/G6 pattern
   does that without the message — pick one, say which. Highlight = `ask::locate::section_range(text, source.match_heading(),
   chunk_text)` rendered with the preview model's range highlight; scroll the highlight into view; no range → show the note
   unhighlighted. States: loading / failed (TUI strings) / ready. A truncated huge note follows the preview's existing cap.
3. **Rail + hosting.** `rail_views(caps)` gains `DrawerView::Ask` when `caps.ask` (TUI ITEMS order; before Config), `hosts(Ask)`
   stays FALSE (Ask is never restored/recorded: the TUI rule — placing it in persisted layout would reopen it with no thread);
   fix the G9 tests that asserted "no ASK cell before G10b" and the `hosts(Ask)` test (keep it false). Rail click on ASK =
   `AskFlow::switch_to(true)`: shows the Thread (G10a enter rules: flush/refuse) and the Sources view; switching the drawer to any
   other view = `leave` (Thread down). Capability loss: the cell goes; an active ASK drawer stays showing (TUI rule, like SEM) with the
   thread readable.
4. **Sync rules** (AskFlow is the single record): on Enter → point Sources at the selected turn unconditionally
   (`set_turn` + `flow.synced(id)`). After a Thread input event (selection change, citation click) call
   `flow.after_input(selected_id, citation)`: `sync_sources` → `set_turn` + `synced`; `focus_citation` → `focus_source(ordinal)`.
   `AnswerReady`: handing it to the thread always; `flow.answer_ready(turn_id, selected)` true → `refresh(turn_id, sources)` +
   `synced`. Regenerate re-syncs after the rewind. New = thread `clear` + Sources `reset`. `hide_if_shown() == true`: drawer goes from
   ASK to FILES **without revealing a hidden drawer** (TUI rule; a drawer left on ASK would read the next ASK click as toggle-off):
   fill the `// G10b:` in `hide_ask`. Also verify the other editor-area swaps all go through `hide_ask` (G10a did it for note open and
   attachment); add tests for each door (finder, follow link, FILES, create-and-open).
5. **Clickable citations** in the Thread (`render_answer`): hit-test over the shaped line (or per-citation inline elements if
   the kit/GPUI text API allows without inventing one — check `StyledText`/`TextLayout::index_for_position` in gpui-pre-0.3.11) →
   `ask::citations::scan` ranges → ordinal via `Turn::source_for_citation(n)` (unknown `[n]` stays inert) → select that turn if
   it isn't, then `after_input(.., Some(n))` → `focus_source(n)`, then open the reader on it (TUI: click selects the source, the
   reader is `a s`; mirror `click_turns` exactly — read it first and say what it does). Pointer: hand cursor on a clickable
   citation. Keyboard: no new chord unless TUI has one.
6. **Leader.** `AskStep::Source` (G10a flashes "Not in the desktop app yet"): ensure the Ask workspace (`ensure_ask_workspace`
   = show Thread if hidden, gated by `ask_unavailable_message` exactly as the TUI), sync Sources to the selected turn, `open_reader(0)`,
   focus the drawer. Palette row enabled/blocked consistently with the other Ask steps. Remove the placeholder reason and its
   test, add the new one.
7. **Tests** (GPUI + temp vault + stub `QueryTransport` as in ask_tests.rs; current-thread runtime): rail cell present iff
   `caps.ask`; cell gone on loss but active drawer stays; rail click enters Ask and shows rows for the selected turn in rank order;
   selecting another turn re-points rows; Enter on a row opens the reader, load async, stale load dropped (switch source before
   load lands), highlight range = `section_range` for a fixture (assert the resolved range, and the no-range case), failed load
   shows the TUI text; same-id `set_turn` keeps selection; `refresh` replaces and collapses; AnswerReady for the selected turn
   refreshes Sources, for another turn does not; New resets Sources; opening a note via each door takes the Thread down AND the drawer
   off ASK to FILES without revealing a hidden drawer; a citation click focuses the right source (ordinal ≠ position fixture
   with `ordinal: 0` fallback and an out-of-order server ordinal) and an unknown `[n]` does nothing; leader `a y` opens reader
   on source 0 and focuses the drawer; blocked with the exact message when unavailable; `hosts(Ask)` false and a persisted layout
   round trip does not store Ask; yank-row yanks the TUI text.

## Rules
GUI only reads files (`get_note_text` is a read, off-thread). No hardcoded `.md` or `/`. `tui/src/logic` must not name UI crates
(if you must move anything toolkit-free out of the TUI components, e.g. the source row's haystack/rank, put it in `logic::`). Every
read async off the UI thread. Reuse R1/G5 helpers (`DrawerList`, `lane_row`, `tasks::joined`/`TaskSlot`, toasts). No new user text
beyond TUI strings; list any new string. Kit widget added → map colour roles in theme.rs `apply_to_kit` and extend its test. Read
`.agents/skills/gpui-kit/SKILL.md` + `references/coding-guides.md` + design guides first; never invent a GPUI/kit API (grep
~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/). NEVER run git write commands. No subagent
spawning. Don't delete in /tmp or example/. Build on the uncommitted tree; do not revert it. Keep skills-lock.json out. No real
network in tests. Remove every `// G10b:` marker you fulfil; leave none dangling.

## Gates (all 7; read exit codes yourself, never claim clean from a truncated tail)
fmt, clippy -D warnings, nextest workspace (known: extraction_snapshot; flaky a_taken_name_cannot_be_confirmed /
a_created_note_refreshes_the_listing), rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh.

## Report
plans/m7/task-g10b-report.md: files table, decisions (reader message vs task, filter input, citation click semantics from
`click_turns`), strings, where each read runs, caveats, manual checklist (real kimun-server with LLM: ask a question with
several sources; rail ASK cell appears; click a citation → the source highlights; Enter opens the reader with the section
highlighted and scrolled into view; arrows/Esc; regenerate refreshes sources; New clears; open a note from FILES → Thread down
and drawer back on FILES; leader `a y`; kill server → cell gone, thread + sources readable; restart → ASK not restored).
