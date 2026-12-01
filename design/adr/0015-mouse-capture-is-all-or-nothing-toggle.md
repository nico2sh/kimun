# 0015. Mouse support is a single global on/off toggle, not per-button suppression

Date: 2026-06-15

## Status

Accepted

## Context

The TUI enables xterm mouse reporting unconditionally at startup
(`tui/src/main.rs` → `EnableMouseCapture`). This lets the app drive
divider drags, list scroll, click-to-focus, and editor cursor placement.

Two user complaints motivated revisiting this:

- **Middle-click paste users.** With mouse reporting on, the terminal forwards
  *every* button — including middle — to the app, so the terminal no longer
  performs its native middle-click PRIMARY-selection paste. Users on terminals
  that paste via middle-click lose that gesture.
- **Mouse-averse users.** Some users do not want the app intercepting the mouse
  at all; they prefer the terminal's own selection and clipboard behaviour.

The obvious-looking fix — "just let middle-click fall through while still
capturing left-click and scroll" — is impossible. Terminal mouse reporting
(xterm modes 1000–1006, SGR encoding) is **all-or-nothing**: once enabled, the
terminal reports all buttons to the application and suppresses its own native
mouse handling. There is no per-button selectivity at the protocol level, so an
app-side filter that drops middle-click events cannot restore the terminal's
native paste — by the time the app sees the event, the terminal has already
decided not to paste.

A relevant property lowers the stakes: nothing the in-app mouse does is
mouse-exclusive. Divider resize has keyboard leader actions
(`WindowGrowDrawer` / `WindowShrinkDrawer`), lists scroll and move selection via
the keyboard, and panels cycle focus via the keyboard. Disabling mouse reporting
costs convenience, not capability.

## Decision

**Mouse support is exposed as a single global boolean in `GlobalConfig`
(`mouse`, default `true`). When `false`, the TUI does not enable mouse reporting
at all — the terminal keeps its native selection, copy, and middle-click paste,
and no in-app mouse feature is available. There is no per-button or partial
mode.**

- The setting lives in `GlobalConfig` (next to `update_check`), because mouse
  reporting is a per-user terminal-ergonomics preference, not a per-vault one.
- Default `true` preserves today's behaviour: no existing user silently loses
  in-app mouse features on upgrade. Opting out is a one-time choice.
- When `mouse = false`, the `EnableMouseCapture` / `DisableMouseCapture` calls
  are simply skipped. No handler code changes — `InputEvent::Mouse` events just
  never arrive.
- The Preferences "Display" section exposes it as a checkbox alongside
  `use_nerd_fonts` and `update_check`. Like `update_check`, the toggle is read
  only at startup, so the row is labelled **(restart to apply)** — the change is
  written immediately but takes effect on the next launch. We deliberately do
  *not* enable/disable mouse reporting live: that would mean threading the
  terminal handle from the run loop into the Preferences save path for a setting
  users flip once.

## Considered Options

- **Per-button suppression (drop only middle-click, keep the rest).** Rejected:
  impossible. Mouse reporting is all-or-nothing at the terminal protocol level;
  the terminal cannot be told "report left and scroll but paste on middle."
- **Default `false` for a cleaner terminal-native experience.** Rejected: every
  existing user would silently lose divider drag, scroll, and click on upgrade —
  a surprising regression for a quality-of-life default.
- **Per-workspace setting.** Rejected: a terminal-input preference rarely varies
  by vault; per-workspace would force users to re-set it for every vault.
- **No setting; document the Shift escape hatch only.** Rejected as the *sole*
  fix: most terminals let Shift+middle-click and Shift+drag bypass app mouse
  reporting, which helps, but it depends on terminal support and does nothing for
  users who dislike the capture itself. We document the escape hatch *and* ship
  the toggle.

## Consequences

- A future contributor should not attempt to "fix" middle-click paste while
  keeping the rest of the mouse working — that is the all-or-nothing wall, not an
  oversight. The toggle is the supported answer.
- `mouse = false` is a complete, deliberate trade: native terminal selection and
  paste in exchange for all in-app mouse gestures. Keyboard equivalents already
  cover every mouse-driven action.
- The Shift+middle-click / Shift+drag terminal escape hatch remains available to
  `mouse = true` users without any config change, and is documented for them.
