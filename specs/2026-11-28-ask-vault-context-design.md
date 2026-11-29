# The vault context for Ask: design

Date: 2026-11-28. Status: for approval.

This design builds on ADR 0067 and its amendment of 2026-11-28. It is the first part of the Ask tie-in with the wiki. The action cards of ADR 0067 are not part of it.

## Intent

A user who keeps a wiki asks questions in the Ask workspace. Today the model does not know which notes are wiki pages and which are sources. It does not know which pages have a known problem, such as a stale page. The reason for this work is trust. An answer that relies on a stale page must say so.

## Goals

- The app sends a vault context with each question of a wiki vault.
- The model uses it to warn about known problems and about disagreement between a wiki page and a source.
- The Sources view of both frontends shows the role of each note.
- A vault without a wiki sees no change.

## Non-goals

- Action cards, and the six action kinds of ADR 0067.
- A change of what the first search or the tools return. The search covers the whole vault.
- Any rule that prefers wiki pages over other notes.
- A journal role. A journal that feeds the wiki stays with the open item on new folder roles.

## Anti-goals

- The wiki must never narrow the question to wiki pages. A journal entry or any other note stays in scope.
- The model must never label the origin of a claim. The app shows the role, because the app knows it.
- A schema note must never turn off a server rule, such as the citation rule.

## Approaches

The user picked these.

1. Scope: the vault context first, the cards later. The cards need more work and depend most on the choice of the model.
2. Use: the context changes only what the model knows. The other choice, a first search that covers only the wiki folder, hides notes outside it.
3. Wire: structured fields with caps on both sides. The other choice, ready text, puts the prompt wording in the app and gives the shared server nothing to check.
4. Cost of the check: one run for each thread. The other choices were a run for each question, and a stored result that follows note changes.

## Design

### The context

The context has three parts.

- The declaration: the five values of the wiki declaration.
- The schema text: the text of the schema note, cut at 8,000 characters on a line boundary. A short mark says that the text was cut.
- The check summary: the count for each rule, and the first 20 findings with their rule and path. Problems come before information. The findings carry no message text, because a message can quote the text of a note.

If the vault has no declaration, or the declaration has an error, the app sends no context. If the schema note is missing, the context has the declaration and the summary only.

### The app

- The shared logic layer builds the context. It names no UI crate.
- It runs `wiki check` off the UI thread on the first question of a thread, with a limit of two seconds. It reuses the result for the later questions of the thread. A new thread runs the check again.
- If the run is too slow, the thread has no summary. The next thread tries again.
- The request gets one optional field. The server ignores unknown fields, so an older server works as before. A newer server with no field behaves as before.

### The server

- The server defines its own types for the field, as it does for the other request fields.
- It applies the caps again. It drops a finding list beyond 20, and cuts the schema text at 8,000 characters on a line boundary.
- It renders the context into the system prompt of the tool loop. It renders the same text as a block before the question on the single-pass path.
- The prompt tells the model three things. A path under the wiki folder is a wiki page, and a path under the sources folder is a source. When the model relies on a page that has a finding, it says so. When a page and a source disagree, it says so. The server rules win over the schema note.

### The role

- A pure function in the shared logic layer gives the role of a note from its path and the declaration. The roles are wiki page, source, and none.
- The Sources view of the GUI and of the terminal app shows a small word for the first two roles. A note with no role shows nothing.

### Documents

- Add a short section to `docs/content/using-kimun/wiki.md` about Ask and the wiki. Add a line to the server page.
- The glossary has the terms Vault context and Note role.
- ADR 0067 has the amendment.

## Constraints

- Core keeps all vault filesystem work. The logic layer and the frontends read through core.
- Paths use `VaultPath`. Roles follow the case rules of vault paths.
- All seven CI gates and the agent guidance check pass.
- The GUI is tested headless only. A hand check stays with the user.

## Tests

- Logic tests cover these cases:
  - The context for each state of the vault.
  - The cut of the schema text.
  - The cap and the order of the findings.
  - The once-for-each-thread rule.
  - A slow check.
  - The role function.
- Server: the field is optional, the caps hold on the server, and both answer paths put the context in the prompt. A fake model records the prompt.
- Frontends: the badge shows for a wiki page and a source, and shows nothing for another note or for a plain vault.
- Live check: see below.

## The live check

After the build, a seeded vault and three questions test a real model. The vault has a wiki, one stale page, one source that changed after it was saved, and a journal entry. A script asks the three questions through the server. Each question has the answer that the model must give. One question needs the journal entry, to prove that the journal stays in scope. The user runs the script with a real key and reports what the model said. The prompt wording changes only in the server, so a poor result needs no app update.

## Left to the builder

- The names of types and functions.
- The exact wording of the prompt block, inside the rules above.
- The look of the badge, inside the rules of the Sources view.
- The order of the work inside the layers.
