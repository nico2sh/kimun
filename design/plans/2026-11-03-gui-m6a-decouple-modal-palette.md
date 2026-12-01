# M6 slice A — D1 + D2 (TUI decouple) then G1 (GUI modal host + command palette)

Spec: design/adr/0049, design/adr/0050, CONTEXT.md, CLAUDE.md. Inventory (authoritative design): plans/m6/inventory.md — read §0, §1–§5, §6 (D1, D2, G1), §7. Slice context: M5 done (shell, drawers, FILES, links, footer).

## User rulings (2026-11-03)
- M6 ships: palette, leader + which-key, note menu, rename, move, delete, create note, note finder + link chooser, quick note, journal, pinned jumps/toggle. Deferred: pinned-notes dialog, FILES sort dialog, leader cheatsheet, Properties, Ctrl+K search browser, saved searches, theme picker, workspace switcher, update/info.
- Modal host: kit `window.open_dialog` on Root + thin workspace state for single-slot rules.
- Chords (GUI): leader primary+shift+b, palette primary+shift+p, quick note primary+shift+w, plus primary+o finder, primary+j journal, F2 file operations, primary+q quit (check collisions with existing chords and the vim rule; list in the report). Palette: fuzzy (logic filter + kit `filterable(false)`), all commands shown, unavailable ones disabled with a reason, GUI-only layout actions (ToggleRightDrawer, MoveView*, Split/Unsplit slot, FocusRegion) added as GUI palette rows (GUI-only rows, not shared leader leaves).
- Defaults taken from the inventory proposals: kit Escape behaviour in the palette (clear query then close); space leader in vim Normal kept (TUI parity); which-key docked above the Footer; context menu = Rename/Move/Delete only; open note deleted/moved => empty editor state + FILES on the parent, and refuse the op if the pre-op flush fails (G3, later).
- Names: pick names for the new logic module/types that do not collide with CONTEXT.md terms (avoid command/intent/action/overlay), update CONTEXT.md in D1 if a new term is introduced.

## Global constraints
- NEVER run git write commands. No subagents. The user commits. Never delete anything in /tmp or example/.
- Read first: .agents/skills/gpui-kit/SKILL.md + references/coding-guides.md and .agents/skills/gpui-kit-design-guides (+ references/design-guides.md) for G1. Never invent a GPUI API: grep ~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/.
- TUI behaviour unchanged in D1/D2 (all existing tests keep assertions). tui/src/logic names no UI crate nor crate::{components,app,app_screen} (check-logic-layer.sh). CLAUDE.md: GUI only reads files; all mutation via core; never hard-code `.md` or `/`.
- 7 gates: cargo fmt --all -- --check; cargo clippy --workspace --all-targets -- -D warnings; cargo nextest run --workspace --no-fail-fast; RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace; cargo check --profile bench --workspace --all-targets; python3 .github/scripts/check-host-fs.py; bash .github/scripts/check-logic-layer.sh.
- Known unrelated failure: kimun_core::extraction_snapshot while the user's untracked example/personal/projects/list.md exists.
- Reports: plans/m6/task-d1-report.md, task-d2-report.md, task-g1-report.md (G1 with numbered manual-gate checklist + deviations).

## Tasks
- **D1** inventory §6 D1: overlay vocabulary (OverlayOpen/OverlayKind) and leader routing (`route(action, ctx) -> Route`, the four async jobs) into logic; TUI delegates.
- **D2** inventory §6 D2: palette rows (fuzzy filter), which-key model, neutral leader key feed into logic; TUI delegates.
- **G1** inventory §6 G1: modal host + command palette in the GUI: palette opens via chord and `EditorRequest::OpenPalette`, fuzzy filter, rows with shortcut hints (custom column from the GUI keymap), disabled rows with reasons, selecting a row runs the same route the leader would (for actions that exist in the GUI: save, toggle/focus/move drawers, find, replace, FILES, follow link, etc.); focus returns to the opener on close; async focus must not steal from an open dialog; workspace captures Window handle in `start` so async results can open dialogs. Tests: GPUI UI tests (open/close, filter, run a row, disabled row, Escape, focus restore, vim mode chord).
