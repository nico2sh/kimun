# M8 — Onboarding, runtime workspace change, workspace switcher (GUI)

## Scope finding (what "Start/Browse/Onboarding" really means for the GUI)
- **Start**: done. GUI `startup.rs` + `Workspace` (M5b-2 G1) already index and restore the session. Only its empty state
  ("onboarding is M8", `Start::NoWorkspace`) changes: it gets an entry into onboarding.
- **Browse**: the TUI screen is a directory sidebar; the GUI's FILES drawer already is that. Nothing to build.
- **Onboarding** (TUI `app_screen/onboarding.rs`, 7 steps: Welcome, Workspace, NerdFonts, Theme, Backend, Updates, Summary;
  staged `Draft`, committed on Summary/Enter via `finish()`, Esc discards; first-run vs re-run; live theme preview).
  ALL its logic lives inside the TUI screen (≈1700 lines): `Draft`, `dirty`, `suggest_name`, `nvim_on_path`, `finish()`
  (create dir via `kimun_core::system`, rollback, `add_workspace`, settings, `save_to_disk`). No `logic/` seam yet.
- **Workspace switcher** (TUI `ActiveDialog::WorkspaceSwitcher`, `SwitchWorkspace`, leader `v s`; inventory deferred it to M8/M9):
  list of configured workspaces, Enter switches (`WorkspaceSwitched` → persist `current_workspace`, reopen vault).
- **Missing GUI capability both need**: the `Workspace` is built once in `main` with a vault. There is no way to change
  vault at runtime (flush note, reset panels/drawers/ask/rag, re-index, restore). Also the GUI today never writes the config
  except its `[gui]` table (`LayoutStore`).

## Slices (each: plan → opus agent → my 7 gates → report → your manual gate)
**M8a — logic seam (TUI refactor, no behaviour change).** `tui/src/logic/onboarding.rs` (no UI crates, no `crate::{components,
app,app_screen}`): `OnbStep`+order/next/prev, `Draft`, `OnboardingModel` (first_run, draft, themes/index, backend choices +
`nvim_available`, `dirty`, can-advance rule "choose a directory first"), `suggest_name`, `nvim_on_path` (async/blocking-off-thread
safe), and `commit(settings, draft) -> Result<Committed, String>` = today's `finish()` minus the flash/step side effects
(create dir via core, rollback on failure, `add_workspace`, theme/fonts/backend/update_check, `save_to_disk`). TUI screen
delegates; its existing tests stay green and move to `logic` where they test logic. FS in `commit` stays through
`kimun_core::system`; callers run it off the UI thread.

**M8b — GUI runtime vault change.** `Workspace::reopen(VaultOpen, …)` (and `Start` re-decide): flush/close the open note
(refuse on dirty failure as today's flush-before-open), clear editor/drawers/ask/rag/sem/pinned state, swap the vault, restart
`index_and_restore`, update window title (`APP_NAME` + workspace name). Settings-write seam in the GUI for the non-`[gui]`
config (see Decision 1). Tests: switch between two temp vaults keeps no state of the first; dirty note flushed first.

**M8c — GUI onboarding.** Full-window setup assistant (not a dialog over the editor), entered when `Start::NoWorkspace`
(replace the empty state text with the assistant) and from leader `OpenOnboarding` / palette (route.rs `NOT_YET`). Six steps +
Summary with Back/Next, step dots, Esc = quit confirm (first run) / discard confirm (dirty re-run). Workspace step: name field +
directory chooser (async directory listing through core, "New folder…", default suggestion). Theme step previews live
(`apply_to_kit` theme swap, restored on discard). Backend step shows nvim disabled with the TUI's text. Finish → `commit` off the
UI thread → M8b reopen. Welcome: static wordmark; the ü bounce is optional polish (M10).
Manual gate: fresh config → assistant shows, finish lands in an empty vault editor; re-run changes theme only, workspace untouched.

**M8d — workspace switcher.** Kit dialog listing workspaces (current marked), Enter/click switches: persist
`current_workspace`, M8b reopen. Bind `SwitchWorkspace` (TUI default F5, leader `v s`), title/status workspace-name click if
trivial. Unbound/disabled with fewer than two workspaces, as the TUI.

## Decisions needed before dispatch (recommendation first)
1. **Config writes from the GUI.** Rec: widen the rule to "never write through the read-only copy; any write loads the TUI's
   migrated config fresh, mutates, saves" (the `LayoutStore` approach), one GUI settings-write seam used by onboarding,
   switcher and later M9 Preferences. Alternative: onboarding/switcher cannot persist (not viable).
2. **Onboarding surface.** Rec: full-window assistant swapped in for the workspace (matches the TUI, no stacked modals).
   Alternative: kit Dialog over the empty state (cramped for a directory chooser).
3. **Workspace switcher in M8** (rec: yes, it shares M8b) vs leave for M9.
4. **Directory chooser.** Rec: in-assistant async tree/list browser using a core listing call (needs a core API if none fits;
   FS stays in core). Alternative: OS-native folder dialog (new dependency, platform risk).

## Rules (every brief)
NEVER run git write commands. GUI only reads files; all FS mutation in core / `kimun_core::system`; never hardcode `.md` or `/`;
`tui/src/logic` must not name UI crates or `crate::{components,app,app_screen}`; every file read async and off the UI thread.
Read `.agents/skills/gpui-kit/SKILL.md`, `references/coding-guides.md`, design guides. Never invent a GPUI API (grep
~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/). No subagent spawning. Don't delete in /tmp or
example/. New kit widget → colour roles in `gui/src/theme.rs apply_to_kit` + test. Gates: the 7 (fmt, clippy -D warnings,
nextest, rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh). Report to plans/m8/task-<slice>-report.md.
