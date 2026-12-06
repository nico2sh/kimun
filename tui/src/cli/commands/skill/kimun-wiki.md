---
name: kimun-wiki
description: Use when the vault is a wiki and the user asks to save a source, update the wiki, answer from it, or check it.
---

# Kimün wiki

A wiki is a set of notes that you write and keep up to date. The user adds sources, which are raw notes such as saved web pages. You read each source and write wiki pages from it. Kimün protects the sources and checks the facts. You do the work that needs judgment.

The wiki uses the Open Knowledge Format (OKF) v0.3, an open format for a folder of Markdown pages. Other tools can read the wiki folder without Kimün. So every page must follow the format in "Write a page".

Each step below names the MCP tool first and the command second. Use whichever your app has. The MCP tools rewrite the index notes after each change. The command line does not, so see "Index notes".

## Start

1. Call `vault_info`. Read the lines that start with `wiki`.
2. If it says `wiki: not declared`, the vault is not a wiki. Tell the user to run `kimun wiki init`, and stop. Do not run it unasked.
3. If it says `wiki: declaration error`, tell the user the message, and stop.
4. Otherwise note the folders: `wiki sources`, `wiki pages`, `wiki log`, `wiki schema`, and `wiki required properties`. The defaults are `/wiki/sources`, `/wiki`, `/wiki/log` and `/wiki/schema`.
5. Read the schema note with `show_note`. It holds the rules of this wiki, and it can differ from this skill. When they differ, follow the schema note.

Do not change the schema note unless the user asks.

## Write a page

Every wiki page starts with a YAML frontmatter block. A TOML block (`+++`) does not work. This page is `/wiki/spaced-repetition.md`:

```
---
type: Concept
title: Spaced repetition
description: Reviewing at growing intervals beats cramming for long-term recall.
tags: [learning, memory]
generated: { by: claude-code/opus-5.5, at: 2026-12-03T10:00:00Z }
sources:
  - resource: sources/wozniak-supermemo.md
    id: wozniak-supermemo
keywords: [srs, anki]
questions: [what interval works best?]
---
# Spaced repetition

Reviews at growing intervals keep a memory longer.[^wozniak-supermemo] See also [forgetting curve](forgetting-curve.md).

[^wozniak-supermemo]: Wozniak on SuperMemo.
```

- `type` is required on every page. It is free text that says what the page is about, such as `Concept`, `Person`, `Project` or `Topic`.
- `title` is the name of the page. Without it, tools show the file name.
- `description` is one sentence that says what the page covers. The index notes and the catalogue show it. Keep it under 200 characters.
- `generated` says who changed the page last, and when. The MCP tools write it for you, with `by: mcp`. With the command line, write it each time you create or change a page. There `by` is `<producer>/<version>`, such as `claude-code/opus-5.5`. `at` is the current time in ISO 8601 with an offset, such as `2026-12-03T10:00:00Z`. If you do not know the exact time with its offset, write the date alone, for example `at: 2026-12-03`.
- `sources` is a list of entries. Each entry has a `resource`, the path of a source note relative to the page, and an `id`. Use the file name of the source without its extension as the `id`. If another entry of the page has that id, add `-2`, then `-3`. From a page in a subfolder, the path starts with `../`.
- Cite a source in the text with a footnote whose label is the id, such as `[^wozniak-supermemo]`. At the end of the page, define the footnote with the name of the source.
- `keywords`, `questions` and `entities` are optional. They help search find the page.
- Link pages with Markdown links and paths relative to the page, such as `[forgetting curve](forgetting-curve.md)`. Never write a wikilink in a wiki page. Other tools cannot follow it.
- A path in a wiki page never starts with `/`.
- Never name a page `index` or `log`. Kimün owns those names.

The required properties of this wiki are in `vault_info`. A page needs each of them. A group page and a parent page need no `sources`.

`create_note`, `append_note`, `overwrite_note` and `replace_in_note` write `generated` on a wiki page for you, so the stamp reads `by: mcp`. Kimün has no tool that writes `sources`, and `set_property` cannot write a list of entries or a map. Write `sources` as text:

- For a new page, put it in the text of `create_note`.
- For a page that exists, change the lines with `replace_in_note`. This is the way to edit an existing page.

If someone changed a page outside these tools, for example by hand in the editor, Kimün refuses to overwrite or delete it. Then do not rewrite it: revise it in small steps with `replace_in_note`. On such a page, `replace_in_note` keeps the old stamp, so the page stays protected.

To add a `sources` entry to a page that exists, replace the `id:` line of the last entry. Copy that line exactly as it is written in the page, quotes included. Kimün writes its values in quotes each time it rewrites a `sources` list, so the line may read `id: "wozniak-supermemo"`. The text to replace must match the line character for character. The new text is that same line, then a new `- resource:` line and a new `id:` line. Keep the indentation: two spaces before `- resource:`, and four spaces before `id:`. For the page in the example, replace this text:

```
    id: wozniak-supermemo
```

with this text:

