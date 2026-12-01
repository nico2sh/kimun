# R1 — GUI reuse refactor (behaviour-preserving, one bug fix)

Source: /code-review of gui/src (2026-11-05), focus: reuse, redundancy, shared components. The findings were NOT verified by
the reviewer (diff read only, nothing built). VERIFY EACH claim in the code before changing it; if a claim is wrong or the
duplicates differ for a reason, leave it and say so in the report. Goal: later dialogs (G9/G10) reuse these helpers instead of
copying. No user-visible change except item 1.

Steps, in this order (run `cargo clippy --workspace --all-targets -- -D warnings` and the gui tests after each step; fix before moving on):

1. **Bug — pinned wheel** (gui/src/workspace/pinned.rs ~347): replace the hand-rolled wheel→row conversion with the shared
   `ScrollAccumulator` / `pointer_scroll` (gui/src/input.rs ~244-300) or lift a small shared "wheel → row steps" helper that
   both use. Horizontal wheel (Lines y == 0) must not move the selection; a new gesture/direction change must not carry a
   stale remainder. Add a failing-first test.
2. **Modal state reset** (modal.rs `close_modal` ~115, `file_op_closes_modals` ~166, file_ops.rs landing ~501): one
   `reset_modal_state()` (or equivalent) as the single list of per-modal `Option<…Open>` fields; callers differ only in what
   they must keep (document). Replace the `query_help || sort_stacked() || modal == SavedSearches` stacking condition with
   a per-`ModalKind` stack notion if it stays simple; otherwise leave and say why. Reconcile the differences (e.g.
   `file_dialog` missing from `file_op_closes_modals`) — if reconciling changes behaviour, keep the safer (clear) side and
   report it.
3. **show_modal helper**: one `Workspace::show_modal(...)` for the repeated open_dialog boilerplate (cancel leader, theme,
   width = rem_size × rems, focus-once, title/width/close_button(false)/on_ok/on_cancel/child, notify, set `self.modal`).
   Convert pinned, sort, saved_searches, palette, picker, create, file_ops, properties where the shapes truly match; skip
   (and list) the ones that don't. Preserve each dialog's `on_cancel`/`on_close` semantics.
4. **Toggle by chord**: `ModalKind::chord() -> Option<ActionShortcuts>` + one `toggle_modal(kind, open_fn)`; fold
   `toggle_palette/finder/saved_searches/search/quick_note` and the (kind, action) table in `intercept_modal_key` onto it.
   Keep the finder/quick-note busy guards as an explicit `can_open` condition.
5. **Shared helpers**: (a) `Workspace::vault()` → `pub(crate)` in workspace.rs, plus `vault_or_flash(cx)` where the else-branch
   flashes NO_WORKSPACE; replace the ~12 inline `self.notes.as_ref().map(|h| h.session.vault().clone())` sites;
   (b) `confirm_delete(window, cx, title, description, on_ok)` in file_dialogs.rs for the three Delete AlertDialogs
   (saved_searches, properties, file_ops) — keep each on_ok's return value as today unless it is clearly accidental;
   (c) `async fn joined(handle) -> Result<T, String>` next to `with_window`, replace both hand-written forms (check the error
   text stays the same where tests assert it); (d) `open_chosen(.., emphasis)` used by `search_open` (search.rs ~923) and
   picker `open_chosen`.
6. **Row component**: `lane_row(id, label, selected, lane: AnyElement, lines, t)` over `row_frame` and one `NOTE_ROW_REMS`;
   convert `entry_row` (files.rs), `LinkEntry` (links.rs), `QueryHit` (find.rs), `SearchItem` (saved_searches.rs),
   pinned `render_row`; a shared `display_title(title, filename)` for the untitled-note rule (logic or gui util, no core
   change). Pixel layout should stay the same; if a list intentionally differs, keep its variation as a parameter.
7. **Pinned on the shared list stack**: back the pinned dialog with `ListCore<PinnedRow>` (or `DrawerList`) so selection,
   clamping, generation guard and click-select/open are the shared code; keep only reorder/unpin writes, `persist_pending`,
   missing-row handling and key map in pinned.rs. If `ListCore` cannot express cursor-follows-moved-row cleanly, extend
   `ListCore` (logic::list) rather than special-casing, and report it. Keep existing pinned tests passing, unedited if possible.
8. **file_dialog**: gate `Workspace::file_dialog` behind `#[cfg(test)]` like `SaveSearchOpen.dialog` etc. (or drop it if
   tests can find the view otherwise).

## Rules
Behaviour-preserving: existing gui + logic tests stay green; edit a test only when it asserts the exact old duplicated
structure, and say why. Never invent a GPUI/kit API (grep ~/.cargo/registry/src/gpui-pre-0.3.11/, gpui-kit-0.9.0/,
gpui-component-0.9.0/; read `.agents/skills/gpui-kit/SKILL.md` + `references/coding-guides.md` + design guides). If a kit
widget is added, map colour roles in gui/src/theme.rs apply_to_kit and extend its test. GUI only reads files; no hardcoded
`.md` or `/`; `tui/src/logic` must not name UI crates. NEVER run git write commands. No subagent spawning. Don't delete in
/tmp or example/. Prefer fewer, well-named helpers over a framework: no new abstraction used by only one caller.

## Gates (all 7, report results)
fmt, clippy -D warnings, nextest workspace (known: extraction_snapshot; flaky a_taken_name_cannot_be_confirmed /
a_created_note_refreshes_the_listing), rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh. Run clippy
yourself and read the exit code — do not report clean from a truncated tail.

## Report
plans/m7/task-r1-report.md: per item: verified yes/no, what changed (files, helper signatures), what was skipped and why,
lines removed/added, tests added, behaviour changes (item 1 + any reconciliations), how G9/G10 should use the helpers.
