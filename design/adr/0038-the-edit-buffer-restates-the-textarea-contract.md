# 0038. The edit buffer restates the textarea's contract; it never approximates

Date: 2026-07-30

## Status

Accepted; largely dissolved by ADR-0039.

Completes ADR-0037, which gave the **edit buffer** ownership of the buffer and
its history. This ADR gives it ownership of the *contract*.

There is no longer a foreign contract to restate: ADR-0039 drops
`ratatui-textarea`. **The six invariants are not abandoned** — each becomes a
property of the design, and ADR-0039 tables the mapping one by one. Read this ADR
for the evidence, which is the durable part: it is the record of *why* six
library behaviours cost what they cost, and it is the argument ADR-0039 rests on.
Both surprises it left live by choice are gone — `edit()` hands out nothing
(ADR-0041) and indenting a block is one transaction rather than 2N entries.

## Context

Six defects across two cycles shared one origin: `ratatui-textarea` behaves in
ways a caller would not predict, and each surprise was patched where it surfaced
rather than where it came from.

| library behaviour | what it cost |
| --- | --- |
| `insert_str` returns `false` **after** deleting the selection | a modified note read clean — never saved, never re-rendered |
| no transaction API (`push_history` is private) | undo grouping had to be reconstructed from outside (ADR-0037) |
| `search_forward` moves the cursor and leaves `selection_start` | **two** data-loss bugs: an invisible selection the next keystroke deletes |
| `CursorMove::Jump` takes `u16` and clamps | the replace path spliced text into the middle of a long line |
| history is bounded at 50 and evicts from the front | a group larger than the history strands the buffer half-undone |
| `TextArea::input` maps Ctrl+U/Ctrl+R to undo/redo | a key reaching it steps history behind grouping's back |

The pattern matters more than any entry. The `search_forward` surprise produced a
bug, was fixed at its call site, and then produced *the same bug again* by a
different route (`n`/`N` instead of closing the find bar). Fixing that second one
where it surfaced would have been the third instance of the same habit.

## Decision

**1. Every surprise is an invariant the edit buffer states, not a caller's
problem to remember.**

- *A search is not a selection gesture.* `search_forward`, `search_back` and
  `search_repeat` clear any live anchor first. Directional `move_cursor`
  deliberately does **not** — that is how vim Visual mode extends, and the
  anchor is correct there. The invariant is narrow on purpose: the defect was
  never in directional movement.
- *A mutation's effect is measured, never reported.* The buffer compares content
  either side of an edit and ignores what the library returns.
- *One call is one undo group* (ADR-0037).
- *No key path reaches the library's own undo/redo.* `mouse_input` takes a
  `MouseEvent` rather than `impl Into<Input>`, which makes it unrepresentable
  instead of merely unlikely.

**2. When the library cannot do what was asked, refuse — never approximate.**

`checked_jump` refuses a position `CursorMove::Jump` cannot address and
`debug_assert`s. A refusal is a keypress that did nothing: recoverable and
inspectable. A clamp is a keypress that did something *else*, and the caller
that then selects from there corrupts the buffer. `set_selection` lost its
saturating `u16::try_from(..).unwrap_or(u16::MAX)` for the same reason.

The assert earns its place separately from the return value: most of the 41
converted sites derive positions from bounded loops and will ignore the result,
so the assert is what surfaces the few whose bounds are not provable — in
development, rather than in a 70000-line note.

**3. A grouped undo is all-or-nothing.**

If the group's start cannot be reached — evicted from the bounded history, or
larger than the replay budget — the buffer is **restored** and the undo reports
`false`. This is (2) applied to history: a dead keypress rather than a note
stranded half-way through an action the user asked to undo whole.

This is a guarantee, not a mitigation: it holds for any group any caller ever
builds, including ones written after we stop looking. Raising
`set_max_histories` — the obvious first instinct — was rejected as the weakest
option: it moves a threshold without removing a failure mode, and costs memory
on every note to guard a case this handles for free.

## Considered Options

- **Split `move_cursor` into move-versus-extend** so an anchor could never be
  extended accidentally. Rejected: 154 call sites, and the dynamic anchor
  semantics are *correct* for vim Visual mode. The defect was in search, not in
  movement, and a model that large would be reshaping working code to describe a
  bug that lives elsewhere.
- **Clamp but document** (surprise 4). Rejected: replacing a library that
  quietly does the wrong thing with an adapter that quietly does a *different*
  wrong thing keeps the property this ADR exists to remove.
- **Raise the history bound** (surprise 5). Rejected — see (3).
- **Close the `edit()` escape hatch entirely** so no `&mut TextArea` ever
  escapes. Rejected here, as in ADR-0037: there are only 8 such closures, all
  performing legitimate compound mutations, and the alternative is a delegating
  method per library operation — an interface as wide as the thing it hides.

## Consequences

- Only one adapter exists, so by the usual rule the seam is hypothetical. The
  case here is different: the interface is *wrong as given*, and something has
  to restate it. Substitutability is a side effect, not the motive.
- The invariants are pinned by tests that assert the library's behaviour
  alongside the adapter's — `a_mutation_the_library_reports_as_false_is_still_a_change`
  asserts `insert_str` returns `false` *and* that the buffer disagrees. If a
  library upgrade removes a surprise, the test says so rather than silently
  passing.
- `checked_jump` is a free function as well as a method, because it must be
  reachable from inside an `edit()` closure, which holds a raw `&mut TextArea`.
- Two surprises remain live by choice, both recorded rather than hidden:
  `edit()` still hands out `&mut TextArea` (see Considered Options), and the
  per-row `indent_lines` implementations still build large groups — safe now
  that (3) refuses them, but the group is bigger than it needs to be.
