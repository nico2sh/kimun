# OKF as the wiki format: design

Date: 2026-12-03. Status: agreed in a design session, not built.

This design changes the on-disk format of a Kimün wiki to the Open Knowledge Format (OKF) v0.3. It amends ADR 0068 (the wiki declaration) and the wiki query design in `design/specs/2026-12-01-wiki-query-design.md`. The wiki feature is not released, so no old format needs support.

## Intent

Other agents must read a Kimün wiki directly, and a user must be able to move the wiki to another tool without changing its files. A page's meaning must not depend on anything only Kimün understands. OKF is an open, vendor-neutral format for exactly this kind of wiki: a folder of Markdown files with YAML frontmatter, one file per concept, with optional `index.md` listings and `log.md` change logs.

OKF v0.3 is defined at `https://github.com/open-knowledge-format/open-knowledge-format` (SPEC.md). Earlier copies in `GoogleCloudPlatform/knowledge-catalog/okf` (v0.2) are frozen.

## Goals

1. A Kimün wiki is a conformant OKF v0.3 bundle, with no export step.
2. Every field that carries meaning uses its OKF name.
3. Kimün-only data stays in the files as extra keys, which OKF consumers keep and ignore.
4. Other agents can browse the wiki through `index.md` files without Kimün.

## Non-goals

- No export command, and no support for the old wiki format.
- No `verified` provenance (human confirmation of a page) in this change.
- No OKF Attested Computation concepts.
- No change to plain notes outside the wiki and sources folders.

## Anti-goals

- The editor never rewrites frontmatter on its own.
- Kimün never needs an LLM to keep the OKF files valid. The index files are written by code.

## Approaches considered

- A. Pure OKF. Pages use only OKF names for meaning. Kimün-only data stays as extra keys. Kimün reads only this format, and `wiki check` tests only this format. Chosen: it is the only option where the files mean the same thing to every tool.
- B. OKF on write, the old names also accepted on read. Rejected: no wiki exists in the old format, so the extra code serves nobody.
- C. Both names on every page (`summary` and `description`, `updated` and `generated.at`). Rejected: the copies drift apart after the first hand edit.

## Decisions

### The bundle

1. The wiki folder is the bundle root. A user moves the wiki to another tool by copying that one folder.
2. The sources folder sits inside the wiki folder. The default layout of `wiki init` becomes `/wiki` for pages and `/wiki/sources` for sources. Both stay configurable in `.kimun/wiki.toml` (ADR 0068). A new rule of the `wiki check` command, `sources_outside_wiki`, reports a sources folder outside the wiki folder. Such a bundle is not self-contained.
3. The sources folder is not a wiki group. The catalogue, the group rules (`missing_group_page`, `catalogue_too_large`), the orphan rule and the index files skip it and every note in it.
4. Every path in a wiki file is relative to the file that holds it: links, `sources[].resource`, and index lines. OKF v0.3 resolves a path with no leading `/` from the folder of the file. Kimün resolves a relative Markdown link the same way (ADR 0051). So the same path works in Kimün and in other OKF tools, and core needs no path conversion. Wiki files never use a leading `/`. To an OKF tool it means the bundle root, and to Kimün it means the vault root.

### Page format

5. Every wiki page has this frontmatter. The example page sits at `/wiki/spaced-repetition.md`:

```yaml
---
type: Concept
title: Spaced repetition
description: Reviewing at growing intervals beats cramming for long-term recall.
tags: [learning, memory]
generated: { by: claude-code/opus-5.5, at: 2026-12-03T10:00:00Z }
sources:
  - resource: sources/wozniak-supermemo.md
    id: wozniak
keywords: [srs, anki]
questions: [what interval works best?]
---
```

6. `type` is required, as OKF requires. Its value is free text. The schema note suggests values such as `Concept`, `Person`, `Project` and `Topic`.
7. `description` replaces `summary`. It is the page's one-sentence index entry. The 200-character catalogue cap and its `long_summary` rule (renamed `long_description`) stay.
8. `generated: { by, at }` replaces `updated`. `at` is an ISO 8601 timestamp with a UTC offset, or a date. `by` is an actor in OKF form: `<producer>/<version>` for an agent, `human:<id>` for a person.
9. `sources` is a list of entries. Each entry has a `resource` (a path relative to the page) and an optional `id`. The body cites a source with an OKF footnote whose label is the `id`, for example `[^wozniak]`.
10. `keywords`, `questions` and `entities` are optional Kimün extras for search (the card fields). OKF consumers keep and ignore them.
11. The required properties in a new `.kimun/wiki.toml` become `type`, `description`, `sources` and `generated`. A group page needs `type`, `description` and `generated`, because it has no sources.

### Links

12. Wiki pages link to each other with Markdown links and relative paths, for example `[forgetting curve](forgetting-curve.md)` or `[topic page](../memory/memory.md)`. OKF v0.3 does not treat `[[wikilinks]]` as links.
13. A new rule of the `wiki check` command, `wikilink_in_wiki`, reports a wikilink in a wiki page. Its finding says that other tools cannot follow it. It is a warning, not an error, because the page still works in Kimün.
14. The rules that already read links (orphan pages, unresolved links, ambiguous links) work on Markdown links. Core's link index already stores Markdown link paths (ADR 0051).

