# M10 — Title bar, update flow, polish (GUI)

Last milestone before release polish. M9 is done (Preferences, CFG, theme picker, sort default). Order proposed below; each slice =
brief → opus agent → my 7 gates → report → your manual gate.

## What exists (survey)
- **Window:** `gui/src/main.rs` opens with `WindowOptions { titlebar: Some(TitlebarOptions { title, .. }), .. }`: OS-native decorations,
  no `app_id`, no icon. The workspace draws its own chrome only below the OS bar.
- **GPUI support** (`gpui-pre-0.3.11`): `Window::{minimize_window, zoom_window, toggle_fullscreen, start_window_move, start_window_resize,
  show_window_menu, window_decorations, set_client_inset}`, `div().window_control_area(WindowControlArea::{Drag,Min,Max,Close})`,
  `WindowDecorations::{Server, Client}`. `gpui-component-0.9.0/src/title_bar.rs` has a ready `TitleBar` (check if gpui-kit re-exports it
  and how it themes).
- **Update logic (TUI):** `tui/src/update/{mod,channel,github,apply,state,platform,provider}.rs` (check, `status_for`, `fetch_latest`,
  `apply`/`install`, `dismiss`, `UpdateError`, `releases_url`), flow driven by `AppMessage::Update(flow)` in `tui/src/app/mod.rs`; the
  editor screen shows the notice and Preferences has the `update_check` flag. GUI today: the flag is stored only (Preferences help text
  says so honestly); no check, no notice.
- Parked polish list: window icon + `app_id`, ü bounce, F1 keyboard help, the M9b-1 "unset theme counts as dirty" quirk.

## Slices

**M10a — Title bar (client-side decorations).** Replace the OS bar with an app title bar so the window chrome matches the theme.
- Linux/Windows: `WindowDecorations::Client`, custom bar: title text on the left (the existing `window_title` string: vault/note name,
  dirty marker if the title carries one), drag region (`Drag`, double-click toggles maximize), minimize / maximize-restore / close
  buttons on the right with `Min/Max/Close` control areas and proper hover/active (close = danger colour), a11y roles + tooltips,
  resize edges and the client inset/shadow so the window stays resizable (`start_window_resize`), right-click on the bar →
  `show_window_menu`. Close goes through the existing `should_close` guard (flush, dirty prompts, Preferences/reindex refusals):
  never bypass it.
- macOS: keep native traffic lights (`appears_transparent` + `traffic_light_position`) and draw only the drag/title area under them;
  no custom buttons. Cannot be tested here: document the choice, keep the code path small.
- Bar sits above everything incl. the onboarding/Preferences takeovers; fixed height (px, design-guide token), theme roles through
  `theme.rs` (surface/border/muted), no new kit widgets unless necessary. Title updates live (open note, workspace switch).
- Fullscreen (F11 if free) hides the bar. Tests: bar present, title follows state, buttons call the window ops (GPUI test platform
  records them if available; otherwise unit-test the model + the guard path), close respects `should_close`.
- Risk: Wayland/X11 differences (client inset, shadows, window-menu). Fallback switch `[gui] window_decorations = "system"` (settings
  `[gui]` table) so a broken platform can go back to native. **Decision 1 below.**

**M10b — Update flow.** Reuse `tui/src/update/*` unchanged; add a toolkit-free seam `logic::update` if the TUI wiring is not already
separable (the flow state machine: Idle → Checking → Available(version) → Installing → Done/Failed → dismissed).
- Check on startup when `update_check` is on (off the UI thread, throttled by the existing state file, no check in tests), never blocks
  the window. Manual "Check for updates" action: command palette entry + Preferences > Display button (replaces the "stored only"
  help text with the real behaviour).
- Notice: a quiet footer/status item ("Update 1.2.3 available") → click/keys opens a small dialog: version, release notes link
  (`releases_url`, opens browser through the existing open-url helper if any), **Install & restart** (runs `install`, then asks to
  restart; do not auto-restart over unsaved notes: flush first through the close guard) and **Later / Skip this version**
  (`dismiss`). Failure shown inline with retry; no network → silent on startup, explicit on manual check.
