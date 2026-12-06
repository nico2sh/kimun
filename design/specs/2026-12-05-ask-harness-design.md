# Ask as a note knowledge harness: design

Date: 2026-12-05

Status: agreed in a design interview. No code is written. The decision record is `design/adr/0073-ask-is-a-harness-that-proposes-every-change-and-can-undo-a-group.md`.

## Goal

Ask can answer questions, run a lint, and ingest a web page or a note. The goal is that Ask also creates notes from other sources, changes the vault, and works in any vault. It must do this without taking control away from the user.

## Starting point

This is what Ask does today. The source is the design review of 2026-12-05.

- Read tools: `search`, `read`, `journal`, `related`, `list_date_keys`, `wiki_catalogue`.
- Write tools: `propose_action` with 11 kinds, and `write_card`. Nothing runs before the user confirms, except `write_card` and the Saved answer.
- Ingest takes a web page of type HTML, Markdown, or text, or a note. The source text is cut at 30,000 characters.
- A turn stops at 6 tool rounds, 8 note reads, and about 60k tokens of tool output.
- The terminal app has no diff view and no undo. The only recovery is the 30-day backup folder.
- The MCP server has delete, overwrite, replace, journal, and show tools that Ask lacks.

## Decisions

The numbers are the questions of the interview.

### Approval and safety

- Q1. Ask proposes each change as a reviewable diff. It applies the change only after the user confirms. A group can be confirmed together, and the last confirmed group can be undone.
- Q2. Ask can create, edit, move, rename, and delete notes anywhere in the vault. All of it goes through the confirm step. A delete always needs its own explicit confirmation, even inside a confirmed group.
- Q6. Ask never applies a diff to text that changed after the proposal. It reads the note again and proposes again.
- Q8. A move or rename shows the link fixes in other notes in the same diff.
- Q19. Undo restores each changed note from its backup. It deletes the notes that the group created. It refuses a note that the user edited after the group ran, lists that note, and restores the rest.

### Sources

- Q3. The first sources are a web page, a text or Markdown file, and pasted text. PDFs, images, and audio come later.
- Q11. A pasted text is not a special source type. It is part of a normal request, such as "create a note summarizing this: <text>".
- Q16. A note made from pasted text records `source: pasted` and the date. It skips the inbox and the ingest steps unless the user asks for them. In a wiki vault, the user can say "ingest this" to run the full ingest.
- Q17. The composer accepts several lines. A long paste shows as a short chip such as "pasted 2,400 characters". This reverses the non-goal in `design/specs/2026-12-01-ask-view-layout-design.md`.
- Q18. Core reads plain text and Markdown files, by path or by drop. A PDF, an image, or another binary file gets a clear message that Ask reads text and Markdown only. PDF support was removed from this effort on 2026-12-05. It can return in a later ADR.
- Q7. A note made from a source records where it came from (URL or file name) and the date, in note properties. This works in every vault.
- Q9. Before Ask creates a note from a source, it searches for an existing note on the same source or topic. If it finds one, it asks the user to append, merge, or create anyway.
- Q10. Ask splits a long source and processes it in parts. It reports what it covered and what it skipped. When it did not read all of a source, it never says that it did.

### Tools and loop

- Q5. Ask and the MCP server share one set of note operations in core. Ask adds approval. Ask therefore gains every MCP ability, which includes overwrite, replace, delete, and journal append.
- Q12. After a group runs, Ask returns each result to the model. The model can then continue with the next step, for example the links that point to a new note. Every new write needs a new confirmation.
- Q14. Chat turns keep the current limits. A task mode has higher limits. It shows an estimated cost, and the user approves it before it starts.
- Q15. Ask can append text to today's journal entry. It uses the same confirm step.
- Q4. When the user sends a message, Ask runs. At no other time does it run. Background jobs are out of scope.
- Q20. Semantic search is out of scope. Fused text search and cards cover related notes. If real use shows missed results, the team revisits this.

### Zones: wiki and general vault

- Q21. The vault has three zones. Sources are read-only. The wiki belongs to the AI. The rest belongs to the user. Every proposal card names the zone of its target.
- Q22. Ask writes to the wiki only for ingest, lint, and answers that the user files into the wiki. Plain "create a note" and "log this" requests go to the general vault. In an unclear case, Ask picks a zone, names it on the card, and the user can switch it before confirming.
- A phrase such as "add this note to the wiki" counts as an ingest request. Ask copies the note into the sources folder, and the original stays unchanged. Today only the typed command starts an ingest, so the model needs a way to start one.
- Q13. Every Ask ability works in a vault with no wiki declaration. Wiki features stay optional.
- Q23. A wiki page that the user edited by hand counts as the user's page. Ask proposes small revisions to it and never regenerates the whole page. This needs a way to detect an edit.
- Q24. Wiki changes keep the same confirm step as all other changes. The team revisits this after real use.
- Q25. In a wiki vault, Save answer offers two targets: a plain note, or a wiki page with citations.

## Gaps and order of work

Each gap has a likelihood, an impact, a cost, and a verdict. The cost figures are estimates and include tests.