### Sources

15. Source notes keep `source_url`, `ingested_at` and `content_hash`. They get no `type`, so OKF consumers do not list them as concepts, but `resource` paths still reach them.
16. The `missing_source` rule reads `sources[].resource` and resolves it from the page's folder. An entry with no `resource`, or a `resource` that names no note, is a finding.
17. The `stale_page` rule compares each source's `ingested_at` with the page's `generated.at`.
18. `wiki clip` and `wiki stamp` work as today, and save new sources in the sources folder inside the wiki. Protection of the sources folder (ADR 0068, decision 4) is unchanged.

### Who keeps `generated` up to date

19. Only agents and Kimün's tools set `generated`. The skill tells an agent to write it each time it creates or changes a page. Ask actions (ADR 0067) that create or change a wiki page set it, with `by` naming Kimün and the model.
20. The editor never writes `generated`. A page edited by hand keeps its last stamp until an agent or a tool touches it.

### The log

21. The log note must be named `log.md`, because OKF reserves that name. `wiki init` creates `/wiki/log.md` (the default today), and `wiki check` reports a declaration whose `log` path has another file name.
22. Entries sit under `## YYYY-MM-DD` headings, newest date first, as OKF requires. Each entry is a bullet. The log note has no frontmatter.
23. The schema note and the skill tell the agent to add each entry under today's heading at the top. If that heading is missing, the agent adds it.

### Index files

24. Kimün writes one `index.md` in the wiki folder and one in each of its group subfolders. The sources folder gets none. The files are generated by code from the index Kimün keeps. No LLM is involved.
25. Each file has a `# Pages` section with one `* [Title](page.md) - description` line per page, sorted by title, and a `# Topics` section with one `* [Topic](topic/) - description` line per subfolder. The subfolder's line takes its text from that folder's group page, `<folder>/<folder>.md` (as today). The group page is not repeated under `# Pages` in its own folder. A subfolder with no group page gets a line with no description (my call during design).
26. The root `index.md` (in the wiki folder) carries `okf_version: "0.3"` and `title` in frontmatter. These are the only frontmatter keys OKF allows in an index. No other index file has frontmatter.
27. A page with no `title` uses its file name. A page with no `description` gets a line with no description.
28. Kimün rewrites the index files after ingest, stamp, regroup and every applied Ask action that touches the wiki. Kimün's MCP note tools (create, overwrite, replace, move, delete) also rewrite them after each change to a note in the wiki folder (my call during design). The new command `kimun wiki index` and the new MCP tool `wiki_index` rewrite them on demand. A run writes only the files whose text changes. No hook goes into the shared note-saving code, so a page saved in a plain editor relies on the next rule.
29. A new rule of the `wiki check` command, `stale_index`, reports an index file that does not match the pages, for example after a hand edit. The finding names `kimun wiki index`.
30. The catalogue stays. It is Kimün's own capped view for Ask and the MCP tools, built from the same page data as the index files.
31. `index.md` and `log.md` are not wiki pages. The page rules (required properties, orphans, card indexing) skip them.

### Search and cards

32. Wiki cards (core, `Card::from_frontmatter`) read `description` where they read `summary` today. FIND and the agent's search read the same field through `card_summary`.

### Text that teaches the format

33. The texts that teach the format change in the same piece of work:
    - the starter schema note (`core/src/wiki.rs` templates),
    - the `kimun-wiki` skill and its embedded copy,
    - the MCP guidance where it names wiki fields,
    - the Ask lint and ingest prompts,
    - `docs/content/using-kimun/wiki.md`.

### How strict `wiki check` is

34. `wiki check` enforces the rules in this design, plus a non-empty `type` and a `generated.at` it can parse. It is not a full OKF validator. It does not test that footnote labels match `sources[].id` (my call during design).

## Constraints

- Core owns every file operation on vault content (CLAUDE.md). Index files are written through `nfs`.
- Kimün keeps every OKF key it does not use. A rewrite of a page's frontmatter never drops one.
- An agent must be able to produce a valid page with no Kimün code, by following the schema note.

## Left to the builder

- Where the index writer lives in core and how it hooks into the existing wiki operations.
- The exact text of the new findings, within the plain-English rules of the docs.
- Whether `wiki init` also writes the first `index.md`.
- How the YAML of a `sources` entry is parsed and refused, within the rules above.

## Record changes

- ADR 0068 gets a dated amendment: decision 10 ("no `index.md` exists") is replaced by decisions 24 to 31 here. The default layout changes as in decision 2, and the required properties as in decision 11.
- `design/specs/2026-12-01-wiki-query-design.md` gets a dated amendment for the renamed `description` field and the `long_description` rule.

## Amendment, 2026-12-03: incremental index refresh

This amendment adds detail to decision 28. It does not change it. The plan is `design/plans/2026-12-03-okf-followups-plan.md`.

- A refresh after a change rewrites only the index files of the folders the change touched and of the folders above them, up to the wiki folder.
- The refresh reads the note index. It does not walk the disk.
- If a page that the refresh needs is gone from disk, the refresh runs the full rewrite instead. It does the same when the root index file is missing.
- `wiki stamp` writes no index file.
- Ask refreshes the index files once for each accepted group of actions.