- Package-managed installs (the TUI's `platform`/`provider` rules say when self-update is not allowed): show "Update available,
  update with your package manager" without Install. Reuse that logic, do not re-derive.
- Tests with a fake provider (the TUI has one): flow transitions, dismiss persists, throttle honoured, manual check bypasses it,
  install refused for managed installs, flush-before-restart.
- Network and install cannot be exercised end-to-end here: manual gate uses a faked release feed if the provider supports an env
  override, else a dry-run.

**M10c — Window icon + app identity.** `app_id` ("kimun" / reverse-DNS to match the .desktop file if the repo ships one; check
`packaging/`), window icon from the embedded logo already in `assets.rs` (needs raster sizes: PNG 256/64 embedded; Linux/Windows
`WindowOptions` icon if GPUI exposes it, else document the .desktop/exe-resource route). Title bar (M10a) shows the small logo left of
the title. Tiny slice; may fold into M10a.

**M10d — Polish pass.**
1. **F1 keyboard help:** a read-only dialog/section listing the active chords (from `keymap::chord_labels`, grouped: window, editor,
   panels, leader tree), searchable with the shared picker filter; opened by F1 and a palette row; honest about `[gui.keys]`
   overrides (shows the effective binding).
2. **ü bounce:** the Welcome-step wordmark (and optionally the empty-state logo): one short spring on mount, respects reduced-motion
   (a setting or the OS hint if GPUI exposes it; else a `[gui] reduce_motion` flag), no looping. Pure delight, last.
3. **Preferences: unset-theme dirty quirk** fix (M9a `dirty` for a never-set theme: compare against the resolved theme).
4. **Sweep:** remaining `NOT_YET`/"Coming soon" strings still reachable in the GUI (list in the report; decide per item: build, hide,
   or keep with honest text), stale doc comments naming M-slices, dead-code warnings the editor shows.

## Decisions needed (recommendation first)
1. **Title bar scope.** Rec: client-side decorations on Linux/Windows with a `[gui] window_decorations = "system"` escape hatch;
   macOS keeps native traffic lights over a themed bar. Alternative: keep native bar, only add the app icon/title (much less risk,
   no theming of the chrome). Wayland shadows/resize are the main risk; the fallback switch contains it.
2. **Update install.** Rec: self-update via the existing TUI machinery with Install & restart (flush first) and a package-manager
   branch. Alternative: notice + "Open releases page" only (no installer in the GUI in v1).
3. **Update check default.** Rec: honour the existing `update_check` flag (default as the TUI), startup check throttled by the
   existing state file. Alternative: GUI-specific default off until the installer is proven.
4. **Order.** Rec: M10a title bar → M10b update → M10c icon (fold into a if tiny) → M10d polish. Title bar first because it touches
   the window root and is the riskiest to leave late; update flow second since Preferences currently carries honest "not yet" text.
5. **Keyboard help.** Rec: F1 dialog (searchable chord list) in M10d, not a Preferences section (no Keyboard section in the TUI).

## Rules (every brief)
NEVER run git write commands. GUI only reads files; all FS mutation in core / `kimun_core::system`; never hardcode `.md` or `/`;
`tui/src/logic` must not name UI crates or `crate::{components,app,app_screen}`; every file read async and off the UI thread.
Read `.agents/skills/gpui-kit/SKILL.md`, `references/coding-guides.md`, design guides. Never invent a GPUI API (grep
~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/). No subagent spawning. Don't delete in /tmp or
example/. Build on the uncommitted tree; keep skills-lock.json, config.toml, example/personal/ask/ out of anything. A new kit widget
needs its colour roles in `theme.rs apply_to_kit` + test. Gates: the 7 (fmt, clippy -D warnings, nextest, rustdoc -D warnings,
bench check, check-host-fs.py, check-logic-layer.sh). Reports: plans/m10/task-<slice>-report.md.
