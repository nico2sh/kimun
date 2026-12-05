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
