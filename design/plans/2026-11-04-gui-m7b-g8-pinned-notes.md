# M7b — G8: pinned-notes dialog (GUI)

Spec: plans/m7/inventory.md §G8 + decision 6 + user ruling (ships, last slice of M7b); CONTEXT.md **Pinned notes dialog**.
TUI reference: `tui/src/components/dialogs/pinned_notes_dialog.rs` (load + missing flags, `persist_pending`, move/unpin,
digit open), `tui/src/logic/leader_route.rs` `jobs::jump_to_pinned` (flash wording), `logic::message::{PinnedRow,
OverlayData::PinnedNotesLoaded}`, `logic::overlay_open::OverlayOpen::PinnedNotes`. Core: `list_pinned_notes`
(truncates to `PINNED_NOTES_CAP`), `unpin_note`, `move_pinned_note(path, delta)`, `exists`.
Patterns: plans/m7/task-g6-report.md, task-g7-report.md (modal host `modal.rs`, `ModalKind`, route.rs lift, palette leaf,
close-before-run, file-op closes modals, tokio load + UI-thread apply, generation guard).

## D (small logic seam, TUI behaviour unchanged)
New `tui/src/logic/pinned.rs` (toolkit-free, no `crate::{components,app,app_screen}`):
- `async fn load(vault) -> Result<Vec<PinnedRow>, String>` (error text "could not read pinned notes: {e}"; per-pin `exists`).
- `async fn move_by(vault, path, delta) -> Outcome`, `async fn unpin(vault, path) -> Outcome` where `Outcome` carries the
  flash text exactly as the TUI says today (ok = none; `Ok(false)` = "pinned notes changed — could not move {path}" /
  "not pinned: {path}"; Err = "could not reorder pinned notes: {e}" / "could not unpin {path}: {e}").
- `fn open_target(rows, index) -> Result<VaultPath, String>` ("no pinned note {n}" / "pinned note not found: {path}").
- Pure `fn swap_selection(len, selected, delta) -> Option<(usize, usize)>` for the optimistic move + cursor follow.
TUI dialog + `jump_to_pinned` delegate to these (no wording or behaviour change; existing tests stay green; add unit tests
for the new fns on a temp vault).

## G (GUI)
1. `ModalKind::PinnedNotes` — kit Dialog, fixed height = `PINNED_NOTES_CAP` rows (never resizes), title "Pinned notes".
   No query input. Rows: number lane (1..9), note title/name over path (reuse `entry_row`-style if cheap, else simple),
   missing rows dimmed with "(missing)". Empty state: "No pinned notes yet — leader m i pins the open note"
   (shown only after the first load lands; before that, blank). Selected row = fill (design guide).
2. Keys (dialog focus handle owns them): digit 1-9 opens that row (no filter); Up/Down (and j/k) move the selection;
   Enter opens selected; Alt+Up / Alt+Down (and K/J with shift, TUI parity) raise/lower the selected pin; Delete / `d`
   unpins; Escape closes. Chorded keys other than these are swallowed, never unpin by accident (TUI rule). Click selects,
   click on selected opens; wheel scrolls selection. Footer buttons: Open, Raise, Lower, Unpin, Close (ghost, xsmall,
   disabled when n/a; tooltips with the key). "Raise/Lower", never "Up/Down".
3. Open: missing → flash "pinned note not found: …", dialog stays; ok → close modal then open through the existing
   `open_note` path (save-before-switch as other opens). Out-of-range digit → flash "no pinned note N".
4. Every change written as made, no commit/cancel: move/unpin = optimistic local edit, `tokio::spawn` core write, then a
   reload (always, success or failure). One write-and-reload at a time (`persist_pending`, TUI rule); keys during
   pending are ignored. Reload applies on the UI thread, generation-guarded (stale/closed dialog drops it); cursor clamped
   after unpin; cursor follows a moved row.
5. Openers: leader `f p` (`OverlayOpen::PinnedNotes` lifted in route.rs, blocked "No workspace" without a vault),
   palette leaf `+find · pinned notes` (check palette.rs for how `LeaderAction::FindPinned`-like leaves map; no chord —
   TUI has none, so no keymap change unless one already exists in `ActionShortcuts`; check first). Toggle semantics like the
   other modals (same opener closes). Leader digits 1-9 already work (`jump_to_pinned`); untouched.
6. Pin changes made elsewhere while the dialog is open (leader `m i`) are not live-pushed; the dialog reflects disk on
   open and after each own edit (parity). File ops landing (rename/move/delete of a pinned note) close modals via
   `file_op_closes_modals` as today.
7. Theme: only already-mapped kit widgets (Dialog, Button, Tooltip?). If a new widget is added, map its roles in
   `gui/src/theme.rs::apply_to_kit` and extend its test.

## Rules
GUI only reads files; all pin writes go through core on tokio; every read async off the UI thread; no `.md` / `/` hardcoded;
`tui/src/logic` must not name UI crates. NEVER run git write commands. No subagent spawning. Never invent a GPUI API (grep
~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/). Read `.agents/skills/gpui-kit/SKILL.md`
+ `references/coding-guides.md` + design guides first. Don't delete in /tmp or example/.

## Tests
Logic: load order + missing flag + cap; move_by/unpin outcomes (ok, not pinned, moved-away); open_target cases;
swap_selection edges. GUI (real temp vault, current-thread runtime like saved_searches_tests.rs): leader `f p` opens,
rows ordered numbered, empty before tokio runs then lists; digit opens the note and closes; missing row dimmed, refuses
(flash, stays open); raise/lower persist (core `list_pinned_notes` reflects, cursor follows); second move while pending
ignored; unpin removes (core), cursor clamps; empty state; Escape closes and focus returns; palette leaf unblocked, blocked
without vault; stale reload after close dropped; chorded keys do not unpin.

## Gates (all 7, report results)
fmt, clippy -D warnings, nextest workspace (known: extraction_snapshot; flaky a_taken_name_cannot_be_confirmed /
a_created_note_refreshes_the_listing), rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh.

## Report
plans/m7/task-g8-report.md: decisions, caveats, ~10-step manual checklist (pin three via leader m i, f p, digit opens,
raise/lower then leader digits follow new order, unpin, delete a pinned note on disk → missing row, click behaviours, light/dark).
