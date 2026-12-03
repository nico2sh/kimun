# 0068. A wiki is declared in the vault as strict TOML and a visible schema note

Date: 2026-11-27

## Status

Accepted. It builds on three earlier decisions. ADR 0019 keeps core network-free. ADR 0042 forbids new workspace crates that the published `kimun-notes` depends on. ADR 0066 gives the agent connector the job of reporting state.

## Context

Two posts describe a method of Andrej Karpathy for notes that an LLM keeps. Raw sources never change. A wiki of pages is written and kept current by the model. A schema file tells the model the rules. The model ingests sources, answers questions, and lints the wiki.

Kimün already holds most of what the method needs. It has search, properties, backlinks, link rewriting on rename, and backups. The gaps are the structure, a cheap health test, saving web pages, and a guard on sources.

Most of the value depends on Kimün knowing which folder holds sources and which holds the wiki. A convention in a skill file does not give this knowledge to the app, to `wiki check`, or to the Ask view.

## Decision

1. **A wiki is optional and declared.** The file `.kimun/wiki.toml` marks a vault as a wiki. It names the sources folder and the wiki folder. It lists the required properties of a wiki page. It gives the paths of the log note and the schema note.
2. **The declaration follows an existing pattern.** It is hidden like `.kimun/pinned-notes.toml` and `.kimun/saved-searches.toml`, so it never appears as a note. A vault without it behaves as it does today.
3. **The rules are split in two.** The machine rules are strict TOML that `wiki check` reads. The prose rules are a normal visible note, the schema note. The user edits it like any note, and an agent reads it with the note tools. No agent-specific file such as CLAUDE.md holds the rules.
4. **Protection binds automated edits only.** Core refuses overwrite, replace, move, rename, and delete on an existing note in the sources folder. This holds for the CLI, the MCP server, and proposed actions. Creating a source stays allowed. The human editor is not bound. The refusal names the rule and the declaration file.
5. **Core owns the fact rules, and the model owns the judgment rules.** `wiki check` makes no model call. Without a declaration, three rules run. They find orphan pages, unresolved wikilinks (each is also a missing concept page), and ambiguous wikilinks.
6. **A declaration adds four rules.** One finds a wiki page that lacks a required property. One finds a wiki page whose `sources` property names a note that does not exist. One finds a source whose text no longer matches its `content_hash`. The last rule marks a wiki page as stale. It uses the `updated` property of the page and the `ingested_at` of each source that the page cites.
7. **Contradictions, stale claims, and thin coverage stay with the agent or the Ask model.** They need judgment, and a rule in core cannot decide them.
8. **The freshness rules use properties, not file time.** A sync tool or a reformat changes the file time of every note (see ADR 0065). `wiki clip` writes `ingested_at` and `content_hash` into each source.
9. **A source with no `content_hash` has no baseline.** `wiki check` skips it and reports it as informational. An explicit `wiki stamp` step writes both properties into such sources from their current text. It is the one write that protection allows on an existing source.
10. **The catalogue is generated.** `wiki catalogue` lists each wiki page with its path, title, `summary`, and `type`. It reads the index and has a size cap. No `index.md` exists.
11. **The log is a note.** The declaration names it, and the agent appends one entry for each ingest. The journal is not used for it.
12. **The fetch lives in a module of `kimun-notes`.** `wiki clip` fetches a page and converts it to markdown in a self-contained module. It follows the limits of ADR 0063: https only, a size cap, and time limits. It also refuses private network addresses, because an agent or a model picks the URL. Core stays network-free. It gets one function that saves a source with its properties.
13. **There is no scheduler.** A run of `wiki check` with findings ends with a non-zero exit code. The command also has `--format json`. The docs give recipes for cron and for the scheduler of an agent.
14. **One command group and five tools.** The group is `kimun wiki`, with `init`, `check`, `catalogue`, `clip`, and `stamp`. The MCP server has the same five as `wiki_init`, `wiki_check`, `wiki_catalogue`, `wiki_clip`, and `wiki_stamp`. `vault_info` reports the wiki state.
15. **`wiki init` never overwrites.** It creates the folders, the declaration, a starter schema note, and a log note from templates built into the binary. The GUI has a Preferences row and a command palette entry that call it (amended 2026-11-29: the palette entry is the leader leaf `set up wiki`, `+vault w`, in both apps). The app never prompts for it.

