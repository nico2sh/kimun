# Section (`@`/`in:`) filter keeps FTS prefix-only wildcards

## Status

accepted

## Context

ADR-0005 settled the operator alphabet, and the `=` (note name), `<`/`>` (back/forward links), and `/` (path) filters were subsequently given arbitrary-position `*` wildcard support (`*report`, `ta*sk`) by translating `*` → SQL `%` in a `LIKE` against a stored, btree-indexable column.

The section filter `@`/`in:` is different. It matches `notesContent.breadcrumb` — a column in the **FTS4 virtual table** `notesContent(path, breadcrumb, text)`, which holds **one row per content chunk** (heading section), i.e. several rows per note. It queries via `breadcrumb MATCH ?`. FTS4's `MATCH` is index-backed and fast, but its wildcard is **prefix-only** (`term*`) and it matches whole tokens — there is no infix/suffix wildcard in FTS4.

So making `@` behave like the other four (arbitrary `*`) is not a syntax tweak: it requires leaving `MATCH` for `LIKE`, which cannot use the FTS index.

## Decision

Leave `@`/`in:` on FTS `MATCH` with **prefix-only `*`** and whole-token matching. Document the asymmetry for users (`docs/content/using-kimun/search.md`). Do **not** switch it to `LIKE` now.

## Considered Options

- **Option A — `LIKE` on the FTS breadcrumb column (cheap, rejected for now).** ~1 function, no schema change, no reindex; mirrors the `/` change. But every `@` query becomes a **full unindexed scan of `notesContent`** (≈ notes × chunks-per-note rows — k× the per-note scans `=`/`/` do), and prefix `@term*` can't be index-served either (FTS column, no btree). Per-keystroke on a large vault this is a meaningful regression versus the current index-backed `MATCH`. It also changes `@term` semantics from FTS **token** match to **substring**, losing tokenization/ranking. Not worth it for a heading filter.
- **Option B — indexed breadcrumb side-table (deferred; the path if full wildcards are ever wanted).** Add a `breadcrumbs(path, crumb)` table with a btree index, populate it in the indexing pipeline (insert/update/delete), bump `VERSION` to force a reindex, and query it with `LIKE` + `*`→`%`. This gives the other operators' performance profile: prefix `*` index-served, only leading-`%` (suffix/infix) scans, on a lean dedicated table rather than the fat FTS content table. Effort: ~1–2 days (schema + indexing + reindex + query builder + tests). This is the recommended approach **if** the asymmetry ever becomes a real user need.

## Consequences

- `@`/`in:` supports `*` only at the end of a term (`@meet*`); `=`, `<`, `>`, `/` support `*` anywhere. The user docs call this out.
- The fundamental constraint is FTS4: there is no infix/suffix wildcard, so any arbitrary-`*` section filter must abandon the FTS index. Future architecture reviews should not re-propose "just translate `*`→`%` on `@`" without accounting for the per-chunk full-scan cost — Option B (indexed side-table) is the cost-correct way, recorded here so the trade-off isn't re-litigated.
- The section filter is inherently per-heading, so it scans more rows than `=` (per-note) for any non-prefix match even under Option B, unless crumbs are deduped per note.
