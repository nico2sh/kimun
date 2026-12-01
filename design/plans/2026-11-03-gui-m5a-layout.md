# M5a — decouple the layout model (TUI only, GUI untouched)

Spec: design/adr/0050 (read it fully), design/adr/0049, CONTEXT.md terms Panel, PanelSet, Drawer, Drawer slot, Editor group, Active group, Activity rail. Prior art: tui/src/app_screen/panel_set.rs (`PanelOrder`, `PanelKind` in tui/src/components/panel.rs, `DrawerView` in tui/src/logic/nav.rs), tui/src/keys/action_shortcuts.rs. Ledger: plans/m0d/ledger.md.

## Global constraints
- NEVER run git write commands. No subagents. The user commits.
- TUI behaviour must not change at all: every existing test passes with unchanged assertions (moving tests with their code is fine). No GUI work in this milestone.
- tui/src/logic must not name UI crates (check-logic-layer.sh). No `std::fs`; CLAUDE.md rules apply.
- Gates (all 7): cargo fmt --all -- --check; cargo clippy --workspace --all-targets -- -D warnings; cargo nextest run --workspace --no-fail-fast; RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace; cargo check --profile bench --workspace --all-targets; python3 .github/scripts/check-host-fs.py; bash .github/scripts/check-logic-layer.sh.
- Reports go to plans/m5a/task-N-report.md.

## Task 1 — the layout model in the Logic layer (tui/src/logic/layout.rs or layout/)
Generalise `PanelOrder`/`PanelKind` into a toolkit-free model per ADR-0050 §2-§5, test-driven:
- A recursive node type (leaf, or split with an axis and weights) used for drawer slots and editor groups. Public API via methods, not pub fields.
- Panels: Rail, Drawer(Left|Right) (or equivalent), Editor. Order rail → left drawer → editor → right drawer. Right drawer hidden+empty by default so the default is exactly today's PanelOrder (rail visible, drawer visible, editor visible+focused, rail/editor never hideable, hide moves focus to nearest visible).
- Per drawer: ordered drawer slots (max 2 enforced by the model; type allows more), each holding a drawer view id; a view lives in exactly one slot of one drawer (placing a visible view elsewhere MOVES it); focused slot per drawer; split ratio; visibility; width as abstract units with clamping that takes the front end's minimums (drawer min / editor min) so TUI maps columns and the GUI pixels. Drawer view identity: an id type that wraps/derives from the existing `DrawerView` without a closed-enum assumption in the layout code (generic over an id type is fine).
- Editor area: a node tree of editor groups; exactly one group today; `active_group`. API for the future split exists in the model but nothing needs to expose splitting yet beyond tests.
- Focus: current focused region = (panel, slot/group). `focus_dir(Dir::{Left,Right,Up,Down})` geometric over the visible regions using abstract unit rectangles derived from the tree + weights + panel order (NOT terminal cells): no wrap at edges (returns unchanged/None), hidden panels skipped, Up/Down only between stacked slots/groups, otherwise a "not handled" result so callers don't swallow the key. Keep the existing wrapping cycle (`prev_kind`/`next_kind`) behaviour.
- Migrate the TUI: `PanelSet` uses the new model with one drawer, one slot, one group, left side only; `PanelKind` users keep working (re-export or adapt with minimal churn). Existing tests (incl. PanelOrder's) move to the logic module and keep their assertions.
- New logic tests: two-drawer ordering, move-view-not-duplicate, slot cap, right drawer hide/show with focus fallbacks, directional focus in: default layout, drawer on right, hidden drawer skipped, stacked slots up/down, edge no-wrap, unhandled up/down in a single column, stacked editor groups (model-level).
Report: design choices (id type, units, node type), files moved, API list for M5b.

## Task 2 — shared action vocabulary
`ActionShortcuts` (tui/src/keys/action_shortcuts.rs) is the action-name enum. Per ADR-0050 §6 the names are shared and only chords differ per front end. If the enum is separable from crossterm/KeyCombo/ratatui, move it (and only it) into tui/src/logic (e.g. logic/actions.rs), keep serde names/Display/ordering byte-identical so config.toml and the TUI keymap are unaffected, and re-export from keys so call sites keep working. Add the new actions the layout needs: focus left/right/up/down, move view to left/right drawer, split/unsplit drawer slot, toggle right drawer — each with NO default TUI binding (the TUI ignores them: exhaustive matches handle them as no-ops or unreachable-by-binding, and a test pins that every action is either bound by default in the TUI or listed as TUI-unbound). If the enum is entangled with UI crates, STOP and report what blocks it instead of forcing it. Existing key tests keep their assertions.
