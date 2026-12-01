# 0016. The vim engine's parse seam stays internal — no separate `VimParser`

Date: 2026-06-17

## Status

Accepted

## Context

A line-count-oriented architecture review flagged `text_editor/vim.rs` (~4800
lines) and proposed extracting a standalone `VimParser` struct, on the premise
that parsing is "untestable" and that "zero engine tests exist."

Both premises are false:

- **The parse seam already exists.** ADR-0011 reifies editing as
  `keys → parse (pending-state accumulator) → Command → apply`. In the code,
  `handle_normal` is exactly that split:

  ```rust
  match self.parse_normal(key) {        // pure: never touches the buffer
      Parsed::Cmd(cmd) => self.execute(cmd, ta),  // the one mutation door
      Parsed::Pending | Parsed::Nothing => …,
      Parsed::Cancel | Parsed::Host(_) => …,
  }
  ```

  `parse_normal` / `parse_awaiting` / `parse_g_key` / `parse_normal_char` are
  pure pending-state accumulators returning `Parsed`; they take no `TextArea`.

- **The engine is well tested.** `vim.rs` carries ~180 tests. They are reachable
  to the parser because the `#[cfg(test)] mod tests` is a child module and can
  call the private parse methods directly.

The only genuine gap was that every test drove `handle_key` with a `TextArea`
(parse+apply together); none asserted the parse *contract* — the `Command` a key
sequence produces — in isolation. That gap is closed by a set of parse-contract
tests added alongside this ADR (count accumulation, the operator×motion count
multiply `2d3w`→6, the g-grammar, pending cancel, text objects, find targets).

## Decision

The vim engine's parser stays as **private methods on `VimEngine`**, not a
separate `VimParser` struct. The interface to the rest of the editor remains the
single `handle_key` door; the parse/apply split is an **internal seam**, private
to the engine and exercised by the engine's own tests.

## Considered Options

- **Extract a `VimParser` struct** holding the pending-state fields
  (`pending_count`, `pending_op_count`, `pending_operator`, `awaiting`,
  `last_find`). Rejected: `mode` is read by parsing and written by application,
  so the struct boundary splits shared state awkwardly; the move is high churn in
  a large file for no reduction in the engine's external interface (still
  `handle_key`) — it relocates fields without deepening anything. Deletion test:
  deleting the hypothetical `VimParser` would concentrate no complexity, only
  move five fields back.

- **Make the parse methods `pub`.** Rejected: there is no external caller. The
  in-module test module already reaches them; widening visibility would expose
  engine internals the rest of the TUI must not depend on.

## Consequences

- Future architecture reviews should not re-propose a `VimParser` extraction on
  line-count grounds alone — the reified seam already exists (ADR-0011) and is
  tested at the parse level.
- The testability concern is met by the parse-contract tests, not by a new type.
- If a *second* consumer of the parser ever appears — e.g. a headless command
  runner or a macro recorder that needs `Command` values without a buffer — that
  is the trigger to revisit promoting the parser to its own type, the same way
  ADR-0009/0012 gate the backend trait on a real second adapter.
