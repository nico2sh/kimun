# M6 slice B — G2: leader + which-key (GUI)

Spec: plans/m6/inventory.md §6 "G2" (authoritative), plus decision 5 and the D1/D2 results
(plans/m6/task-d1-report.md, task-d2-report.md, task-g1-report.md). Slice A (palette, modal host,
route performer `gui/src/workspace/route.rs`, `logic::leader_route`, `logic::which_key`) is done.

## User rulings
- GUI leader chord: Ctrl+Shift+B (Cmd+Shift+B on macOS = primary+Shift). Palette Ctrl+Shift+P exists.
  In vim Normal (editor focused, not Insert/Visual/pending operator) bare Space is the leader
  (`editor.space_leads()`); in plain mode / find bar / FILES filter / rail Space is NOT a leader.
- Keys are captured in the workspace `intercept_keystrokes` interceptor (`intercept_shell_key`)
  BEFORE the CharacterInput / off-editor early returns, so a pending sequence eats its keys
  (letters, digits) and never reaches the editor/IME. No pending sequence => IME/composition
  untouched.
- Pending sequence semantics (TUI parity, `keys::leader::LeaderEngine`): Esc cancels and focuses the
  editor; Backspace steps up one level; an invalid key flashes "leader: no entry for 'x'" and stays
  pending; a Ctrl/Cmd chord cancels the sequence and then dispatches normally (Ctrl+S mid-sequence
  saves). Leader is refused while a dialog is open. Leader chord pressed while pending cancels
  (toggle).
- Which-key: hidden while fluent; shown after `leader_timeout_ms` of hesitation (gpui timer; cancelled on
  fire/cancel; test with the test clock), docked above the Footer (use the `logic::which_key::WhichKey`
  model + `revealed`; header "pressed keys · caption", rows `key -> target`, controls hint
  `CONTROLS`). Themed with gui/src/theme.rs helpers (kimün theme, panel surface), no raw hex.
- Fired leaves run through the existing route performer (`perform(Route)` / `run_palette_row` path);
  unavailable leaves (route blocked) flash the reason, like palette disabled rows. Leaves that need
  later slices (finder, journal, quick note, file ops) are blocked with the existing NOT_YET reason.
- Palette rows now show leader-sequence hints (e.g. "Space t b" style per `leader_tree()` keys with
  the active gateway label) — the G1 caveat "no leader hints until G2".
- Leader is a command: add `Leader` to the GUI keymap (it is already an ActionShortcuts action; check
  `gui/src/keymap.rs` marks and the vim twin rule) and a palette row is NOT needed.

## Constraints
- Toolkit-free logic stays in `tui/src/logic` (key feed -> `LeaderEngine` -> outcome enum can live there
  if it has no UI crate names; check-logic-layer.sh). GUI-only: timer, render, interceptor.
- TUI behaviour and tests unchanged.
- TDD, UI integration tests (`#[gpui_kit::test]`), per inventory G2 "Tests" list: Space in vim Normal
  arms, in Insert types a space; reveal after the timeout; Esc / Backspace / invalid key; Ctrl+S
  mid-sequence cancels and saves; refused while a dialog is open; `t b`-style leaf blocked with the
  find bar open; leader chord toggles; digits in a sequence not typed into the editor.
- Report: plans/m6/task-g2-report.md with a ~12 step manual checklist.