```
    id: wozniak-supermemo
  - resource: sources/ebbinghaus-memory.md
    id: ebbinghaus-memory
```

Then call `wiki_check` (`kimun wiki check`). It names an entry that does not parse or that names no note.

Put quotes around a value that has a colon and a space, such as `description: "Mites: how to count them"`. Without the quotes, the frontmatter does not parse.

If a file name has a space, write it as `%20` in a Markdown link, such as `[my page](my%20page.md)`. Kimün decodes the link before it looks for the note. A file name that holds a `%` followed by two hex digits needs `%25` for the `%`.

## Ingest a source

1. Get the source into the sources folder.
   - For a web page, call `wiki_clip` with the https address (`kimun wiki clip URL`). It saves the page and gives the path. See "Save a web page".
   - For text the user gave you, call `create_note` in the sources folder. Then call `wiki_stamp` (`kimun wiki stamp`). It adds `content_hash` and `ingested_at`.
2. Read the whole source with `show_note`. If the source is long, list its headings with `get_chunks` and an empty `section`. Then read it one section at a time.
3. Find the pages that the source touches. Use `wiki_catalogue` (`kimun wiki catalogue`) and `search_notes`.
4. Update those pages. If a concept has no page, create one in the wiki folder. Follow "Write a page".
5. On every page that you touch, add a `sources` entry for the source and cite it with a footnote. Then set `generated` to the current time.
6. Link each new page from a parent page, so that it is not an orphan. A link from an `index.md` file or from the log does not count.
7. Add one entry to the log. See "Write to the log".
8. Call `wiki_check` and fix what it names. See "Check the wiki".

With the command line, text that starts with `---` must come from standard input, as in `printf '...' | kimun note create PATH`. The command reads such text as a flag otherwise. To list a folder, use `kimun notes --path /wiki/sources/`, with the slashes.

Give each wiki page a name that differs from every source name. Then a search by name finds one note only.

## Index notes

Kimün writes an `index.md` file in the wiki folder and in each subfolder that holds pages. Never create or edit one. Each Kimün MCP note tool rewrites the index notes after it changes a note in the wiki folder.

These changes do not rewrite the index notes: the `kimun note` commands, a save in the Kimün editor, the file actions of the Kimün apps such as new, rename, move and delete, and a change by hand or with another tool. If you work with the command line, run `kimun wiki index` once at the end of your work. After other such changes, call `wiki_index` (`kimun wiki index`).

## Write to the log

The log note is the `wiki log` of `vault_info`. It has no frontmatter. Each day has a heading `## YYYY-MM-DD`, and the newest day comes first. Each entry is one bullet that starts with `*`. It says what you did, the source, the pages you touched, and the main finding. Link the source and the pages with Markdown links, with paths relative to the log.

`vault_info` gives today's date. Add the entry with `replace_in_note`:

- If the log has today's heading, replace `## 2026-12-03` with `## 2026-12-03`, an empty line, and your bullet. The new bullet is then the first one under the heading.
- If today's heading is missing, find the newest heading, such as `## 2026-12-01`. Replace it with today's heading, an empty line, your bullet, an empty line, and the old heading.
- If the log has no date heading at all, add today's heading and your bullet with `append_note`.

```
## 2026-12-03

* Ingest of [Wozniak on SuperMemo](sources/wozniak-supermemo.md). Created [spaced repetition](spaced-repetition.md). Reviews at growing intervals beat cramming.
```

## Save a web page

`wiki_clip` saves one page as a source note. The note name is the date and the title. The note has the properties `source_url`, `ingested_at`, `content_type`, and `content_hash`, and its first heading is the page title.

- It takes https addresses only. It refuses addresses on private or local networks, such as `localhost` and `192.168.1.5`.
- It takes HTML, Markdown, and plain text. It refuses PDF files and other kinds.
- The page can have at most 20 MB, and an HTML page at most 2 MB.
- It does not run JavaScript. A page that needs a login, or that builds its text with a script, gives little or no content.

If a clip fails, tell the user the message and the reason. Do not try the same address again. Some pages need a login or a script, and some sites refuse automated requests. In these cases, ask the user to paste the text. Save it as a source with `create_note`.

The result tells you how many words the page has. If it has a `Warning` line, the page is very short. It is usually a login page or a block page. Tell the user, and do not ingest the page unless the user says to.

A second clip of the same address makes a second note with the ending `_0`. Before you clip, call `list_notes` on the sources folder. If the page is already there, use that note.

## Never edit a source

Kimün refuses to overwrite, replace, append to, move, rename, or delete a note in the sources folder. The message names the note and `.kimun/wiki.toml`. If you see it, do not look for a way around it. Tell the user. If a source is wrong, save a corrected copy as a new source and say which one replaces the old one.

## Answer a question

