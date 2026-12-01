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
