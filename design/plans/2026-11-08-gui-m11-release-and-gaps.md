# M11 — Autocomplete, release readiness and the remaining gaps (GUI)

Draft. M8–M10 are built and gated (see memory `gui-m10-state`). The original roadmap ended at M10; this plan collects what is
missing for a releasable desktop app. Each slice follows the usual loop: brief → opus agent → my 7 gates → report → your manual gate.
Order proposed at the end; every slice needs a go. Decisions are at the bottom, recommendation first.

## What exists (survey; each slice re-verifies before building)
- **TUI autocomplete** lives in `tui/src/components/autocomplete/{mod,trigger,state,controller,host,popup}.rs` plus
  `text_editor/autocomplete_glue.rs` and `search_list/host.rs`. Triggers (`TriggerKind`): **Wikilink** (`[[` → note names via core
  suggestion query), **Hashtag** (`#` → tags, with the "header at line start" rule), **LinkFilter** (`<`, `>`, `=` operators in link
  filters), **SavedSearch** (a leading `?` in a query input → saved-search names, accept expands to the stored query). Detection
  (`detect_trigger`, uses `kimun_core::note::scan` exclusion zones: code, links, frontmatter) and the controller/state are
  ratatui-light; the popup renders with ratatui.
- **GUI:** no autocomplete anywhere except the sort dialog's property-key suggestions (`KeySuggestions`, M7). The editor, FIND, the
  Ctrl+K search browser, saved-search inputs and the FILES filter have none. `note.rs` mentions "stale completions" only for
  note-open races.
- **Not built in either app** ("Coming soon"): templates, local graph, git sync/log/diff, editor splits, toggle todo, preview and
  export. **GUI-only gaps:** leader `g s` git status (the desktop app shows no git state), the server's own update notice.
- **Release side:** no GUI docs page in `docs/`; no `.desktop`/`.icns`/exe-resource packaging; desktop binary not published
  (`DESKTOP_BINARY_PUBLISHED = false`, the user is holding it); the title bar and Inter only exercised on the GPUI test platform.
- **Small debt from the review:** `Workspace::switcher` is write-only in production; the looping wordmark redraws the window
  continuously on Welcome.

## Slices

### M11a — Autocomplete logic seam (TUI refactor, no behaviour change)
Make the autocomplete rules toolkit-free so the GUI can use them (pattern of M8a/M9a, enforced by `check-logic-layer.sh`):
- Move to `tui/src/logic/autocomplete/` (no UI crates, no `crate::{components,app,app_screen}`): `TriggerKind`, `TriggerContext`,
  `TriggerOptions`, `detect_trigger[_with]`, the suggestion model (`Suggestion`, the state machine: open/close, selection, max rows,
  filtering/ordering), `AcceptAction` (the text edit an accept performs: replace range, trailing text such as `]]`, cursor
  placement), the debounce/query rules and the core query calls (wikilink names, tags, saved searches, link-filter values) as
  async fns taking a `&NoteVault` (or the narrow trait the core already offers).
- The TUI components keep rendering, key routing and the redraw callback, delegating to the seam; the TUI popup output and every
  existing test stay identical.
- Tests move with the logic (trigger detection table, exclusion zones, accept actions, state transitions); add property-style
  tests for `detect_trigger` over cursor positions in code spans, links, frontmatter and headings.
- Survey first: what in `controller.rs`/`state.rs` still names ratatui or tokio-spawn details; report the split.

### M11b — GUI autocomplete in the editor (wikilink + hashtag)
- Popup anchored at the caret (editor element knows caret bounds: `editor_element.rs`), kit-styled list (the `DrawerList`/picker row
  style, theme roles, light/dark), max rows, scrolls, shows the typed prefix highlighted, empty state hidden (no popup when no
  match).
- Triggers `[[` and `#` with the TUI rules (exclusion zones, header-at-line-start rule, vim insert mode only when typing, never in
  Normal mode). Keys while open: Up/Down move, Enter/Tab accept, Esc closes the popup only (not the editor), typing narrows,
  Backspace past the sigil closes. Mouse: click a row accepts, hover highlights, click elsewhere closes. IME composition does not
  trigger.
- Accept performs `AcceptAction` through the editor's normal edit path (undo as one step, dirty flag, autosave tick) in both plain
  and vim engines; a11y: the popup is a listbox, the editor reports expanded/active-descendant if the editor exposes a role.
- Suggestions come from core off the UI thread with the TUI's debounce; stale results dropped by a generation counter (same rule as
  note-open races); a vault change or note switch closes the popup.
- Tests: trigger/accept in plain and vim, exclusion zones, stale result dropped, popup keys, mouse, undo as one step, no popup in
  code blocks/frontmatter, closes on note switch and on theme change redraw.

### M11c — GUI autocomplete in inputs (query inputs, FIND, Ctrl+K browser, saved searches)
- The same seam in single-line inputs: hashtag `#`, LinkFilter `<`/`>`/`=`, SavedSearch `?` expansion, in the Ctrl+K browser,
  the FIND drawer, the Ask/SEM inputs where the TUI offers them (survey which inputs get which triggers in the TUI and mirror
  exactly).
