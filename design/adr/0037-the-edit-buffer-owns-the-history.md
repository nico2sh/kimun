# 0037. The edit buffer owns the history; edits are grouped by extent, not by count

Date: 2026-07-29

## Status

Accepted; mechanism superseded by ADR-0039 and ADR-0040.

Amends ADR-0011 and ADR-0012 on the *type* behind the mutation door, not on
either decision. Supersedes the external grouping introduced with ADR-0033.

Every decision below stands as a principle. Two mechanisms do not, because
kimün now owns the buffer (ADR-0039): grouping by content hash across a
full-buffer clone becomes a transaction whose entry *holds* both states
(ADR-0040 §2), and the `edit()` closure over `&mut TextArea` becomes three
primitives with no escape hatch (ADR-0041) — the leak this ADR's Considered
Options left live by choice. The rejected option "the buffer owns its own
snapshot stack" is now the accepted one: its stated blocker was that undo would
reconstruct the widget and silently drop `set_search_pattern`, and there is no
widget left to reconstruct.

## Context

`TextArea` exposes no transaction API — `push_history` is private — so a single
user action can land in history as more than one entry. A **replace** is a delete
plus an insert; so is every vim case operator (`guu`, `gUU`, `g~`). Undoing half
of one shows a note with a hole in it.

Grouping was therefore reconstructed from *outside* the buffer, because nothing
owned "the buffer and its history": the vim engine applies commands straight to
`&mut TextArea` (ADR-0011), so the host could only observe after the fact. The
result was a five-hop route — `undo_ran` and `pending_group` on the engine, two
delegators on `BackendState`, a pre-dispatch buffer clone in `handle_input`,
`finish_vim_undo` and `history_entries` on the component — spread over six files
and roughly fifty references to express one sentence.

Every defect it produced came from the same root: **the caller had to predict
how many history entries an operation would push.**

- `history_entries(selection_empty, text_empty)` predicted 0, 1 or 2 by
  inspecting the operation's shape. A zero-width match (`\b`, `x*`) pushes one
  entry, not two; recording two made the next undo pop an unrelated edit.
- `insert_str` returns `false` when the inserted text is empty — *after* having
  deleted the selection. Using its bool as "did the buffer change?" left a
  modified note reading clean, so it was never saved and the screen kept
  painting the pre-deletion text.
- A counted vim `3u` had already popped three entries before the group could be
  consulted, so adding the group's remainder undid past it.

Two neighbouring facts had the same shape — derivable from an edit, but left to
the caller to remember. The revision bump was hand-placed at 22 sites and was
wrong at two of them for the `insert_str` reason above. The parse-damage signal
(`note_bulk_edit`) is hand-placed at 5 sites; a sixth mutation site that forgets
gets a stale parse.

## Decision

An **edit buffer** owns the `TextArea` and its history. Every mutation on the
textarea and vim backends passes through it. `TextareaBackend` becomes
`{ buf: EditBuffer, input: InputInterpreter }`, and the vim engine's 35
`&mut TextArea` parameters become `&mut EditBuffer`.

**1. Group by extent, not by count.**

`edit()` records the buffer's content hash on both sides. `undo()` replays
history until the buffer reaches the state the edit started from. No count is
ever derived, so every defect above becomes unrepresentable rather than fixed:
`history_entries` is deleted, `insert_str`'s bool stops being load-bearing, and
the zero-width case dissolves.

**2. `edit()` is the only door to `&mut TextArea`.**

```rust
impl Deref for EditBuffer { type Target = TextArea<'static>; }   // the 7 reads
fn move_cursor / start_selection / cancel_selection / select_all
   / set_search_pattern / search_forward / search_back / copy     // the 8 non-history &mut
#[must_use] fn edit<R>(&mut self, f: impl FnOnce(&mut TextArea<'static>) -> R) -> (R, EditOutcome)
fn undo(&mut self) -> bool
fn redo(&mut self) -> bool
```

