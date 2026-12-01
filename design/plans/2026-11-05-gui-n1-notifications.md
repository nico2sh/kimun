# N1 — Flash → kit Notification toasts (GUI), footer flash removed

User rulings (2026-11-05): replace the footer flash with the kit's notification toast; placement bottom-right; remove the
footer flash entirely; all current flashes become toasts (pruning redundant ones is a later pass).

Kit API (verify by reading ~/.cargo/registry/src/*/gpui-component-0.9.0/src/notification.rs, window_ext.rs, root.rs and the
gpui-kit re-exports; never invent): `WindowExt::push_notification(note, cx)`, `Notification::{info,success,warning,error}`,
`.title`, `.id::<T>()` / `.id1::<T>(key)` (same id replaces), `.placement(Anchor)`, `.autohide(bool)`, `.on_click`,
`.action`. `Root` renders the layer (the GUI window already uses `Root`). Design guide: .agents/skills/gpui-kit-design-guides
(notification padding/shadow, copy rules: say what happened + recovery action; no "Saved successfully" when state is visible).

## Build
1. `Workspace::flash(text)` → Info toast, `flash_error(text)` → Error toast, both bottom-right (`Anchor::BottomRight`),
   autohide (kit default duration unless it is far from the old `status_row::FLASH_DURATION`; if the kit lets us set a
   duration, use the old one; otherwise accept the kit's and say so). Keep the 78 call sites unchanged (signature may gain
   no argument: `show_flash` must get a window through the existing `with_window` / `window_handle` mechanism — find out how
   other non-window paths (tasks, AppMessage::FlashMessage handlers) reach a `Window` and reuse it).
2. De-dup: stable id per message text (`id1::<FlashId>(text hash/SharedString)`) so a repeated flash replaces rather than
   stacks. An error flash is not displaced by a later info flash (old rule: `flash` returns early while an error flash is
   showing — decide whether that rule still makes sense with toasts; with stacked toasts it does not, so drop it and say so).
3. Before `Root` exists (startup) or when the window is gone: queue the messages and flush once a Root is available, or if
   that is not simple, log with `tracing::warn!` and drop; pick the simpler, report which.
4. Remove the footer flash: `status_row.rs` loses `flash`, `flash_error`, `FLASH_ID`, `FLASH_DURATION`, the flash
   rendering and the "path then flash shrink" narrow-window rule (keep the path/Unsaved/Saved/counts layout intact);
   `Workspace.flash_expiry` and `show_flash`'s timer go. Update module docs.
5. Theme: map the kit notification colour roles (info/success/warning/danger, any border/shadow tokens it reads) in
   gui/src/theme.rs `apply_to_kit` from the kimün theme (TUI semantics: caution yellow exists as `theme.caution()`; success/
   info/error from the theme's existing colours); extend the `apply_to_kit` test to assert them. Check light and dark are
   readable (contrast).
6. Tests: the many tests that read `status.flash` must keep asserting the same messages. Do NOT weaken them: add a
   test-only recorder (e.g. `#[cfg(test)] Workspace::flashes: Vec<(SharedString, bool)>` appended in `show_flash`) and a
   `last_flash()` / `flashed(text)` test helper, then mechanically switch the assertions. Plus new tests: info vs error
   mapping, repeat replaces (same id → one toast), placement bottom-right, queue/flush or drop-before-Root behaviour, and the
   status row no longer renders flash text.
7. Do not change any message wording. Do not touch logic/tui flash code (`AppMessage::FlashMessage` stays; the GUI handler
   calls `flash`).

## Rules
GUI only reads files; no hardcoded `.md` or `/`; `tui/src/logic` must not name UI crates. NEVER run git write commands. No
subagent spawning. Never invent a GPUI/kit API; read `.agents/skills/gpui-kit/SKILL.md` + `references/coding-guides.md` + design
guides first. Don't delete in /tmp or example/. Note: R1 (reuse refactor) is uncommitted in the tree — build on it (use
`vault_or_flash`, `show_modal`, `joined` etc. as they are), do not revert it.

## Gates (all 7, report results)
fmt, clippy -D warnings, nextest workspace (known: extraction_snapshot; flaky a_taken_name_cannot_be_confirmed /
a_created_note_refreshes_the_listing), rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh. Read exit codes
yourself; never claim clean from a truncated tail.

## Report
plans/m7/task-n1-report.md: files table, decisions (duration, error-priority rule, pre-Root handling, test recorder), caveats,
manual checklist (~8 steps: trigger an info flash e.g. save, an error flash e.g. open a missing pinned note, repeat the same flash
quickly, several different flashes stacking, dialog open while toast shows, narrow window, light/dark, footer shows no flash).