1. For a question about a time, call `search_notes` with a date range first. If the question also names a topic, read the catalogue too.
2. Call `wiki_catalogue` (`kimun wiki catalogue`). It gives each page with its title, type, and description. A wiki with groups and more pages than the limit gives an overview of groups. A flat wiki never does. It gives the first pages and ends with `N of M pages shown`. If it gives an overview of groups, pick a group and call it again with `group` (`--group FOLDER`). Give the full folder path from the overview line, such as `/wiki/bees`.
3. Read the pages that fit with `show_note`. Follow their links with `get_outlinks`.
4. Run one search over the whole vault for what the pages do not cover. Call `search_notes` with `queries`: 4 to 10 short variants of the question, each 2 to 6 words, with synonyms, broader and narrower terms, and entity names. If the result starts with `weak: true`, search again with different variants.
5. Read the sources that the pages list only to settle a doubt.
6. Cite each page by its path, such as `/wiki/spaced-repetition.md`.
7. Say which part of the answer comes from a source or an ordinary note.
8. If you find a gap or a mistake, tell the user, and offer to fix the wiki.

For the general method to search and read notes, use the `kimun-ask` skill.

## Check the wiki

Call `wiki_check` (`kimun wiki check`). Each line gives the level, the rule, the note, and a message. If you changed files by hand and not through Kimün, run `kimun workspace reindex` first.

| Rule | Fix |
| --- | --- |
| `orphan` | Link the page from a parent page, or ask the user whether to remove it. |
| `unresolved_link` | Create the missing page, or fix the link. |
| `ambiguous_link` | Rename a note, or write the link as a path relative to the page. |
| `missing_property` | Add the property to the page. If the message says that the frontmatter does not parse, fix the line that it names. |
| `invalid_property` | Fix the value that the message names. Examples are an empty `type`, a `generated` with no `by`, and an `at` that is not a date or a time. |
| `missing_source` | Fix the `resource` of the entry, or save the source. Kimün rewrites the `resource` of the pages that cite a renamed or moved source. A page that refuses the edit keeps the old path. |
| `source_modified` | A source changed after it was saved. Tell the user. Read the new text and update the pages that cite it. |
| `stale_page` | A source is newer than the page. Read the source, update the page, and set `generated` to the current time. |
| `stale_index` | An `index.md` file does not match the pages. Call `wiki_index` (`kimun wiki index`). |
| `log_name` | The log note must be named `log`. Tell the user to rename the log note to `log` in Kimün. Kimün then updates `.kimun/wiki.toml`. When the file was renamed outside Kimün, tell the user to change `log` in `.kimun/wiki.toml` by hand. |
| `wikilink_in_wiki` | This is information only. Replace the wikilink with a Markdown link and a relative path. |
| `sources_outside_wiki` | This is information only. The sources folder is outside the wiki folder, so a copy of the wiki folder misses them. Tell the user. |
| `unstamped` | This is information only. Call `wiki_stamp` for a source that you trust. |
| `catalogue_too_large` | This is information only. A group has more than 200 pages. See "Regroup the wiki". |
| `long_description` | This is information only. Shorten the description to 200 characters or fewer. |
| `missing_group_page` | This is information only. Create the group page, or add a `description` to it. See "Regroup the wiki". |

The check cannot find these problems. When you check, look for these:

- Two pages that contradict each other.
- A claim that the cited sources do not support.
- A claim that is out of date.
- A topic that the sources cover and the wiki covers too thinly.

Fix what you can, and set `generated` on each page that you change. Report the rest to the user, with the page paths. Add an entry to the log for each check that led to changes.

## Regroup the wiki

A wiki of up to 200 pages is one flat list. A larger wiki is split into groups. A group is a subfolder of the wiki folder. A group page is the note `/wiki/FOLDER/FOLDER`. It has `type`, `description` and `generated`, and it links to each page of its group. A parent page is a wiki page directly at the top of the wiki folder that links at least one group page. It needs no `sources`, and it never gets an orphan finding.

For a `catalogue_too_large` finding, regroup the wiki:

1. Read the catalogue. For a group, call `wiki_catalogue` with the group and a `limit` larger than the page count of the group. Then the list holds every page of the group, and the regroup covers each one. Propose the folders and a description for each one to the user. Wait for the user to agree.
2. Call `move_note` for each page that changes folder. Links to a moved page keep working. Kimün also rewrites the `resource` paths of the moved page, so its sources stay correct.
3. Call `create_note` for each group page. Give it `type`, `description` and `generated`, and link each page of its group with a Markdown link.

Rules:

- Folders never nest. A group is one folder below the wiki folder.
- Never delete an old group page. If a split replaces it, move it to the top of the wiki. It stays there as a parent page.
- Never name a group page like a note that exists elsewhere in the vault. A regroup refuses such a folder, because the links to that note then become ambiguous.
- Never merge groups back unless the user asks.
- Move pages one at a time, so the links to each page keep working. A move of a whole folder keeps the `resource` paths correct. It does not rewrite the links to the pages in it, and it does not refresh the index notes. After you move a folder that holds pages, call `wiki_index` (`kimun wiki index`).
- After the first regroup, put each new page in the folder of its topic. Link it from the group page.

## Report

At the end of each task, tell the user which pages you created or changed, which sources you saved, and which problems are still open.
