# Wiki docs and the kimun-wiki skill (slice 3) Implementation Plan

**Goal:** Describe the wiki feature that slices 1 and 2 built: one docs page, updates to three docs pages, and a third skill, `kimun-wiki`, that the terminal app can install.

**Source of truth:** ADR 0068, the code, and the output of `kimun wiki <command> --help`. Every fact in the docs and the skill must be checked against the code or a real run before it is written. No text can name a flag, tool, or message that does not exist.

**Out of scope:** the GUI Preferences row and command palette entry named in ADR 0068 item 15. No code for them exists. A new GUI slice must add them, and the docs must not mention them.

**Style:** the docs follow the simple-english rules and the voice of the existing pages under `docs/content/using-kimun/`. The skill follows the style of `skills/kimun-cli/SKILL.md`.

**Decisions made here.** If you disagree with one, change it before Task 1.

1. The skill is embedded in the binary and installed by `kimun skill install`, like the other two. `--only wiki` is added. Cost: about 60 lines of Rust and test changes in `skill.rs`, plus one more equality check in `check-agent-guidance.py`. Without this change, the skill reaches users only through `npx skills add`. Then `kimun skill install` skips it without a message.
2. The skill is one file, `skills/kimun-wiki/SKILL.md`, with no shared source file. The method text for answering questions stays in `kimun-ask`. The wiki skill points to it.
3. The `kimun-cli` skill gets one quick-reference row for each wiki command, in the repository copy and the embedded copy together.
4. The docs page gives recipes for `cron` and for an agent scheduler, as ADR 0068 item 13 promises.

## Task 1: Collect the facts

Run each command on a scratch vault and write the exact output into a notes file in the scratchpad. The notes file is not committed.

- [ ] `kimun wiki init` with and without `--sources` and `--wiki`. Run it twice to see the second output.
- [ ] `kimun wiki check` on a clean wiki, and on a wiki with one finding of each rule. Run it with `--format text`, `json`, and `paths`. Note the exit code of each.
- [ ] `kimun wiki catalogue` with `--limit`. Note the cap message.
- [ ] `kimun wiki stamp` on a source with no hash, on a source with one, and on a source it must skip.
- [ ] `kimun wiki clip` on a real https page, on the same page twice (this makes the `_0` copy), on an `http` address, on a private address, and on a vault with no declaration.
- [ ] Open a clipped note. Write down its properties (`source_url`, `content_type`, `ingested_at`, `content_hash`, title) and its heading.
- [ ] Try to overwrite, replace, move, rename, and delete a source from the CLI. Write down the refusal text.
- [ ] Run `vault_info` through the MCP server for a vault with no wiki, a wiki, and a broken declaration. Write down the wiki lines.
- [ ] List the limits of `wiki clip` from `tui/src/clip/`: https only, public addresses only, 20 MB, 2 MiB of HTML, time limits, redirects, media types, UTF-8.

Report: the notes file path and anything that differs from ADR 0068.

## Task 2: The docs page `wiki.md`

**File:** `docs/content/using-kimun/wiki.md`, weight between `ai-skills` and `ai-mcp-server`. Check the weights of the sibling pages first.

Sections, in this order, each short:

- What a wiki is, in four sentences: sources never change, pages are kept by an AI agent, a schema note holds the rules, Kimün checks the facts.
- Set up: `kimun wiki init`, the files it creates, the default layout, custom folders. `init` never overwrites.
- The declaration file: every key of `.kimun/wiki.toml`, with the default file as a code block.
- Sources are protected: which actions refuse, which do not, and the refusal text. You in the editor and the creation of a source are not refused.
- Save a web page: `kimun wiki clip`, the saved properties, the limits, the error messages, the `_0` copy.
- Check the wiki: the eight rules in a table (name, what it finds, problem or info), the three formats, the exit codes.
- Stamp sources: when and why.
- The catalogue.
- Run the check on a schedule: a `cron` line and one example for an agent scheduler. Use `--format paths` or `json` as the data format. Check that both recipes run.
- Work with an AI agent: the five MCP tools, the `kimun-wiki` skill, and the link to the MCP page.

