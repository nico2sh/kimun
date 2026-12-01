# 0011. Built-in vim emulation uses a reified command model, not imperative transitions

Date: 2026-06-09

## Status

Accepted; amended by ADR-0039.

The reified command model stands. Two things behind it change: `apply` takes the
**edit buffer** and mutates through three primitives inside a transaction rather
than through a `TextArea`'s operation set (ADR-0041), and a motion *returns* a
**Position** instead of moving the cursor — so an operator can ask where a motion
would land without moving first, which is what the `SpanKind` inclusive→half-open
conversion exists to compensate for.

## Context

The `vim` editor backend (see ADR-0012) emulates vim's modal editing in-process,
over a `TextArea` buffer. The canonical reference — the ratatui-textarea `vim.rs`
example — models the state machine as `transition(input, &mut TextArea) -> Transition`:
each keystroke mutates the buffer directly and returns the next mode.

That imperative shape is simpler, but it throws away the edit the moment it is
applied. Dot-repeat (`.`) and, later, macros need to *replay* an edit — and there
is nothing left to replay once the buffer has already been mutated in place.

Dot-repeat and text objects are must-have for this backend; named registers and
macros are deferred but must not be architected out.

## Decision

Keystrokes parse into a **reified command value** before anything touches the
buffer:

```
keys → parse (pending-state accumulator) → Command { count, register?, kind }
       kind ∈ Motion | Operate(Operator, target) | Edit(EditKind) | ModeChange | …
Command → apply(&mut TextArea) → mutate buffer
```

- The parser is an explicit pending-state accumulator (`pending_count`,
  `pending_operator`, `pending_find`, …), not a flat match. Pending state is
  always consulted before lower-priority interpretations, which is what makes
  `f[` (find the char `[`) and `[` (auto-surround a visual selection)
  unambiguous from the same key.
- The **last mutating `Command`** is stored (`last_change`) and re-applied by `.`.
  Insert-mode edits are captured as the **resulting text delta** (not raw
  keystrokes), so a replayed `c`/`i`/`o` reproduces the typed text even though
  auto-surround / smart-Enter ran underneath it.
- `last_change` is deliberately a degenerate, single-entry case of a general
  replayable-command log, so a future macros feature records a longer span over
  the same machinery instead of needing a different one.

## Considered Options

- **Imperative `transition()` (the example).** Rejected: cannot support `.`
  cleanly — the edit is gone once applied.
- **Recording raw keystrokes for replay.** Rejected for insert-mode capture: the
  textarea applies auto-surround, smart-Enter and list-continuation underneath,
  so replaying keystrokes would re-trigger those transforms and diverge. The
  text delta is what the user meant; replay it directly.

## Consequences

- More indirection than the example: a command/parse/apply pipeline instead of a
  single match. This is the price of `.` and the reason a reader should not
  "simplify" it back to the imperative form — that would silently delete
  dot-repeat.
- Macros (v2) and named registers (v2) extend this model rather than rewrite it.
- The unnamed register is an internal `String` on the vim state, kept separate
  from the OS clipboard; `"+`-style registers are deferred with named registers.

  **Amended by ADR-0031.** The separation above stands, but the parenthetical
  this bullet originally carried — that the OS clipboard "stays on the existing
  `Ctrl-c/v` textarea path" — was false: the engine runs before that path and
  consumed every Ctrl-modified char in Normal and Visual, so `Ctrl-c/v/x` were
  unreachable outside Insert mode. ADR-0031 routes those keys through the engine
  as `VimHostAction` clipboard operations. The register model is unchanged.
