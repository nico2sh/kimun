# S1b — Hover "Expand" button on each Sources row while the reader is Collapsed (GUI)

Follow-up to S1 (design/plans/2026-11-06-gui-s1-reader-header-action.md, report plans/m7/task-s1-report.md). User ruling (2026-11-06):
the Collapsed-state strip under the list (Expand → at the bottom) is not discoverable enough. Instead each row shows an
`Expand` button on hover while the reader is fully Collapsed.

## Behaviour
- Reader Collapsed + a source row hovered: the row shows a small `Expand` action at its right end (before/after the `NN%`
  score, pick whichever keeps the score readable; the action replaces nothing). Not hovered: invisible, takes no layout shift
  (reserve its width, or overlay it, so rows do not jump on hover).
- Click on it: select that row, then grow the reader to Context (same as Right: `SourcesView::grow` path). The row's own click
  (select) must not also fire twice; the action click must not be treated as a row double-click open.
  After: list has keyboard focus.
- Only while Collapsed. In Context/Full no hover button (the S1 header action is there). A keyboard-selected, non-hovered row
  shows no button (hover only).
- REMOVE the S1 Collapsed bottom strip (header alone under the list). Collapsed again = just the list. Header stays for
  Context/Full as in S1. Update the module doc in ask_sources.rs back accordingly.
- Look: same as the S1 action (`theme::secondary` resting, foreground on hover, `cursor_pointer`, `Role::Button`, Tooltip
  "Expand the reader"), `text_xs`, no underline/fancy glyph, label `Expand` (key hint `→` optional; keep consistent with S1).
- Right-click on it: nothing (row context menu may still open as it does today on the row; do not let the button activate).
- Keys unchanged. Double-click row still opens the note.

## Build
`SourceRow::render_row(&self, selected, theme)` has no `cx`, so it cannot own a click handler. Put the mechanism in the shared
list, not a Sources-only hack:
- `DrawerRow`: add a defaulted method describing an optional hover action, e.g. `fn hover_action(&self) -> Option<RowAction>`
  (`RowAction { id_prefix/label, tooltip }`), default `None`. Sources implements it.
- `DrawerList`: a setter (e.g. `set_row_actions_enabled(bool, cx)`, default false) so the owner turns it on/off. When enabled
  and the row offers one, `DrawerList::render_row` appends the button inside the row with GPUI group hover
  (`.group(name)` on the row, `.group_hover(name, ..)` / opacity on the button; grep ~/.cargo/registry/src/*/gpui-pre-0.3.11/
  src/elements/div.rs for the exact API, do not invent). The button's `on_click` selects `pos` and emits a new
  `DrawerListEvent::RowAction(R)`; it stops propagation so the row's `click_row` does not run.
  Other lists are untouched (default None/false); check every `match` on `DrawerListEvent` compiles (add arms that ignore it).
- `SourcesView`: enable it exactly when `model.is_collapsed()` (update in the same places the model changes: grow, shrink,
  cycle, relist/reset/refresh, open_reader; simplest is to set it from `sync_preview`/render path once per change, not in a
  per-frame update that notifies the list). On `RowAction`: `grow` + `focus_list`.
- Stable element ids for tests: a `pub(crate)` const/fn next to `source_row_id`, e.g. `source_row_expand_id(rank)`.

## Tests (`ask_sources_tests.rs`; keep S1 header tests, adjust the Collapsed ones)
- Collapsed: no bottom strip/header drawn (`READER_HEADER_ID` absent) — update the S1 assertions that expect it.
- Collapsed: the row's expand button exists; clicking it selects THAT row (click on a non-selected row's button) and the reader
  goes to Context (reader_state), list focused, the header now present with `Collapse`... (Context label is `Expand` for →Full;
  assert whatever S1 does), and the row click did not also run (no double activate/open).
- Context/Full: no row expand buttons.
- Back to Collapsed (Left/Esc): the buttons return.
- Hover visibility: if the test support cannot simulate group hover, assert the button element exists + test the enabling flag,
  and say so in the report.
- DrawerList unit-level: another list (e.g. FILES/FIND) never renders a row action.

## Rules
GUI only reads files; no hardcoded `.md` or `/`; `tui/src/logic` must not name UI crates. Colours only through `Theme` roles.
Never invent a GPUI API: grep ~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/; read
`.agents/skills/gpui-kit/SKILL.md` + `references/coding-guides.md` + design guides (skill gpui-kit-design-guides).
NEVER run git write commands. No subagent spawning. Don't delete in /tmp or example/. Build on the uncommitted tree; do not
revert it. Keep skills-lock.json, config.toml, example/personal/ask/ untouched.

## Gates (all 7; separate Bash calls; read exit codes yourself)
fmt, clippy -D warnings, nextest workspace (known: extraction_snapshot; flaky a_taken_name_cannot_be_confirmed /
a_created_note_refreshes_the_listing), rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh.

## Report
plans/m7/task-s1b-report.md: files, mechanism (trait method, list setter, event), what was removed from S1, tests, manual
checklist (hover shows Expand on each row only while Collapsed; no layout jump; click expands that row's reader and focuses list;
no bottom strip; Context/Full show header only; other lists unchanged; light/dark).
