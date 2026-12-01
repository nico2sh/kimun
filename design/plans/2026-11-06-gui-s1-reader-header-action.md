# S1 — Source reader header with Expand/Collapse action (GUI)

Problem: in Ask Sources a click selects a row and the reader opens under the list (Context). Growing it to Full (Right) is
undiscoverable. User ruling (2026-11-06): add a clickable header on the reader. Not auto-expand, not a passive tip.

## Behaviour (`gui/src/workspace/ask_sources.rs`, `SourcesView::render`)
- When the reader pane is shown (model not Collapsed), a one-row header sits ABOVE the reader, inside the pane (above the
  `border_t_1` divider's content, below it visually: border, then header, then reader). Header, left to right:
  - left: the selected source's note title or path, truncated with ellipsis, muted foreground. Use the same display text the
    row/reader already uses for that source (heading/path helpers in this file); no new formatting rules, no hardcoded `.md`/`/`.
  - right: the action. Context state → label `Expand` + key hint `→` ; Full state → `Collapse` + `←`.
- Clicking the action = exactly what Right does in Context (`grow`) / what Left does in Full (`shrink`). Same code path, no
  copy. Focus: after a click the Sources list keeps/gets the keyboard (`focus_list`) so arrows keep working and the hint is true.
- Action looks like the other clickable text in the GUI status row (`status_row.rs`: `.role(Role::Button)`, `.cursor_pointer()`,
  `.hover(text_color foreground)`, optional `Tooltip`). No underlines, no fancy glyphs; the `→`/`←` hint is plain text in a
  muted colour. Header height is fixed (one line, `flex_none`), so Full mode's layout (`h_0` list, reader `flex_1`) is unchanged.
- Right-click on the action does nothing. Header absent when Collapsed or when there is no selected source.
- All keys unchanged (Right/Left/Space/Enter/Esc/`o`). Double-click on row still opens the note.

## Rules
GUI only reads files; no hardcoded `.md` or `/`; `tui/src/logic` must not name UI crates. Never invent a GPUI/kit API: grep
~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/; read `.agents/skills/gpui-kit/SKILL.md` +
`references/coding-guides.md` + the design guides (skill gpui-kit-design-guides). Colours only through `Theme` roles
(gui/src/theme.rs); a new kit widget would need its roles mapped in `apply_to_kit` + test (avoid: plain div is enough).
NEVER run git write commands. No subagent spawning. Don't delete in /tmp or example/. Build on the uncommitted tree; do not
revert it. Keep skills-lock.json, config.toml, example/personal/ask/ untouched.

## Tests (`ask_sources_tests.rs`, extend; keep existing coverage)
- header absent Collapsed; present in Context with `Expand`; clicking it → model Full and label `Collapse`; clicking again →
  Context. Use the existing test helpers/`test_support` ids (give header and action stable element ids, `pub(crate)` consts next
  to READER_ID).
- click does not change the selection and leaves list focus.
- header absent with no sources.
- If a click cannot be simulated with the kit's test support, test through the same handler fn and say so.

## Docs
Update `ask_sources.rs` module header (reader paragraph) to mention the header action. No docs/ change (internal GUI).

## Gates (all 7; read exit codes yourself, separate Bash calls)
fmt, clippy -D warnings, nextest workspace (known: extraction_snapshot; flaky a_taken_name_cannot_be_confirmed /
a_created_note_refreshes_the_listing), rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh.

## Report
plans/m7/task-s1-report.md: files, mechanism, tests added, manual checklist (header appears on click; Expand click grows to Full
and label flips; Collapse click shrinks; keys still work after a click; hover hand + colour; light/dark; long path truncates;
narrow drawer).
