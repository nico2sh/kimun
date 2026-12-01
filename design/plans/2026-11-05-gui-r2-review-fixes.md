# R2 — fixes from the final /code-review of R1 + N1 (uncommitted tree)

Review items, VERIFY each claim in code first (reviewer did not run tests); fix what is real, report what is not.

## Fix
1. **Discard-warning timer vs toast** (note.rs ~154, workspace.rs ~2108 `TOAST_AUTOHIDE`): the "close again to discard" window is
   timed by a constant mirroring the kit's private toast autohide; toast hover-pause, X-close, or a dropped toast (no Root)
   desync the two. Give the guard its own named window (`DISCARD_WINDOW`, independent of the kit; same 5 s is fine), delete the
   `TOAST_AUTOHIDE` mirror and re-point tests to `DISCARD_WINDOW`. The warning toast text should stay accurate if the window
   expires first (acceptable) — say in the report what the user sees at the edges.
2. **Toast stack unbounded** (workspace.rs ~852): distinct error texts stack forever (e.g. autosave failing every tick with a
   varying text). Bound it: keep at most N (suggest 4) GUI-pushed flash toasts; when a new one would exceed N, remove the oldest
   via the kit's remove API (`remove_notification1`/`clear_notifications` — verify what exists; track the ids you pushed in a
   small VecDeque). Same-text still replaces (no growth). Test: push N+2 distinct → only N live.
3. **Toast accessibility** (status_row.rs lost `Role::Status`/aria_label): check what role/label the kit Notification exposes
   (read notification.rs render). If it exposes none, add the closest thing the kit allows (aria label on the content/
   container via the kit API) — never invent an API; if impossible, report it as a kit gap and propose nothing risky.
4. **file_op_finished scope** (file_ops.rs ~504): `reset_modal_state()` now also drops `note_status`, `quick_note`, etc. If a
   quick-note or note task can be in flight when a file op lands, its result would have nowhere to report. Verify; if real,
   keep in-flight handles/status (reset only UI state the closed dialogs own) and add a test (file op lands while a quick note is
   pending → quick-note result still reports). If not reachable (every path that starts it is modal-exclusive), add a comment
   saying why and a test of that invariant if cheap.
5. **search_open focus** (search.rs ~924): old code called `focus_panel(Editor)` before the note check; `open_chosen` focuses
   the editor only for notes. Verify whether the search source can return non-notes (read the source). If it can, restore the
   old focus for that case; if it cannot, add a debug_assert/comment at the call.
6. **Leftover duplication**: `tags.rs` and `outline.rs` use `row_frame` directly with the same icon lane as `lane_row` →
   convert (keep their 1-line row height as parameter). Move `joined` out of modal.rs into a neutral module (`gui/src/tasks.rs`
   or next to `with_window`); update imports. `open_query_help` (search.rs): convert to `show_modal` if `show_modal` can take a
   `close_button: bool` (or a small `ModalChrome` option) without turning into a framework; else leave and say why. Replace
   the `Option<ModalKind>` "None = stacked" with a tiny enum (`Slot::Own(kind) | Slot::Stacked`) if it is a mechanical change.

## Defer (report only, no change)
- `stacks()`/`chord()` tables (hand-maintained): leave as is, list the places a new modal must touch.
- `#[cfg(test)]` mirrors on Workspace (`flashes`, `file_dialog`): leave; they are small and documented.

## Rules
Behaviour-preserving except where an item says otherwise. Never invent a GPUI/kit API (grep ~/.cargo/registry/src/*/
gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/; read `.agents/skills/gpui-kit/SKILL.md`, `references/coding-guides.md`,
design guides). NEVER run git write commands. No subagent spawning. Don't delete in /tmp or example/. GUI only reads files; no
hardcoded `.md` or `/`. Build on the uncommitted R1/N1 tree; do not revert it. Add a test for every real fix (failing first
where possible).

## Gates (all 7, report results; read exit codes yourself, never claim clean from a truncated tail)
fmt, clippy -D warnings, nextest workspace (known: extraction_snapshot; flaky a_taken_name_cannot_be_confirmed /
a_created_note_refreshes_the_listing), rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh.

## Report
plans/m7/task-r2-report.md: per item verified yes/no, change, tests, what the user sees at edges; deferred list.
