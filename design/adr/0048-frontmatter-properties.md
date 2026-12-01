# 0048. Frontmatter properties are one contract, composed over formatters

Date: 2026-10-03

## Status

Accepted

## Context

Notes already carry a frontmatter block, but kimün treated it as opaque text,
indexed only as one full-text chunk. Users want typed properties (status, priority, due
date, tags) that can be queried, sorted and edited through the vault, and
Obsidian users bring YAML frontmatter while kimün's own default is TOML. Two
syntaxes with one set of semantics invites two parallel implementations that
drift: different leniency, different date handling, different edit rules.

The design is in `2026-10-02-frontmatter-properties-design.md` at the repo
root.

## Decision

1. **TOML is native, YAML is supported.** TOML (`+++`) is what kimün writes
   by default; YAML (`---`) is read and written on request. The format is
   chosen by the opening delimiter only, never sniffed from content.
2. **One contract, composed.** `NoteProperties` owns everything
   format-agnostic: locating the block, choosing the formatter, leniency,
   dedupe, splicing and creating a new block. It holds a
   `&'static dyn PropertyFormatter` and delegates all syntax work to it
   (`TomlFormatter`, `YamlFormatter`). A new format is one new formatter,
   one `FrontmatterFormat` variant and its contract fixtures. One contract
   test suite runs against both formatters.
3. **Reads are lenient, writes are strict.** A malformed block yields no
   properties and the note stays searchable as text; a write against a
   malformed block fails with `InvalidFrontmatter` instead of guessing.
4. **Edits preserve the file.** TOML is edited with `toml_edit`, keeping
   comments and layout; comment lines directly above a removed property go
   with it. YAML is edited by splicing the entry's lines and re-parsing the
   result to verify the edit before it is returned.
5. **Matching is case-insensitive.** Index `value_text` is stored lowercased
   and query values are lowercased, like labels and paths. Display casing
   comes from the file, never the index.
6. **Two read paths.** `get_properties` reads the note file (file order,
   never stale); `get_tags` reads the index.
7. **`tags` is unified into labels, for queries only.** A frontmatter `tags`
   property adds labels, so `#a` finds the note; nothing else changes about
   how labels are extracted from the body.
8. **Query semantics.** `prop:k!=v` requires `k` to be present; "absent or
   different" is `-prop:k=v`. Sorting puts notes without the property last
   in both directions.

## Considered options

- **TOML only.** Rejected: Obsidian vaults are YAML, and refusing them
  would make kimün unusable on existing notes.
- **Per-format implementations of the whole feature.** Rejected: two copies
  of leniency, dedupe and splicing drift apart.
- **Reserialize the whole block on every write.** Rejected: loses comments
  and key order the user wrote.

## Consequences

- Adding a format touches one formatter and the contract fixtures, not the
  index, query parser or vault API.
- Notes with a malformed block still index and search as text; the user
  finds out only when a write is refused.
- The index gains a `properties` table whose rows follow the note through
  save, rename, move and delete.
- CONTEXT.md gains **Property**.
