# Query operator alphabet

## Status

accepted (supersedes ADR-0001)

## Context

The search query language grew operator-by-operator, and the single-character prefixes were chosen locally rather than as a coherent set. Three felt wrong once viewed together:

- `>target` meant **backlinks** (notes linking *to* target). The arrow points away from the named note, which reads backwards: "links into this note" is more naturally a left-pointing `<`.
- `<target` meant **section/breadcrumb** (notes under a heading) — occupying the very character backlinks wanted.
- `@target` meant **filename / note name** — but `@` carries "mention a person / at a place" baggage, not "a note titled X".

There is also a latent second link direction — **forward links** (notes that a given note links *to*) — which the `links(source, destination)` table already supports but the grammar never exposed.

This was settled **before any of it shipped** (the saved-searches feature and the SearchList refactor that depend on these operators are both unmerged), so ADR-0001's stated cost of changing the operator — "breaks users' saved queries and muscle memory" — does not apply: there are no users yet. Now is the cheapest possible time to fix the alphabet.

## Decision

Adopt one coherent operator alphabet:

| filter | char | long | reads as |
|--------|------|------|----------|
| body content | (bare) | — | full-text |
| note name / title | `=` | `name:` | "named X" |
| backlinks (notes linking *to* it) | `<` | `lk:` | arrow *into* the note |
| forward links (notes it links *to*) | `>` | `fwd:` | arrow *out* of the note |
| section / heading | `@` | `in:` | "*at* heading X" |
| path / folder | `/` | `pt:` | filesystem |
| label / tag | `#` | `lb:` | hashtag |
| order-by | `^` | `or:` | — |

Each has a `-` exclusion variant (`-=`, `-<`, `->`, `-@`, `-/`, `-#`). The arrow convention is **relative to the named note**: `<note` = links pointing *into* it (backlinks), `>note` = links pointing *out* of it (forward links). A bare note operator (`<`, `>`, `=`) is sugar for `<{note}` / `>{note}` / `={note}` (backlinks, forward links, or name of the open note); see ADR-0003.

`#` (label) and `/` (path) are unchanged — both follow strong outside conventions (hashtag, filesystem) and were never in question.

## Considered Options

- **Keep `>` for backlinks (ADR-0001).** Rejected: the arrow misreads relative to the named note, and keeping it blocks the symmetric `<`/`>` pair for the two link directions.
- **`:` for section/heading.** Rejected: `:` is the suffix of every long form (`in:`, `name:`, `lk:`), so a bare leading `:` is visually weak and parser-confusable. `@` is a clean standalone symbol whose "at a location" meaning fits "at a heading".
- **`#` for heading** (the natural Markdown heading char). Rejected: `#` is owned by labels, and the hashtag convention is too entrenched to move.
- **`@` kept for note name.** Rejected: the "mention/person/at-a-place" reading fights "a note titled X"; `=` ("named X") reads cleaner once `@` is freed for headings.
- **`to:` / `from:` for forward links.** Rejected: `to:X` reads as "links to X" — which is backlinks — so it inverts the intended meaning. `fwd:` is unambiguous.

## Consequences

- ADR-0001 is superseded; the `>` → `<` move and the new chars ripple through the (unmerged) parser `prefix_table`, the autocomplete triggers, the `{note}` sugar, the saved-searches default query (`>{note}` → `<{note}`) and its virtual "Backlinks" entry, and CONTEXT.md. All mechanical, all pre-merge.
- **Forward links (`>` / `fwd:`)** become a real filter, querying the `links` table by `source` (mirror of the existing backlinks query on `destination`).
- The arrow direction is now a documented convention (relative to the named note), so future link operators stay consistent.
- Changing the alphabet again *after* release would carry the cost ADR-0001 warned about; this redesign spends the one free reset.
