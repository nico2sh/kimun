# C1 — one click policy for every list (GUI)

User ruling (2026-11-06): drop "click selects, click again opens". Rows OPEN on a single click, except preview lists. The mouse
cursor must say which: pointing hand on rows that open on click, default arrow on rows that only select.

## Policy
- **Open on single click** (select first, then activate exactly as Enter does): FILES (notes, folders, `..`, `Create:`/attachments
  as Enter does), FIND, LINKS, TAGS, OUTLINE, SEM (all via shared `DrawerList`), the Ctrl+O finder, the wikilink (Links) picker,
  the command palette, the pinned dialog, the saved-searches dialog (all via `NotePicker`/their own `click_row`).
- **Click selects, double-click opens the NOTE** (selection drives a preview/reader): the Ctrl+K search browser
  (`PickerKind::Search`) and the Ask Sources view. Sources double-click today cycles the reader — change it to open the source's
  note (`SourcesEvent::OpenNote` path / `open_source_note`); Enter keeps cycling the reader, `o` and the row menu keep opening.
  The browser's double-click keeps opening (drop the "must already be selected" quirk: a double-click opens whatever row it hit).
- Unchanged: Thread turn list (a click selects a turn), citations, right-click menus, every key binding, buttons, drag.
- Right-click must not activate (menus only). A click on a row's trailing control (if any) keeps its own action.

## Build
1. One shared type, e.g. `ClickPolicy { Open, Select }` (next to `DrawerList`/`row_frame`, files.rs or drawer_list.rs; pick one
   home). `DrawerList::new` takes/has a policy (default Open); `Sources` sets Select. Replace the three hand-written `click_row`
   bodies (drawer_list.rs, files.rs incl. `last_click`/`last_click_activated`, picker.rs; pinned.rs; saved_searches.rs; palette if
   separate) with the policy. Remove state that only existed for click-click (`last_click*`) when unused. Behaviour: Open = set
   selection, then activate; Select = set selection, activate only when `click_count() >= 2`.
2. **Cursor.** Rows with `ClickPolicy::Open` get `.cursor_pointer()`; Select rows get none (default) — but a Select row's
   double-click is discoverable only by the manual, so no pointer there. Apply in the shared `row_frame`/`lane_row` or at each
   caller via the policy so no list is missed (including OUTLINE which uses `row_frame` directly, and picker rows, pinned rows,
   saved-search rows, palette rows). Verify the GPUI API (`cursor_pointer`/`cursor(CursorStyle::PointingHand)`) by grep in
   gpui-pre-0.3.11; the citation links in ask.rs already use a pointing hand — reuse that way. Disabled rows (palette blocked rows,
   missing pinned notes, `Create:` while busy, loading) must NOT show a pointer and must not activate on click (keep what Enter does).
3. Check Enter/double-click paths still work and `activate` is not called twice (a double-click is two clicks: with Open the first
   click already activated and may have switched the view/closed the dialog — the second click must not re-activate the next
   thing under the pointer; verify per list, e.g. FILES entering a folder then the second click landing on a different row).
   Add a guard if needed (e.g. ignore `click_count() > 1` under Open).
4. Update docs: module headers and the user-facing mentions ("a double-click opens", "click-click") in files.rs, find.rs, links.rs,
   picker.rs, pinned.rs, saved_searches.rs, ask_sources.rs, drawer_list.rs, search.rs; the gui help/cheatsheet text if it mentions
   clicks (grep "double-click", "double click", "click-click").
5. Tests: change existing click tests to the policy (do not delete coverage): per list kind — a single click opens (FILES note and
   folder, FIND, LINKS, TAGS runs the query, OUTLINE jumps, SEM opens, finder, links picker, palette runs/blocked row inert,
   pinned opens/missing row inert, saved searches runs); Sources and Ctrl+K browser: single click selects only (reader/preview
   follows), double-click opens the note; right-click never activates; a double-click on an Open list does not double-activate.
   Cursor: test the cursor style if the kit's test support can read it (grep `test_support`/`cursor` helpers); if not, add a tiny
   unit test that the policy → style mapping function returns pointer for Open and none for Select, and say so.

## Rules
GUI only reads files; no hardcoded `.md` or `/`; `tui/src/logic` must not name UI crates. Reuse R1 helpers. Never invent a
GPUI/kit API (grep ~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/; read
`.agents/skills/gpui-kit/SKILL.md` + `references/coding-guides.md`). NEVER run git write commands. No subagent spawning. Don't
delete in /tmp or example/. Build on the uncommitted tree; do not revert it. Keep skills-lock.json out. No new user text.

## Gates (all 7; read exit codes yourself)
fmt, clippy -D warnings, nextest workspace (known: extraction_snapshot; flaky a_taken_name_cannot_be_confirmed /
a_created_note_refreshes_the_listing), rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh.

## Report
plans/m7/task-c1-report.md: files, per-list table (before → after), removed state, cursor mechanism, tests changed/added with why,
any list that did not fit the policy, manual checklist (each list: single click opens; hand cursor on hover; Sources/Ctrl+K:
click selects + preview, double-click opens; right-click menus unchanged; blocked/missing rows inert and no hand).
