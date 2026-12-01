# Link query operator (`>` / `lk:`)

## Status

superseded by ADR-0005 (operator alphabet redesigned: backlinks moved `>` → `<`, with `>`/`fwd:` reserved for forward links)

## Context

The search query language already had substring operators for filename (`@`/`at:`), section (`<`/`in:`), path (`/`/`pt:`), and label (`#`/`lb:`), each with a `-` exclusion variant, all ANDed via `INTERSECT`. Note→note links were already indexed in the `links(source, destination)` table (with a `backlinks` index and a `get_backlinks()` helper), but were not reachable from the query syntax. We wanted "notes that link to a specific note".

## Decision

Add a **link filter** operator: `>target` (short) / `lk:target` (long), with exclusion `->target` / `-lk:target`. "Notes that link to X" means X's **backlinks** — notes whose body contains a note link to X — not X's outgoing links.

The target is matched by **note name** (`.md` optional, case-insensitive), across any folder, with `*` wildcards allowed. A slash in the value (`>work/projects`) pins it to a specific path. Only `LinkType::Note` links participate; attachments, images, and URLs are out of scope (they aren't in the `links` table).

## Considered Options

- **Substring matching, like the sibling operators.** Rejected: the feature is about *a specific note*, and substring (`>proj` → `projects`, `proj-notes`, `myproject`) conflates distinct notes. Chose exact-name+wildcard instead, accepting the inconsistency with `@`/`<`/`#`.
- **Character choice.** `<` was taken (section). Picked `>` for arrow semantics (note → target) and clean pairing with the `-` exclusion prefix (`->`). `=`, `&`, `~` were free but carried no directional meaning.
- **Full-path-required matching.** Rejected for poor ergonomics and because bare-name wikilinks store no folder; name-anywhere with optional path disambiguation mirrors the existing `get_backlinks()` dual match.

## Consequences

- `>` behaves differently from the other operators (exact vs substring) — surprising at a glance, hence this record.
- ~~Matching is on the heterogeneous `destination` column (wikilinks vs resolved markdown links, both stored with `.md`): name-anywhere implemented as `destination = ?norm OR destination LIKE '%/' || ?norm`, wildcard `*`→`%`; path-qualified anchored exact.~~ **Superseded by design/adr/0051:** link rows carry their form (name or path); `X` is read as a wikilink typed at the root and a row matches when it can point at the same note as `X` (a path-qualified `X` is a suffix, a leading `/` exact).
- Changing the operator character or match rule later breaks users' saved queries and muscle memory.