## Considered options

- **Convention only.** The skill names `sources/` and `wiki/`, and Kimün treats every folder alike. Rejected, because protection, the property rules, and the Ask actions need the folder roles.
- **One TOML file with an instructions string.** Rejected. Users edit prose often, and a TOML string does not render as markdown.
- **Protection on the human editor too.** This is closer to the method. Rejected, because it changes the editor in both frontends to guard against a rare mistake by the person who chose the rule.
- **A baseline hash in the index.** It covers sources with no `content_hash`. Rejected, because the index is a disposable cache. A reindex or a version change rebuilds it. On a machine that receives the notes by sync, the baseline holds the edited text.
- **A new crate for the fetch.** Rejected by ADR 0042. A fetch in core is rejected by ADR 0019.
- **A scheduler in the app.** Rejected. The app is not always running, and the agent of the user or the operating system does this job.
- **Model-judged rules in core.** Rejected. `wiki check` then costs tokens and differs between machines.

## Consequences

- Most of the work is new code in core. It covers the declaration, `wiki check`, the catalogue, the stamp, and the protection.
- The protection is a new refusal in the automated write paths. It needs a test for each channel.
- The two freshness rules work only on sources that carry the properties. When the agent saves a source by hand, the skill tells it to set them.
- A source that arrives by sync with no properties has no baseline until a stamp.
- The binary gains one HTML-to-markdown dependency in `kimun-notes`.
- The skill `kimun-wiki` and the docs page describe tools that exist, so they come after the tools.
- A vault that is not a wiki sees no change in any frontend.

## Amendment, 2026-12-01: catalogue groups and the regroup

The catalogue stays generated, as decision 10 says. The `summary` of each page is its index entry, so no index note is needed. A fixed cap hides pages from a large wiki, so the catalogue now has groups. The full design is in `design/specs/2026-12-01-wiki-query-design.md`.

1. **Caps.** The catalogue shows at most 200 entries. It cuts each summary at 200 characters, and a cut list says how many entries it shows.
2. **Groups by folder.** A group is the pages of one subfolder of the wiki folder. The pages at the top of the wiki folder form one more group. The `type` property does not define groups, because it is optional and written in free text.
3. **Flat or overview.** A wiki under the cap gives one flat list. A larger wiki gives an overview of the groups, and a second call gives the entries of one group. No setting controls this.
4. **Group pages.** Each subfolder has a group page with the name of the folder. Its `summary` says what the group holds, and its text links each page of the group. The overview shows that summary. A group page needs `summary` and `updated` only, because it has no sources.
5. **New info findings.** `catalogue_too_large` marks a group over the cap, and the top of a flat wiki counts as one group. Other findings mark a summary over 200 characters, a subfolder with no group page, and a group page with no `summary`.
6. **The regroup.** The finding leads to a move of pages into subfolders by topic, with a group page for each new folder. A large subfolder splits into sibling subfolders, never into nested ones. Its old group page moves to the top of the wiki as a parent page and is never deleted. Kimün never merges groups back.
7. **Where a page goes.** The default schema note keeps pages at the top of a flat wiki. After a regroup, it puts each page in the subfolder of its topic.

## Amendment, 2026-12-03: OKF as the wiki format

The on-disk format of a wiki is now the Open Knowledge Format (OKF) v0.3. Other agents and tools can then read a Kimün wiki without Kimün. The design is in `design/specs/2026-12-03-okf-wiki-design.md`, and the plan is in `design/plans/2026-12-03-okf-wiki-plan.md`. The wiki feature was not released, so no old format needs support. Each item below replaces or extends the decision that it names.

