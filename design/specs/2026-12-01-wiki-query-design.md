# Questions against the wiki: design

Date: 2026-12-01. Status: agreed in a design session, not built.

This design builds on ADR 0068 and ADR 0067. It changes how a model answers a question in a vault with a wiki, on the agent connector and in Ask. ADR 0068 has an amendment of 2026-12-01 for the catalogue, and ADR 0067 has one for the regroup action.

## Intent

In the method of Karpathy, a model answers a question from the wiki. It reads the list of pages, picks the pages that fit, reads them, and cites them. The list of pages lets the model find notes by what they cover, not by the exact words of the question. This matters most where no semantic search exists. The agent connector works with no Kimün server, so there the only other search is a search by words.

Today the skill reads the catalogue but never searches the notes outside the wiki. Ask searches the whole vault but never reads the catalogue. The catalogue also has a fixed size cap, so a large wiki hides pages from it.

## Facts that shaped the design

- Ask runs only with a full server, which has an embedder and an LLM. Ask always has semantic search. A gain for a vault without semantic search is a gain for the agent connector only.
- No `index.md` exists. The **Wiki catalogue** is built on each call from the title, `summary` and `type` of each page (ADR 0068, decision 10). The `summary` of a page is its index entry.
- The wiki ingest prompt in the server says "Add each new page to the index". That index does not exist, so the model invents a note or skips the step.
- The MCP tool `wiki_catalogue` returns 200 entries by default. Nothing limits the length of a summary.
- The server never reads vault files. Each Ask tool reads the vector store of the server. The server cannot build the catalogue.
- A rename in core rewrites every link to the moved note and backs up each note that it changes.

## Goals

- The skill answers from the wiki first and from the rest of the vault second.
- The catalogue stays useful as the wiki grows past the cap.
- For a question about a whole topic, Ask can read the catalogue.
- The ingest prompt stops asking for an index note.

## Non-goals

- Ask with an LLM and no embedder. It needs a store of note text on the server, or Ask tools that run in the app. It is an open item.
- A stored index note.
- Groups from the `type` property.
- Nested groups.

## Anti-goals

- The catalogue must never drift from the pages. It stays generated.
- Ask must never prefer wiki pages in its first search. The search covers the whole vault, as in the vault context design.
- Kimün must never move a page without a confirmation from the user or a call by the agent.

## Decisions

### The skill and the MCP flow

1. The connector is the main target. Ask is a second target with its own reason: a page summary covers a whole topic. If no single chunk matches a question about a topic well, the summary can still lead to the page.
2. The skill reads the catalogue first and picks the pages. It reads them and follows their links.
3. Then it runs one search over the whole vault for what the pages do not cover. If a server is present, it uses `semantic_search`. If not, it uses `search_notes`.
4. It reads the sources that the pages list only to settle a doubt.
5. A question about a time goes to `search_notes` with a date range first. The date of a page is the date of its last change, not the date of its subject. If the question also names a topic, the skill then reads the catalogue.
6. The skill cites `[[page]]`. If the name is not unique, it writes the full path in the link, as in `[[/wiki/bees]]`.
7. The skill says which part of the answer comes from a source or an ordinary note. Nothing else shows that to the user of an agent.

### The catalogue

8. The catalogue shows at most 200 entries.
9. Each summary is cut at 200 characters in the catalogue. The page keeps its full text.
10. A cut list says how many entries it shows, as in "200 of 340 pages shown".
11. A **Catalogue group** is the pages of one subfolder of the wiki folder. The pages at the top of the wiki folder form one more group.
12. A wiki that fits under the cap gives one flat list, as today. A larger wiki gives an overview, and a second call with a group name gives the entries of that group. No setting controls this.
13. The overview shows each group with the summary of its group page and its page count. A group with no group page, and the top of the wiki, show the titles of a few pages instead.
14. The entries of a group do not list its group page, because the overview already showed its summary.
15. If one group is over the cap, the call gives its first 200 entries and the count. The model then searches inside that folder.

### Group pages

16. A **Group page** heads each subfolder. It has the same name as the folder and lives in it, as in `/wiki/bees-biology/bees-biology.md`. A fixed name such as `_group.md` was rejected, because with it, every link to a group page needs a full path.
17. Its `summary` says what the group holds, and its text links each page of the group. Those links also keep the pages of the group from being orphans.
18. A group page needs `summary` and `updated` only. It has no sources, so `sources` is not required, and the stale rule never marks it.
19. A group summary is written by hand, so it can drift. An ingest that adds a page to a group adds a link to it on the group page. If the topic of the group changes, the model updates the summary.
20. `wiki check` reports a subfolder with no group page, and a group page with no `summary`, as info findings.
21. A group summary does not live in `.kimun/wiki.toml`, which holds machine rules only. Core does not build it, because core makes no model call.

### Regroup

