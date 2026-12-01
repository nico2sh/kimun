# 0021. The index stores notes under one canonical (vault-absolute) path key

Date: 2026-07-09

## Status

Accepted

## Context

A `VaultPath` carries an `absolute` flag: `note.md` and `/note.md` flatten to
the same components but compare unequal, and `Display` renders them differently
(`note.md` vs `/note.md`). The index wrote each note's `path` column straight
from `entry_data.path.to_string()`, so the stored form was whatever the *writer*
happened to hold:

- The vault walker (bulk indexing, `browse_vault`, `validate_and_init`) builds
  **absolute** paths (`from_os_path` → `.absolute()`).
- `create_note` / `save_note` store whatever the **caller** passes, which for
  interactive and CLI/MCP callers is typically **relative** (`VaultPath::new("sub/note.md")`).

`notes.path` is the PRIMARY KEY, so the same note reached two ways produced two
rows. Worse, the sync visitor keyed its cached-vs-disk reconciliation on exact
`VaultPath` equality (`notes_to_delete.remove(&data.path)`): a note created
relative (`sub/note.md`) then walked absolute (`/sub/note.md`) never matched, so
every sync deleted the cached row and re-added the walked one — a duplicate row
plus needless re-index churn on each pass. A regression test made it concrete:
create-then-sync left **2** rows for one note.

This also matters downstream: the RAG index observer (design/adr/0019) emits note-change
events keyed by path, and reconciliation diffs those against the index's
authoritative `{path → hash}`. Two forms of the same path would desync the RAG
client from the index.

Two ways to make the identity single-valued: canonicalize to **relative**
(matching `create_note`) or to **absolute** (matching the walker). Canonicalizing
to relative flipped the form returned by browse/search/suggest and broke ~23
tests and the callers that expect absolute; absolute is the established form
across the walker, streamed `SearchResult`s, and the existing test corpus.

## Decision

The index has one canonical path identity: **vault-absolute, flattened**. A
single `VaultPath::canonical()` (`flatten().absolute()`) is applied at every
boundary where a path crosses into or out of the index:

- **Writes** — `NoteBatch::push` stores the canonical path and its canonical
  `basePath`, so no absolute/relative mix can ever be persisted regardless of the
  caller's or walker's form.
- **Sync** — the visitor seeds `notes_to_delete` and performs its `remove()`
  match on canonical keys, so a note is recognised as itself and does not churn;
  the residue handed to `IndexDiff::to_delete` is canonical too.
- **Reads / mutations** — `get_notes`, `get_backlinks`, `get_notes_sections`,
  `search_note_by_path`, `delete_notes`, `delete_directories`, `rename_note`,
  `rename_directory` canonicalize their path arguments before touching SQL.
- **Observer** — `NoteChange` paths are canonical, so RAG-client keys line up
  with `get_all_notes`.

Canonicalization is idempotent on an already-absolute path, so callers that were
passing absolute paths (the walker and everything downstream of it) are
unaffected.

Absolute — not relative — because it is the form the vault walker already
produces and the form browse/search/suggest results already carry; choosing it
touches no read-path expectations, whereas relative would have rewritten the
public result form.

## Consequences

- The index can never hold two rows for one note by path form; the duplicate-row
  and sync-churn bugs are closed.
- A lookup by any form of a path resolves to the one stored row (a relative
  `get_note_chunks("sub/note.md")` finds the note stored as `/sub/note.md`).
- ~~Link *targets* (`links.destination`) are deliberately **not** canonicalized:
  they are as-written wiki/markdown references resolved by bare name
  (`dest_name`), a different identity from a note's own path.~~
  **Amended by design/adr/0051:** a link row now carries its *form*. A *path* link
  (a markdown link, or a `/`, `./`, `../` wikilink) stores its destination
  **canonical**, like a note's own path, and matches it exactly. A *name*
  link (a wikilink by name) stores its relative name suffix, which is not a
  path and is never canonicalized; it is resolved at query time against
  note paths, pre-filtered on `dest_name`.
- The RAG client (design/adr/0019) can trust that observer events and reconciliation
  hash-sets share one path key space — no per-side normalization needed.
- Any pre-existing index written before this change may still hold relative
  rows; they converge to canonical on the next write/sync of each note, and a
  full `recreate_index` normalizes everything at once.
