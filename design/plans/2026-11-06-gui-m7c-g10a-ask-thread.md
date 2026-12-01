# M7c — G10a: Ask Thread in the editor area (GUI). G10b (Sources view ASK, reader, citations) follows.

G10 (plans/m7/inventory.md §G10) is two slices: it is the largest GUI piece left in M7. **G10a = the Thread** (this plan):
the editor area swaps to the conversation, composer, turn actions, routes, capability gating, swap rules, save-as-note.
**G10b = Sources**: rail view ASK, ranked sources of the selected turn, reader with section highlight, clickable citations,
leader `a y`. G10a leaves clearly marked hooks for G10b (list below). One manual gate after each.

Read first: plans/m7/task-d4-report.md (API of `ask::{Thread,Turn,AskSource,jobs,save,citations}`, `logic::ask_flow::AskFlow`,
`logic::rag_caps`, stub-transport recipe, "Left in the TUI" list), plans/m7/task-g9-report.md (Caps stored on Workspace,
`rail_views(caps)`, `hosts()`, `start_rag_sync`), task-g3-report.md + gui/src/workspace/attachment.rs (the pattern for a view that
takes the editor Panel in place of the editor: flush/leave the open note, `NoteHost.note = None`, taking it down when a note
opens), task-r1/n1/r2 reports (show_modal/Slot, lane_row, tasks::joined/TaskSlot, toasts via flash/flash_error).
TUI reference (spec, wording — copy the strings verbatim): `tui/src/components/ask_thread.rs` (composer, turn render, status
lines "… thinking", "✗ {msg}", "[r] retry", chips Send/Copy/Save as note/Regenerate/New, `sync_actions`, `begin_turn`,
`regenerate_selected`, `handle_data`, `save_selected`, `copy_selected`), `tui/src/app_screen/ask.rs` (show/leave/hide rules),
`tui/src/app_screen/editor.rs` (`open_ask_workspace`, `ensure_ask_workspace`, `perform_ask_step` ~2051, `ShowCreateWithContent`
~1228), `tui/src/logic/leader_route.rs` (`AskStep`).

## Build
1. **Thread view** `gui/src/workspace/ask.rs` (+ `ask_tests.rs`): a GPUI entity holding `ask::Thread` and the composer
   (kit `Input`, single line like the TUI). Turn list is a scrollable column (virtualised if cheap, plain scroll otherwise):
   per turn the question, the answer (wrapped paragraphs; the `[n]` citations styled as citations via `ask::citations::scan`,
   NOT yet clickable — G10b hook), a status line while pending ("… thinking") or failed ("✗ {msg}" + retry hint), selected turn
   highlighted, auto-follow the bottom when a new turn starts or the selected turn completes. Keyboard: Up/Down/PageUp/PageDown
   change the selected turn when the composer is empty or the list has focus (mirror the TUI; check ask_thread.rs keys), Enter
   in the composer sends, Esc returns focus to the editor area's previous owner (the note editor is gone while Ask shows:
   focus the drawer/rail instead — say what you chose). Action row (kit Buttons): Send, Copy, Save as note, Regenerate, New,
   enabled by the TUI's `sync_actions` rule. Composer placeholder / disabled text: TUI strings ("Ask a question" /
   "server unavailable"). Answers render the existing answer text only; no markdown framework — if the TUI renders markdown
   (components/markdown_lines), do the closest simple thing (bold/italic/code/list lines via the editor's own markdown helpers if
   a toolkit-free one exists; otherwise plain wrapped text and say so in the report as a gap).
2. **Asking.** Send = `begin_turn` rules (client required, trimmed non-empty, `history()` then `thread.ask`), then
   `tokio::spawn(ask::jobs::ask(client, question, history, turn_id, tx))` on the window runtime. `AppMessage::Ask(AskData::
   AnswerReady{turn_id, result})` → `thread.complete/fail`, stale ids dropped by `Thread`, bottom-follow when that turn is
   selected. `AskData::ReaderNote` stays ignored (G10b). Regenerate = `regenerate_selected` rules (client checked before
   rewinding). New = clear thread, composer focus. Client from `logic::rag_caps::ask_client(settings, vault, status)`,
   refreshed whenever `Caps.ask` flips (G9 already stores Caps; hook the flip in `on_rag_status`). Capability loss keeps the
   thread readable, composer disabled, Send/Regenerate disabled with the TUI's reason.
3. **Editor-area swap** (attachment pattern): `AskFlow` on the Workspace is the single record of "Thread showing".
   Entering: flush/leave the open note exactly like the attachment view (a failed flush refuses and says why); `NoteHost.note =
   None`, ticks stopped; `route_facts(ask_shown)` becomes real (replace the `false` in `route_facts`, route.rs ~57) so note-scoped
   routes read "No note open" while Ask shows. Every editor-area swap (open note any door, show attachment, workspace close/
   switch hook, create-and-open) calls `AskFlow::hide_if_shown()` first; `true` → take the Thread down (it survives in memory in
   the Workspace) and apply "drawer to FILES without revealing" per the TUI rule — in G10a the drawer is not on ASK yet, so just
   take the Thread down (G10b adds the drawer switch; leave a marked hook). The Thread survives leaving and re-entering.