1. **The default layout.** `wiki init` now uses `/wiki` for pages and `/wiki/sources` for sources. The log is `/wiki/log.md`, and the schema note is `/wiki/schema.md`. The wiki folder is the bundle, so a copy of that one folder moves the wiki. The sources folder can sit inside the wiki folder. The wiki folder cannot sit inside the sources folder. The sources folder is not a wiki group, so the catalogue, the group rules, the orphan rule and the index files skip it. This changes decision 1.
2. **The required properties.** A new declaration requires `type`, `description`, `sources` and `generated`. Every page needs `type`, in all cases. A group page and a parent page need `type`, `description` and `generated`, and no `sources`. A wiki page must use YAML frontmatter.
3. **Source entries and the generated stamp.** `sources` is a list of entries. Each entry has a `resource`, a path relative to the page, and an `id`. The text cites an entry with the footnote `[^id]`. `generated: { by, at }` names who changed the page last and when. These two replace the `sources` and `updated` of decision 6. `missing_source` reads `resource` from the folder of the page. `stale_page` compares `generated.at` with the `ingested_at` of each cited source. A `resource` with a URI scheme, such as `https:`, is a web citation and is never a finding.
4. **Index files.** Kimün writes an `index.md` in the wiki folder and in each of its subfolders that holds pages. Each one lists the pages of its folder with their descriptions, and its subfolders. Only the root one has frontmatter, with `okf_version: "0.3"` and `title`. Kimün writes them from its own index, with no model call. It rewrites them after Ask actions, a regroup, a stamp, init, configure, and every MCP note write in the wiki. `wiki init` and the settings screens back up an existing `index.md` before they replace it. This replaces "No `index.md` exists" in decision 10. It also changes decision 15. `wiki init` no longer leaves every file alone. It rewrites the `index.md` files, and it backs up an old one first. The catalogue stays as Kimün's capped view for its own tools.
5. **The log format.** The log note must be named `log.md`. Entries sit under `## YYYY-MM-DD` headings, newest day first, and each entry is one `*` bullet. The log has no frontmatter. A new entry goes first under today's heading, and a missing heading goes above the other days. This replaces decision 11.
6. **New rules.** `wiki check` adds `invalid_property`, `stale_index` and `log_name` as problems. It adds `wikilink_in_wiki` and `sources_outside_wiki` as info. `long_summary` is renamed `long_description`. `index.md` and `log.md` are not pages, and a link from them does not save a page from the orphan rule. This extends decision 6.
7. **Commands and tools.** The command group adds `kimun wiki index`, and the MCP server adds `wiki_index`. Both rewrite the index files on demand. This extends decision 14 to six commands and six tools.
8. **Kimün writes the OKF structures.** A model never writes `generated` or a `sources` entry as YAML text. Ask has two actions for this. `cite_source` adds a `sources` entry, with the file name of the source without its extension as the `id`. `add_log_entry` adds a log entry under today's heading. After Ask applies an action to a wiki page, Kimün stamps `generated` with `by: kimun/<model>`. A model writes nested YAML badly, and the design says that Kimün keeps the files valid without a model. An MCP agent has no such tools. It writes the two keys itself, as the skill and the schema note teach.
9. **A move keeps `sources` working.** Core rewrites each relative `resource` of a note that moves. The path then names the same note from the new folder. Without this, every regroup breaks the sources of every moved page. ADR 0051 already rewrites the relative body links of a moved note, so this extends the same rule to the frontmatter. Two gaps stay open. A move of a folder does not rewrite the `resource` paths of the notes in it. A rename of a source note does not change the pages that cite it, so `wiki check` reports `missing_source`.

## Amendment, 2026-12-03: sources follow renames and folder moves