1. Delete, overwrite, and journal writes are missing. Common. The user must leave Ask. One feature, about 300 lines. Fix.
2. No diff view. Common. The user approves a change that the card only half shows. UI in both frontends, about 400 lines. Fix.
3. No undo for a group. Occasional. A bad group costs manual recovery. Core record plus both UIs, about 400 lines. Fix.
4. Sources are limited to web pages and notes. Common. Ask refuses a text file and pasted text. A core file reader plus Ask input, about 150 lines. Fix. PDF is out of scope.
5. The composer has one line. Common once paste works. Long pastes are unusable. UI in both frontends, about 200 lines. Fix, together with gap 4.
6. A plain vault gets only a summary note from ingest. Common. The result is thin. One feature, about 250 lines. Fix.
7. The model cannot chain steps. Common for multi-step requests. The user repeats the request. Agent loop, shared by all Ask features, about 400 lines. Fix with care, before gap 8.
8. The turn limits block bulk jobs. Occasional. A job stops half done. Task mode, about 500 lines. Fix after gap 7.
9. No duplicate check. Occasional. A second note on the same topic. About 150 lines. Fix.
9a. The cut of a long source is invisible to the user. Occasional. The user believes the whole source was read. About 60 lines in both frontends, and it grows into the split-and-report work of Q10. Fix early, because it is small.
10. The new overwrite and delete actions need a stale-text guard. Rare today, common once they exist. A newer edit is overwritten. About 100 lines, inside the new actions. Build it into gap 1. The existing actions need no change.
11. Wiki pages edited by hand are not protected. Occasional. A later ingest can drop a user edit. Core only, about 150 lines. Fix.
12. The model cannot start an ingest from natural language. Common. The user must know the typed command. Small, inside the routing work. Fix.

## Findings of the open checks

The checks ran on 2026-12-05. They only read code.

1. Hand-edit detection does not exist. A wiki page has `generated: {by, at}`, which core sets after each action (`stamp_after_action` in `core/src/vault_actions.rs`). It has no content hash. Only sources have a `content_hash`. Editing a page in the editor does not change `generated`. Fix: core stores a hash of the page next to `generated` each time it writes the page. A revise or regenerate action compares the hash first. A page that fails the comparison counts as the user's page (Q23).
2. The existing actions are safe against stale text. `ReviseNote` needs its exact span to match once. `CreateNote` fails if the note exists. Append, `SetProperty`, `AddToList`, and `RemoveProperty` work on current state. `RenameNote` fails if the source is missing. No action carries the text as the model saw it. The new overwrite and delete actions must carry a hash of that text and refuse on a mismatch (Q6, gap 10).
3. The 30,000 character cut (`IngestSource::capped` in `tui/src/agent/context.rs`) sets `truncated`. The prompt tells the model that only the first 30,000 characters are shown. Nothing in `tui/src/ask` tells the user. Fix: show one line on the Ask card, such as "Read the first 30,000 of 82,000 characters" (Q10, gap 9a).

## Out of scope

Background jobs, PDF, image and audio sources, OCR, semantic search, saved conversations, and auto-apply without confirmation.

## Amendment, 2026-12-05: pasted block and commands

With a pasted block in the composer (a paste of more than 500 characters, shown as a chip), the typed text is always sent as a question. A typed `ingest <arg>` or `lint` does not run. Without a block, command parsing is unchanged.

Why: Q16 lets the user say "ingest this" about pasted text. That request must reach the model together with the pasted block. If the typed text were parsed as a command, `ingest this` would become an ingest of a note named "this" and fail, and the pasted text would not take part.

The pasted blocks follow the limits of an ingest source: the model gets at most 30,000 characters of them in all (the blocks in order, the block that crosses the limit cut, the rest dropped), the prompt says so with the source's cut line, and the answer shows the coverage line ("Read the first 30,000 of 40,000 characters"). The turn title keeps the full count of each chip. The conversation history sends an earlier turn's title, not its pasted text, with one fixed sentence that says the pasted text is not available any more and that the model must ask the user to paste it again.

## Amendment, 2026-12-05: a long source in parts

Q10 is built as follows. `split_source` cuts a source of more than 30,000 characters into parts of at most 30,000 characters: at the last paragraph end that fits, else at the last sentence or line end, else at a character. A paragraph, sentence or line end counts only in the second half of a part, so the blank line after a saved source's heading never makes a tiny first part. `\r\n` counts as a line break. Only the whitespace at a cut is dropped. A source of at most 30,000 characters is one part and reads exactly as before. The saved source stays one note; the follow-up reads that note, frontmatter included, so the first part counts Kimün's properties.

- Each part is its own follow-up turn (`Ingest <name>: part 2 of 3` from the second part on) with its own card. The line under the answer is `Part 2 of 3`.
- The next part starts once the user decided on the card of the part before: after a confirmed group ran (whatever its outcome), after a dismiss, or at once when the answer brought no card. A dismissed part is the user's choice about that part, so the next part still starts.
- A question typed after a part, or a clear, stops the parts that remain: a part continues only while its turn is the last turn of the thread. A failed part stops them too; a regenerate of that part goes on from there.
- The prompt of a part names it (`This is part 2 of 3 of the source.`), and from the second part on says the earlier parts were processed, so the model links to and extends the notes that exist. The same sentence serves a wiki and a plain vault.
- The results of a confirmed part are not passed to the next part as `prior_results`. A wiki's catalogue is rebuilt after a confirmed group and lists the new pages, and the history holds the earlier part's answer. In a vault with no wiki, a part does not know what an earlier part created; the docs tell the user to check the card for a note that already exists.
- At most five parts run. With more, the line reads `Part 2 of 7. Read parts 1 to 5 of 7. Skipped 61,000 characters.`, with the real count of characters after part 5, unrounded, in the number style of the Task 1 line.