4. **Doors.** Leader `a f/n/y/e/r/s` through `LeaderRoute::Ask(step)` (route.rs: lift the blocks): `Focus` = show Thread +
   focus composer; `New`; `Copy`; `Save`; `Regenerate`; `Source` = G10b (until then flash a "coming" notice via the existing
   `NOT_YET`-style reason, palette shows blocked). Gate every step by `ask_unavailable_message(status)` EXCEPT those that only
   read the existing thread (Copy; Focus on a non-empty thread may show the thread read-only — mirror what the TUI's
   `open_ask_workspace` does, verbatim). F6 `OpenAsk` (TUI default ActionShortcuts) bound in gui/src/keymap.rs: remove it from
   the "unbound M7+" list, add the keymap test, same behaviour as `Focus`. Palette rows enabled/blocked with the message as reason.
5. **Copy / Save as note.** Copy = `ask::save::copy_text(turn)` through the existing clipboard path (find how the GUI copies
   today: yank row / editor copy), toast "Copied" only if the TUI flashes it (copy its wording). Save = `ask::save::
   {suggested_path, note_content}` → `vault.free_note_path(&path)` (async, off the UI thread) → the M6 create dialog prefilled
   with the path AND the content (extend `offer_create` / the create dialog with an optional initial content; creation stays
   `create_note(vault, path, Some(content))` in core; the dialog's existing validation/taken-name flow unchanged) → on success
   opens the note (leaves Ask via `hide_if_shown`). `ShowCreateWithContent` AppMessage routes here too (it is ignored today).
6. **Rail.** Do NOT add the ASK cell (G10b). `Caps.ask` keeps flowing; `rail_views` hook stays marked.
7. **Footer/status.** No change (G9 label already). Keep `hosts(Ask)` false.
8. **Tests** (GPUI + real temp vault + stub `QueryTransport` as in semantic_tests.rs, current-thread runtime): ask → AnswerReady
   renders the answer; blank question/no client does nothing; stale turn id dropped; failure shows "✗ …" and Regenerate retries;
   regenerate rewinds and re-asks; selection keys move the selected turn; capability loss keeps the thread readable and disables
   send (message text exact); capability back re-enables; leader `a f` shows the Thread, flushes a dirty note first and a failed
   flush refuses; opening a note (FILES, finder, follow) takes the Thread down and keeps the thread; re-enter shows the old turns;
   `route_facts` says Ask shown (note-scoped route → No note open); New clears; Copy puts `copy_text` on the clipboard; Save
   creates `ask/<slug>` (or taken-suffix) with the note content and opens it; F6 binds (keymap test) and the "unbound" list no
   longer holds `OpenAsk`; palette rows blocked with the exact message when unavailable.

## G10b hooks to leave (marked `// G10b:` comments, no dead code)
rail cell ASK in `rail_views`; drawer switch on `hide_if_shown`; clickable citations (`after_input` focus_citation); `AskStep::Source`;
`AskData::ReaderNote`; sources sync (`AskFlow::synced`/`answer_ready`).

## Rules
GUI only reads files; all FS mutation is core (`create_note`, `free_note_path`). No hardcoded `.md` or `/`. `tui/src/logic` must
not name UI crates. Every read/network call async off the UI thread. Reuse R1 helpers (`show_modal`, `lane_row`, `tasks::joined`/
`TaskSlot`, `vault_or_flash`, toasts). No user-visible text beyond TUI strings except where listed; list every new string in the
report. If a kit widget is added, map its colour roles in gui/src/theme.rs `apply_to_kit` and extend its test. Read
`.agents/skills/gpui-kit/SKILL.md` + `references/coding-guides.md` + the design guides first; never invent a GPUI/kit API (grep
~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/). NEVER run git write commands. No subagent
spawning. Don't delete in /tmp or example/. Build on the uncommitted tree (R1/N1/R2/G9 + the SEM/path fixes); do not revert it.
Keep skills-lock.json out. No real network in tests.

## Gates (all 7; read exit codes yourself, never claim clean from a truncated tail)
fmt, clippy -D warnings, nextest workspace (known: extraction_snapshot; flaky a_taken_name_cannot_be_confirmed /
a_created_note_refreshes_the_listing), rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh.

## Report
plans/m7/task-g10a-report.md: files table, decisions (focus on Esc, markdown level, swap/flush behaviour, create-dialog content
extension), new strings, where each read/network call runs, caveats, G10b hooks list, manual checklist (needs a real kimun-server
with an LLM for the online path: how to run it; no-URL path: F6/leader flash the TUI message; ask, answer, regenerate, new, copy,
save as note creates `ask/<slug>`; open a note from FILES while Ask shows → editor returns, thread survives, F6 shows old turns;
kill the server → thread readable, composer disabled).
