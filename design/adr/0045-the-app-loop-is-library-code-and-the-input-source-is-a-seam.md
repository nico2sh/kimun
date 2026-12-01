# 0045. The App loop is library code; the input source is a seam

Date: 2026-09-08

## Status

Accepted

Amended by ADR-0049: the Input source still yields `AppEvent`, which is now
`Input | Message(AppMessage)`, and the app channel carries `AppMessage`. No
decision here changes.

## Context

`tui/src/main.rs` declared every module the library declared, plus `app`,
`app_screen`, `event_handler` and `ui`. The library existed "for integration
tests", but the loop and the five screens were compiled only into the binary:
nothing under `tests/` could drive a screen, `cargo test --lib` silently
skipped 190 screen tests, and the whole 88k-line tree was built twice — with
two copies of every static, a bug `main.rs` documented next to a workaround
(`widener_metrics::METRICS`).

Separately, `EventHandler::new()` constructed crossterm's `EventStream`
unconditionally, so even a library-side loop could not run without a terminal.

## Decision

1. **`kimun_notes::app` owns the entry.** `app::main()` parses the CLI,
   dispatches CLI-vs-TUI, maps user errors to exit code 2, and builds the
   tokio runtime (multi-thread, for the nvim backend's `block_in_place`). The
   binary is `fn main() { kimun_notes::app::main() }`. There is one crate.
2. **The App loop is `app::run_app`,** generic over the terminal backend, with
   its rules (global shortcuts first, coalesced app messages, the screen
   generation break, `on_exit` on quit) documented on it — see CONTEXT.md
   § App shell.
3. **The Input source is a seam at the input stream,** not at the handler:
   `EventHandler::from_input(impl Stream<Item = AppEvent>)`, boxed. Crossterm
   is one adapter (`EventHandler::new`), a scripted stream in tests is the
   second. The app channel stays inside the handler because the loop relies on
   the difference between peeked-and-coalesced app messages and input events
   that always earn their own draw; one merged stream would erase it.
4. **An exhausted input source means quit.** Previously an ended crossterm
   stream disabled its `select!` arm and the app hung on the channel. Now a
   finished input source ends the loop through the normal `Quit` path,
   `on_exit` included. (Crossterm's own stream never ends — it reports a
   hangup as read errors, which the adapter logs and skips — so today this
   is exercised by scripted streams; a future adapter that does end gets the
   clean quit for free.)
5. **The Terminal session is a guard** (`TerminalSession`): enter on
   construct, leave on drop, the same `leave` from the panic hook. Settings
   and the vault are opened *before* the session, so a startup error prints
   to a normal terminal.

## Considered options

- **A `trait EventSource` implemented by crossterm and by a fake.** Rejected:
  wider interface (three methods instead of one stream), and the
  biased-drain policy would have to live in each adapter or be duplicated.
- **`run_app(impl Stream<Item = AppEvent>)` with one merged stream.**
  Rejected: loses the app-message / input distinction the drain depends on.
- **A generic `EventHandler<S>` / `run_app<B, S>`.** Rejected for the reason
  ADR-0009 gives: a type parameter infects every consumer for one dyn call
  per keypress.
- **Keep the loop in the binary and test screens through their own `new()`
  only.** Rejected: the loop's rules had no tests and no way to get any.

## Consequences

- `tests/app_loop_test.rs` drives real screens over a `TestBackend` and a
  scripted input source. New loop rules get a test there, not a comment.
- `cargo test --lib` is the complete unit suite; the binary has none.
- The screen generation break does not drop the old screen's queued events —
  it guarantees a draw before they reach the new screen. Filtering is the
  addressed families' job (`OverlayData`, `Ask`). Changing that is a separate
  decision, not implied by this one.
- A third input adapter — a recorded session replayed for a demo or a bug
  report — needs no new seam.
- The panic hook's teardown is now the same `leave` the guard uses, so a panic
  also pops the keyboard-enhancement flags, disables bracketed paste and shows
  the cursor — the old hook left all three on. On panic with a live session
  the sequence is written twice (stderr from the hook, stdout from the
  guard's drop); every step is idempotent.
