# M5b-3 — right drawer, drawer slots, move-view, directional focus across slots

Spec: design/adr/0050 (§1–§5, §7), design/adr/0049, CONTEXT.md (Drawer, Drawer slot, Activity rail), CLAUDE.md. Layout model: tui/src/logic/layout/ (PanelLayout<V>, Panel, Side, Dir, split ratios, MAX_DRAWER_SLOTS=2, move-view, focus_dir) — read its API + tests; actions: tui/src/logic/actions.rs (ToggleRightDrawer, MoveViewToLeftDrawer/RightDrawer, split/unsplit slot actions; all TUI-unbound). Current GUI shell: gui/src/workspace.rs (+ workspace/files.rs, note.rs, shell_layout.rs), gui/src/keymap.rs, tui/src/settings/gui.rs ([gui] table: drawer_left/right, widths, visibility, split ratios). Prior reports: plans/m5b1/task-2-report.md, plans/m5b2/task-g3-report.md.

## Constraints
- NEVER run git write commands. No subagents. Read .agents/skills/gpui-kit/SKILL.md + references/coding-guides.md and gpui-kit-design-guides first. Never invent a GPUI API (grep ~/.cargo/registry/src/*/gpui-pre-0.3.11 and gpui-kit-0.9.0). CLAUDE.md rules (GUI reads only; mutation via core; no hard-coded `.md` or `/`); logic names no UI crate.
- 7 gates: cargo fmt --all -- --check; cargo clippy --workspace --all-targets -- -D warnings; cargo nextest run --workspace --no-fail-fast; RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace; cargo check --profile bench --workspace --all-targets; python3 .github/scripts/check-host-fs.py; bash .github/scripts/check-logic-layer.sh.
- Known unrelated failure: kimun_core::extraction_snapshot while untracked example/personal/projects/list.md exists (user's stray note). Do not delete it.
- Keymap rules: GUI-only keymap, `primary` modifier, vim rule (only Ctrl+R/C/X/V are vim's; other Ctrl+letters stay app chords) with Ctrl+Shift twins; every shared action bound or in the GUI-unbound list, with tests. Chords must not collide with existing ones (Alt+Arrow focus, Ctrl+Tab cycle, Shift+Enter newline, Ctrl+N/Enter follow, Ctrl+E files). Choose sensible defaults and list them with rationale in the report.
- Report: plans/m5b3/task-report.md with numbered manual-gate checklist + deviations.

## Task
Bring the GUI shell to ADR-0050 §3/§4/§7 (editor group splitting UI, drag-between-drawers, custom views remain deferred):
1. **Right drawer** rendered right of the editor, with its own width/divider drag/visibility, persisted in `[gui]`; `ToggleRightDrawer` (chord) shows/hides it, focus falls back like the left drawer's.
2. **Rail** launches each view in the drawer where it lives (home side default left); the rail cell state reflects the shown view of its drawer.
3. **Move view** actions: `MoveViewToLeftDrawer/RightDrawer` move the focused/selected view (the model moves, never duplicates); the FILES view (single entity) renders wherever it lives; empty drawers hide or show an empty state; persisted.
4. **Drawer slots**: split/unsplit action(s) stack up to two views in one drawer (e.g. FILES above, a second view below) with a horizontal divider whose ratio drags and persists; views without a GUI implementation yet (FIND, SEMANTIC, ASK, TAGS, LINKS, OUTLINE, CONFIG) keep the existing neutral placeholder. A view that cannot be stacked twice stays unique.
5. **Directional focus** (Alt+Arrow / Cmd+Option+Arrow) works across both drawers, stacked slots (Up/Down) and the editor; no wrap; hidden skipped; unhandled when nothing is there (key not swallowed). GPUI focus follows the model focus; focus bar shows the focused slot.
6. Settings round-trip: `[gui]` read on start (invalid/stale values clamp or fall back safely, unknown view ids ignored), written on drag end/toggle/move/split; TUI saves preserve it.
7. Tests: logic tests only where the model needs gaps filled; GPUI UI tests for: toggle right drawer, move view both ways (+persistence), split/unsplit, slot divider drag clamps, directional focus matrix across drawers/slots, rail opens a view on its home side, `[gui]` restore. Existing tests keep assertions.
