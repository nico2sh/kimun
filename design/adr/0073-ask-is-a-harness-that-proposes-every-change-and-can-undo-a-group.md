# 0073. Ask is a harness that proposes every change and can undo a group

Date: 2026-12-05

## Status

Accepted. It builds on ADR 0067 (Ask actions) and ADR 0071 (the agent loop runs in the app). It replaces decision 4 of ADR 0067 and the "Out of scope" lines of `design/specs/2026-11-29-ask-wiki-actions-design.md`. The full design is in `design/specs/2026-12-05-ask-harness-design.md`.

## Context

Ask can answer questions, run a lint, and ingest a web page or a note. Its write tools are limited to 11 kinds of proposed action. It cannot delete, overwrite, or write to the journal. The MCP server can do all three.

The owner wants Ask to work on the whole vault, not only to answer. Ask must create notes from many sources, change the vault, and work in a vault with no wiki. The risk is that an agent with more power damages notes that the user wrote.

## Decision

1. The model never writes to the vault by itself. Every change is a proposed action that the user confirms. This includes delete and overwrite, which need their own explicit confirmation inside a group.
2. Every proposed action card shows a diff and the zone of the target: sources, wiki, or general vault.
3. The app records each confirmed Action group with the backup reference of every note it changed. One undo restores those notes, removes the notes that the group created, and refuses a note that the user edited after the group ran.
4. Ask and the MCP server use one set of note operations in core. Ask adds approval on top of that set. It adds no operation that the MCP server lacks, except for operations that only make sense in a thread.
5. After a group runs, Ask returns the result of each action to the model. The model can then propose the next step. Every new write needs a new confirmation.
6. The vault has three zones. Sources are read-only. The wiki belongs to the AI. The rest belongs to the user. A wiki page that the user edited by hand counts as the user's page.
7. Ask writes to the wiki only for ingest, lint, and answers that the user files into the wiki. Plain requests such as "create a note" go to the general vault. In an unclear case, Ask picks a zone, names it on the card, and the user can switch it before confirming.
8. Every Ask ability works in a vault with no wiki declaration. The wiki features stay optional.

## Considered options

- Apply wiki changes at once and rely on undo, because the AI owns that zone. Rejected for now. A looser rule is easy to add later, and a stricter rule is not.
- Give Ask only the operations it has today and add new ones one by one. Rejected. Two tool sets drift apart, and users see different abilities in Ask and in an outside agent.
- Let the model write without confirmation inside the general vault. Rejected. A wrong write there destroys the user's own work.

## Consequences

- Ask gains delete, overwrite, replace, and journal append, all behind the confirm step.
- Core stores a record for each confirmed group. This is a new file or table in the vault's hidden folder, and it needs a retention rule that matches the 30-day backups.
- The agent loop changes. It carries action results into the next round. This is shared code, and the turn limits of ADR 0071 need a task mode for long jobs.
- A hand-edit marker on wiki pages is needed. No such marker exists, because `generated` holds only `by` and `at`. Core must store a hash of the page next to `generated` each time it writes the page. A revise or regenerate action compares that hash first, and a page that fails the comparison counts as the user's page.
- The overwrite and delete actions carry a hash of the text as the model saw it. They refuse to run when the note changed since then. The existing actions need no such guard.
- The word "batch" stays out of the glossary. `CONTEXT.md` rejects it for Action group, because a group stops at the first failure. The undo applies to a confirmed Action group.

## Amendment, 2026-12-05: overwrite is ticked

Decision 1 says that delete and overwrite need their own explicit confirmation inside a group. The spec (Q2), the plan, the amendment of ADR 0067 and the code give that only to delete. A delete item starts unticked, so the user must tick it. An overwrite item starts ticked, like the other kinds.

The reason: a card with one item, "rewrite this note", would otherwise do nothing when the user confirms it. Other guards protect an overwrite. The card shows its diff. The action carries the hash of the text as the model saw it and refuses to run when the note changed. The model must read the note raw before it can propose an overwrite. The action also refuses new text that would drop the frontmatter of the note. The run makes a backup first, and the group undo restores the note.

One write happens without a card: the opt-in retrieval card that the agent loop writes (`write_card`, from an earlier effort). It writes card files in `.kimun/cards/`, never notes, and only when the vault turns the switch on in `.kimun/retrieval.toml`. A task mode turn can write more of them than a chat turn.

## Amendment, 2026-12-05: the group record is not saved yet

The consequences say that core stores a record for each confirmed group in the vault's hidden folder. Core has the functions to save and load that record (`.kimun/last-group.json`), but the app does not write it yet. The record holds the host path of each backup, and `.kimun/` travels with the vault, so a synced vault would carry the paths of one machine. No app reads the record back after a restart either. The app keeps the record of the last group in memory only, so the undo works until the app closes. Undo after a restart stays an open decision.

## Amendment, 2026-12-05: MCP writes use the core action path

The MCP write tools `create_note`, `append_note`, `overwrite_note`, `delete_note`, `rename_note`, `move_note` and `journal` now build a `VaultAction` and apply it through core as actor `mcp`. Every data guard now lives once, in core: a protected source, a page edited by hand, an overwrite that drops the frontmatter block, frontmatter that does not parse, the backup, and the `generated` stamp (`by: mcp`). After a `replace_in_note` on a wiki page, the MCP server also sets that stamp through core, so the tool's own edit does not count as an edit by hand. A page that was already edited by hand before the replace keeps its old stamp, so it stays protected.

`expected_hash` is optional in core. Ask still requires it: its tool layer refuses an overwrite or a delete without one. The MCP server sends none, and core then skips only the check that the note did not change. Decision 4 of ADR 0067 holds: the MCP stays free of approvals and hashes.

The MCP keeps its silent repair of paths. Ask keeps refusing bad paths. Only the data guards are shared.

One exception, which the owner confirmed on 2026-12-05: `create_note` into the wiki sources folder keeps a direct create. Core's create action refuses every path in the sources folder, but the wiki skill saves pasted text as a new source with `create_note`. The direct create still refuses a source that exists.

Accepted changes for MCP users:

- An overwrite or a delete of a missing note says the note was not found. Before, an overwrite created the note.
- `create_note`, and `append_note` on a new or empty note, refuse frontmatter that does not parse.
- An append to a new path in the sources folder, and a move or rename into it, are refused.