- [ ] **Step 1:** Write the page from the Task 1 notes.
- [ ] **Step 2:** Run the simple-english self-check on the page: the three longest sentences, and the forbidden-word search from the rules.
- [ ] **Step 3:** If the docs toolchain exists here, build the docs site. The file `docs/config.toml` shows the generator. Report the result, or say that the build did not run. Check that every `@/` link resolves.

## Task 3: Update three docs pages

- [ ] `ai-mcp-server.md`: add the five wiki tools to the Tools list, with one line each, and a line about the wiki lines in `vault_info`. Say that `wiki_clip` is the only tool that reaches the network.
- [ ] `ai-skills.md`: say "three skills", add `kimun-wiki`, add `--only wiki`, and change "both skills" to "all skills" in the install text.
- [ ] `cli.md`: add a short "Wiki" section with one line for each command and a link to the wiki page.

## Task 4: The `kimun-wiki` skill (text)

**File:** `skills/kimun-wiki/SKILL.md`. Frontmatter has `name: kimun-wiki` and a `description` that starts with "Use when" and names the triggers: the vault has a wiki, the user asks to ingest a source, update the wiki, or lint it.

Content, each part short and written as instructions to the agent:

- First step: call `vault_info` (or read `.kimun/wiki.toml` through `kimun wiki check`). If the wiki is not declared, tell the user to run `kimun wiki init` and stop. Do not run it unasked.
- Read the schema note before any write. Its path is in `vault_info`.
- Ingest: save the source with `wiki_clip` or create the source note. Run `wiki_stamp` for a hand-made source. Read the source. Update the pages. Set the required properties. Quote wikilinks in properties. Append a log entry. Run `wiki_check`.
- Never edit a source. When the refusal appears, tell the user and stop.
- Answer a question: read the catalogue (`wiki_catalogue`), read the pages, follow links, cite pages, and point to `kimun-ask` for the search method.
- Lint: run `wiki_check`, fix the problems the rules name, and apply the judgment checks (contradictions, stale claims, thin coverage) that core does not do.
- The limits of `wiki_clip`. When a page is refused, tell the user why.
- A duplicate clip makes a `_0` copy: check the catalogue and the sources folder first.

- [ ] **Step 1:** Write the file. Keep it under 150 lines.
- [ ] **Step 2:** Walk through the skill by hand on a scratch vault with the real tools: one ingest, one question, one lint. Report anything the skill said that the tools did not do.

## Task 5: Embed and install the skill

- [ ] **Step 1 (tests first):** In `tui/src/cli/commands/skill.rs`, add tests that fail now: the embedded wiki skill equals `skills/kimun-wiki/SKILL.md`, `install` into a directory writes three folders, `--only wiki` writes one, and the arguments parse. Update the existing tests that count two skills.
- [ ] **Step 2:** Copy the skill to `tui/src/cli/commands/skill/kimun-wiki.md`, add `SkillName::Wiki`, extend `embedded_skills()` to three entries, and update the help text.
- [ ] **Step 3:** In `.github/scripts/check-agent-guidance.py`, add the check "wiki: `skills/kimun-wiki/SKILL.md` equals the embedded file". Update the module doc and the usage line. Add unit tests in `test_check_agent_guidance.py` (equal passes, different fails).
- [ ] **Step 4:** Add the wiki rows to `skills/kimun-cli/SKILL.md` and to `tui/src/cli/commands/skill/kimun-cli.md`, byte for byte the same.
- [ ] **Step 5:** Run `kimun skill install --dir <scratch>` and read the three folders.

## Task 6: Gates and report

- [ ] Run the seven CI gates, `python3 .github/scripts/check-agent-guidance.py`, and `python3 -m unittest discover -s .github/scripts`.
- [ ] Update the ledger and the memory file for the wiki effort.
- [ ] Report: the files changed, the gates, every doc fact that Task 1 found different from ADR 0068, and anything left out. Do not commit.