22. A wiki starts flat. A **Regroup** moves pages into subfolders by topic.
23. `wiki check` reports a new info finding, `catalogue_too_large`, for each group with more pages than the cap. The top of a flat wiki counts as one group.
24. The lint run reads the finding and proposes a regroup. A flat wiki splits into subfolders. A subfolder that is too large splits into sibling subfolders, for example `bees` into `bees-biology` and `bees-keeping`. Folders never nest.
25. A new action kind, `regroup`, holds the full map of pages to folders as one item, with a summary for each new folder. Core refuses a map with a new folder that has no summary. The card shows a line such as "move 212 pages into 9 folders", with a list that the user can open. One confirmation runs every move through the rename of core and creates a group page for each new folder.
26. In a split, the old group page moves to the top of the wiki and becomes a parent page that links the new group pages. The regroup item gives it a new summary. Its links keep working, and it is never deleted. The empty folder is then removed.
27. The card says how many notes outside the wiki change. A move rewrites a link in such a note in two cases only: the link names a full path, or the name is not unique.
28. Kimün never merges groups back. A wiki that shrinks under the cap keeps its folders.
29. The agent connector runs a regroup with `move_note` for each page and `create_note` for each group page. It has no 15-item limit.

### The schema note and the ingest prompt

30. The default schema note that `wiki init` writes says where a page goes. While the wiki has no subfolders, each page goes at the top. When it has subfolders, each page goes in the subfolder of its topic, with a link on the group page.
31. The ingest prompt drops "Add each new page to the index". It says to write a `summary` that names what the page covers, and to follow the schema note on where a page goes.
32. `wiki check` reports a summary over 200 characters as an info finding. The lint run can then propose a shorter one.

### Ask

33. Ask keeps its first semantic search over the whole vault.
34. The app builds the catalogue and sends it with the vault context, once for each thread. The request has a size cap, as the schema text has.
35. The server never puts the catalogue in the prompt. It offers it through a `wiki_catalogue` tool, with the same group behavior as the skill.
36. No rule tells the model to read the catalogue first. The model decides whether the question needs the tool.
37. Ask keeps the rule that the model never labels the origin of a claim. The Sources view shows the role of each note, and the app knows the role for certain.
38. Ask keeps its `[n]` citations, because the Sources view maps each number to a note.

## Open items

- Ask without an embedder.
- The number of page titles that the overview shows for a group with no group page.
- The size cap of the catalogue in the vault context.

## Documents

- `CONTEXT.md` has the terms Wiki catalogue, Catalogue group, Group page and Regroup.
- The skill `kimun-wiki` gets the new answer method and the regroup section.
- The wiki page of the user docs describes groups, group pages, the new findings and the regroup card.

## Amendment, 2026-12-01: changes after the code review

A review of the build found results that were wrong without a warning. These changes fix them. Each one replaces or extends the decision it names.

1. The open items are settled. The overview shows 5 titles for a group with no group page. The vault context carries at most 1,000 catalogue entries, with each summary already cut.
2. A flat wiki never gets an overview. A call without a group gives the overview only for pages in two or more groups. The top of the wiki counts as one group. Any other call gives the first pages up to the limit, and the total. This extends decision 12.
3. A **Parent page** is a wiki page at the top of the wiki folder. It links at least one group page. Like a group page, it needs only `summary` and `updated`, and it never gets an orphan finding. A split leaves the old group page at the top as a parent page. This extends decisions 18 and 26.
4. A regroup refuses a folder whose group page name another note already uses anywhere in the vault. Without this rule, every link by that name becomes ambiguous. This extends decision 25.
5. The regroup card also lists the summary that each group page gets, and the move of the old group page in a split. Before, the card showed only the page moves. This extends decision 25.
6. After a confirmed action runs in a thread, the next question builds the vault context again. Decision 34 builds it once for each thread. But a confirmed action can change the pages of the catalogue.
7. The app does not always send the pages of every group. For such a group, the Ask tool says so and tells the model to search inside the folder. A group that was sent in part says how many of its pages it lists. This extends decision 35.
8. The skill, the MCP tool and the command line take a group as its full folder path, such as `/wiki/bees`. The overview line shows that path.

## Amendment, 2026-12-03: OKF field names

The wiki now uses the Open Knowledge Format (OKF) v0.3. The design is in `design/specs/2026-12-03-okf-wiki-design.md`, and ADR 0068 has a matching amendment. These changes apply to this design:

1. The `description` property replaces `summary` everywhere in this design. It is the one-sentence entry of a page in the catalogue, in the overview of a group, and in the index files. The 200-character cap stays.
2. The `long_summary` rule is renamed `long_description`. It is still an info finding, and the lint run can still propose a shorter description. This changes decision 32.
3. A group page and a parent page need `type`, `description` and `generated`, and no `sources`. This replaces decision 18 and item 3 of the amendment of 2026-12-01, where they needed `summary` and `updated`.
4. "No `index.md` exists" no longer holds. Kimün writes an `index.md` in each wiki folder that holds pages. The catalogue stays, built from the same page data.