The eight delegating methods **do not buy depth** — deleting them and exposing a
`cursor_mut()` escape hatch would remove no complexity, only enforcement. They
are kept deliberately: this ADR exists because an invariant spread over five hops
could not be checked, and rebuilding it on "remember to call `edit()`" inside a
5364-line file reproduces that failure in a smaller space. Compare the find bar's
"intercepts every key", which held for `Key` and silently failed for mouse and
paste (design/adr/0036).

**3. Facts about an edit are derived from it, not remembered.**

```rust
#[must_use] struct EditOutcome { changed: bool, bulk: bool }
```

`changed` is a content comparison, not a return value from the library. `bulk`
says the damage is not cursor-local, which is what `compute_damage_range`'s fast
path needs to be told (design/adr/0035).

The single `Revisions` clock stays on the component. It serves both backends —
the nvim arm derives its revision from `content_gen` under its own lock — and
`revisions.rs` exists to state that there is one clock and one `+1` site. The
buffer therefore *reports* and the component *applies*, through one
`apply_edit_outcome` drain; `#[must_use]` on `EditOutcome` turns "remember to
bump" into a compiler check rather than a habit.

Twenty-two hand-placed `bump_content()` calls became three, and all three are
sites the drain cannot serve: `set_text` (a whole-buffer replace, where
`EditBuffer::replace` deliberately clears the outcome), the nvim paste arm (that
backend has no edit buffer), and the drain's own body.

## Considered Options

- **Host mutates through the buffer, engine keeps `&mut TextArea`.** Rejected:
  the engine-to-grouper route is the thing that made counts guesswork, and this
  keeps it.
- **A module beside the buffer that merely computes the counts.** Rejected by the
  deletion test: complexity moves rather than concentrates, since every call site
  still has to know to call it. That is close to what already existed.
- **The buffer owns its own snapshot stack, bypassing `TextArea`'s history.**
  Also removes counting, and severs the coupling to the library's history
  semantics. Rejected: no no-history content write exists, so every undo would
  reconstruct the widget — silently dropping `set_search_pattern`, which the find
  bar relies on for `n`/`N` after the bar closes. It trades a solved problem for
  an unsolved one.
- **`DerefMut` to `TextArea`.** Rejected: `edit()` becomes advisory, which is the
  status quo with extra steps.
- **The buffer owns the revision clock.** Rejected: the nvim backend has no edit
  buffer, so this means two clocks — the parallel counters `revisions.rs`
  explicitly deleted.

## Consequences

- The 145 `move_cursor` calls, and the other non-history `&mut` uses, must stay
  *outside* `edit()`. Wrapping a motion would record a group for it. This is the
  main way the change goes wrong, and the reason the eight methods are delegated
  rather than reached through `edit()`.
- A counted vim undo (`3u`) stays entry-wise. The engine pops its entries before
  the buffer can be consulted, so the group cannot be reconstructed — unchanged
  from the previous design.
- `undo_group.rs` is absorbed. Its hash-based identification survives; its
  external plumbing does not.
- Grouping now costs a buffer hash per edit and per undo step, against a
  pre-dispatch buffer *clone* per keystroke while a group was pending. Cheaper,
  and no longer proportional to keystrokes.
- Routing every mutation through the buffer surfaced two pre-existing bugs of
  the `guu` family, both fixed by the same move rather than by hand. Indenting a
  block is 2N history entries, so one `Ctrl+Z` un-indented only the last line
  and the user had to press it N times. A paste over a selection is a cut plus
  an insert, so undoing it restored the deleted text without removing what
  replaced it. Neither was reachable through the old design, because nothing
  observed those edits: they were simply mutations that happened to be more than
  one entry, which is exactly what the count-based approach could not express.
- ADR-0011's `Command → apply(&mut TextArea)` and ADR-0012's backend enum both
  stand. Only the concrete type behind the one mutation door changes. A future
  reader should not "simplify" `edit()` back to a `&mut TextArea`: that deletes
  the grouping, the revision derivation and the damage signal in one move.