- A shared popup component under the input (kit-based, reuses M11b's list), keyboard model identical to M11b, Esc closes the
  popup first and the dialog second. Reuses the existing query-syntax help (F1) untouched.
- Tests per input; dialog Esc ordering; the sort dialog's `KeySuggestions` keeps working (decide in the survey whether to move it
  onto the shared popup; do it only if trivial).

### M11d — Remaining GUI gaps (small)
- **Git status** (leader `g s`): read-only branch + dirty summary in the footer or a small dialog, only when the workspace is a git
  repo; reads off the UI thread through whatever the TUI already uses (survey `GitStatus` in the TUI; if the TUI has none, drop
  this item and say so). **Decision 3.**
- **Server update notice** (the server's own "newer version" notice the TUI shows): same toast mechanism as M10b if the server
  reports it; else drop and say so.
- **Idle redraw** of the Welcome wordmark: drive the bounce from a timer that notifies only during the spring (~600 ms of every 2.4 s)
  instead of a continuous animation frame loop. Keep the look and `reduce_motion`; the dots tests keep passing.
- **`Workspace::switcher`** write-only field removal (as done for `keyboard_help`).
- **"Coming soon" features** (templates, graph, git sync/diff, splits, toggle todo, preview/export): no code in this slice; the
  output is a one-page decision list in the report: per feature, "v1 / post-v1 / drop", with what the TUI does today. **Decision 4.**

### M11e — Docs and packaging
- **GUI docs page** in `docs/` (user-facing only): install/run, workspaces and the switcher, Preferences, keyboard (the F1 help
  and `[gui.keys]`), the `[gui]` keys (`window_decorations`, `reduce_motion`, view layout), updates (what the desktop app does
  and does not do today), title bar escape hatch, fonts (Inter embedded, OFL). Follow the docs site's structure and tone (survey
  `docs/` first); no screenshots required.
- **App identity per platform:** Linux `.desktop` entry + icon set (PNG 16–512 from `assets/logo.png`), Wayland `app_id` match
  (`kimun`); Windows exe icon resource (`.ico`) via the build script/cargo-dist metadata the repo uses; macOS `.icns` and bundle
  metadata if the repo packages a bundle. Survey `Cargo.toml`/`dist` config/CI first; add only what the existing release tooling
  can carry. Cannot be verified here beyond file generation and a lint of the desktop entry.
- **CI:** make sure the GUI crate builds and its tests run in the existing workflows on every platform CI covers (check
  `.github/workflows`; the 7 gates list must be identical to CI). Add the missing pieces only.

### M11f — Desktop binary and installer (held)
Not scheduled: the user is holding the desktop binary. When resumed: publish a `kimun-gui-<v>-<platform>` asset in releases,
teach `update::platform` its name, flip `DESKTOP_BINARY_PUBLISHED`, run the fake-provider matrix plus a real dry-run against a
draft release, verify the restart story. Keep this slice out until the user says go.

### M11g — Release verification pass
No new features. A scripted checklist for the real-window items never seen here (title bar drag/resize/maximize/menu on
Wayland, X11, Windows, macOS; Inter rendering, bold/italic and the Welcome dots on each platform; autocomplete popup placement
with HiDPI and zoomed fonts; first-run → onboarding → workspace; update toast with the fake provider), produced as
`design/plans/m11/release-checklist.md`, plus a smoke test (`cargo run` under a virtual display where available) wired into CI only if the
runner can host it. Findings become fix slices.

## Decisions needed (recommendation first)
1. **Autocomplete scope.** Rec: editor wikilink + hashtag first (M11b), inputs after (M11c). Both through one toolkit-free seam
   (M11a). Alternative: editor only for v1.
2. **Order.** Rec: M11a → M11b → M11c → M11d → M11e → M11g; M11f whenever you say go. Autocomplete first: it is the largest
   functional gap and the most used feature of the TUI editor.
3. **Git status.** Rec: build the read-only summary only if the TUI already has one; no git sync/diff in v1. Alternative: skip
   git entirely for v1.
4. **"Coming soon" features.** Rec: all post-v1, listed honestly in the docs page ("not in the desktop app yet"); decide each
   with the M11d table, no building now. Alternative: pick one or two for M12 (todo toggle and preview/export are the smallest).
5. **Docs/packaging timing.** Rec: after the functional slices so the page describes what ships (M11e). Alternative: docs first.
6. **Platform bar for v1.** Rec: Linux first-class (the only platform exercised), Windows and macOS "best effort, same code,
   unverified" stated in the docs until M11g covers them. Alternative: block release on all three.

## Rules (every brief)
NEVER run git write commands. GUI only reads files; all FS mutation in core / `kimun_core::system`; never hardcode `.md` or `/`;
`tui/src/logic` must not name UI crates or `crate::{components,app,app_screen}`; every file read async and off the UI thread.
Read `.agents/skills/gpui-kit/SKILL.md`, `references/coding-guides.md`, design guides. Never invent a GPUI API (grep
~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/). No subagent spawning. Don't delete in /tmp or
example/. A new kit widget needs colour roles in `theme.rs apply_to_kit` + test. Gates: the 7 (fmt, clippy -D warnings, nextest,
rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh). Reports: plans/m11/task-<slice>-report.md.
