# 0008. No NoteIndex trait/seam until a second real adapter exists

Date: 2026-06-03
Status: Accepted; amended 2026-09-08 — the internal seams named below are
for the implementation's own contracts (schema version, self-heal, query
plans), not for behaviour tests: query and mutation tests go through the
interface (`apply` an `IndexDiff`, then query), and the free query functions
were folded into the `NoteIndex` methods. The decision itself (no trait, one
adapter, no in-memory fake) stands.

## Context

After the NoteIndex deepening (ADR-0007), core has no trait implemented twice —
no substitutable seam. An architecture review proposed giving the NoteIndex
interface a second, in-memory adapter so vault-logic tests could run without
SQLite. The gate attached to that proposal was "only if SQLite-in-tests is
measurably painful."

Measured: core's full test suite (402 tests, each constructing a real temp-dir
vault and SQLite index) runs in ~0.3 seconds. The pain the seam would relieve
does not exist.

The cost, however, is concrete: NoteIndex's interface includes `search` — the
full query language (FTS, link filters, label filters, wildcards). A
hand-written in-memory fake either reproduces those semantics (~2k LOC of SQL
behaviour, drifting from the real implementation over time) or panics on
search, making the fake unusable for the very vault-logic tests it exists to
serve.

## Decision

No `NoteIndex` trait, no in-memory adapter. The concrete struct stays the only
adapter, and its internal seams (the private free functions and the test-only
pool accessor inside the index module) remain available to the module's own
tests.

Revisit only when one of these becomes true:

- a **second real adapter** is needed in production (e.g. a different storage
  backend), or
- index-backed tests become **measurably slow** (an order of magnitude beyond
  today's ~0.3s, on representative hardware).

If the trigger is test speed alone, prefer the cheap step first: an
`open_in_memory()` constructor using SQLite's `:memory:` mode — one SQL
implementation, no fake to maintain — before reaching for a trait.

## Consequences

- One adapter means a hypothetical seam; we deliberately do not introduce the
  interface ahead of something actually varying across it.
- Future architecture reviews should not re-propose this seam unless one of
  the revisit conditions above holds.