The two gaps in the amendment "OKF as the wiki format" are closed. The plan is `design/plans/2026-12-03-okf-moves-plan.md`.

1. **A source rename keeps citations working.** A rename or a move of a source note rewrites the `resource` entries of the wiki pages that cite it.
2. **A folder move keeps `resource` paths working.** A rename or a move of a folder rewrites the `resource` entries of the notes inside it. It also rewrites the wiki pages outside the folder that cite sources inside it.
3. **A folder move still rewrites no body links.** This is the ADR 0051 gap, and plan decision 5 keeps it.
4. **A folder move does not refresh the index files.** Plan decision 6 keeps this. `wiki check` reports `stale_index`, and `kimun wiki index` fixes it.
5. **A refused edit leaves the page alone.** If the frontmatter of a page refuses the edit, Kimün does not change that page. `wiki check` reports `missing_source` on it.

## Amendment, 2026-12-03: the declaration follows a move

Before this amendment, a move of the sources folder left `.kimun/wiki.toml` naming the old folder. The moved sources lost their protection, and `wiki check` read them as pages. Now the declaration follows a move. The decisions are 8 to 15 of the section "Amendment, 2026-12-03: the declaration follows a move" in `design/plans/2026-12-03-okf-moves-plan.md`.

1. **The four paths follow a move.** When a folder rename or a note rename moves `sources`, `wiki`, `log` or `schema`, core writes the new paths to `.kimun/wiki.toml`. The other paths keep their text. A move that touches none of them does not write the file. (Plan decision 8.)
2. **A move that breaks the declaration is refused.** Core checks the new declaration with `WikiDeclaration::validate` before anything changes on disk. If it is not valid, the rename fails and nothing changes. An example is a move of the wiki folder into the sources folder. (Plan decision 9.)
3. **The write is atomic and comes after the move.** Core writes the file with `system::replace_atomically`, for every caller of `write_wiki_declaration`. If this write fails after the move, the rename still succeeds. The error is logged, and `wiki check` shows the result. (Plan decision 10.)
4. **Hand-typed comments are lost.** Core serializes the file again, as `wiki_configure` does. (Plan decision 11.)
5. **One form for a new path.** A new path takes the form that `wiki init` writes. (Plan decision 12.)
6. **The apps show a notice.** `NoteVault::rename_entry` says which keys changed. The shared frontend logic turns that into one notice, and the terminal app and the desktop app show it in their footer flash. The text is `Updated .kimun/wiki.toml to follow the move: <key> is now <path>.` Clauses for more than one key are joined with a comma, in the order sources, wiki, log, schema. (Plan decision 13.)
7. **The schema note is not rewritten.** It is a note that the user owns, and its text can still name an old folder. (Plan decision 14.)
8. **Automated renames keep their rules.** Source protection still refuses an automated move of the sources folder. An automated rename of the log or the schema note, or of a wiki folder that does not hold the sources folder, updates the declaration too. Only the apps show the notice. (Plan decision 15.)

A vault with no declaration, or with one that does not parse, behaves as before.

## Amendment, 2026-12-03: review fixes

A review of the OKF work found three gaps. The plan is `design/plans/2026-12-03-okf-review-fixes-plan.md`.

1. **A source attachment follows a rename.** A rename or a move of one attachment in the sources folder, such as a PDF or an image, rewrites the `resource` entries of the wiki pages that cite it. It uses the same scan, rewrite, lock, backup and index rules as a folder move.
2. **A hand-written index note gets a backup.** Before an index run replaces or removes an existing `index.md`, core backs it up. A file with the exact shape that Kimün writes gets no backup. The vault's backup switch still applies. This narrows the rule that no backup is made of a generated file.
3. **One function decides what a wiki page is.** The regroup and the implicit properties of the search index both call it. The search index no longer tags the declared log note or schema note as `kind = wiki`.

The wiki's `index.md` notes are called index notes, because "Index file" names the search database.
