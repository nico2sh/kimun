# Ask wiki actions: design

Date: 2026-11-29
Status: agreed in a design interview on 2026-11-29. Slice 1 has a plan. Slices 2 and 3 do not yet.

## Goal

Ask answers questions today. The Karpathy wiki method has three operations: ingest, query, and lint. Ask only does query. This design lets Ask also ingest sources into a wiki and lint the wiki. It does this without letting the model write by itself.

The method, as the web write-ups describe it: one new source can touch 10 to 15 wiki pages. A good answer can be filed back as a page. Lint finds orphan pages, broken links, contradictions, and stale claims. The original gist is `https://gist.github.com/karpathy/442a6bf555914893e9891c11519de94f`. The write-ups we read are secondary, so treat details as approximate.

## Base

ADR 0067 already decides the core model: the model proposes and the app executes after the user confirms. Nothing in this design changes that. The cards in ADR 0067 are accepted but not built. This design builds them and adds three things: a group of actions confirmed as one unit, a "revise page" action, and the two wiki flows (lint and ingest).

## Decisions

1. **Confirmation.** Ask never writes on its own. Each proposal shows as a card in the Thread with Confirm and Dismiss. There is no auto-apply mode in this version.
2. **Gate.** Wiki-specific actions (clip, stamp, revise page, and the lint and ingest flows) exist only in a vault that declares a wiki in `.kimun/wiki.toml`. Plain note actions work in every vault.
3. **Ingest sources.** A source can be a URL or a note already in the vault. (Text pasted as a source is dropped, see the amendment of 2026-12-01.) The client fetches a URL with the existing clip code and its strict policy, which refuses private addresses. The server never touches the web or the vault.
4. **Group confirmation.** One answer carries one group of up to 15 proposed actions. The Thread shows the group as one card. The user can untick single items. Confirm runs the ticked items in order and stops at the first failure. The card then reports which items ran. If the model reaches the cap, the card says so, and the user can ask Ask to continue.
5. **Source protection.** Every action that Ask runs turns on `protect_sources`, so raw sources are write-once from Ask. Only the clip action writes a new file into the sources folder. Nothing edits an existing source.
6. **Revise page.** A new action replaces one exact text span in a page. The card shows a before and after diff. If the span no longer matches, the action fails. A backup is made before it runs. Overwrite and delete stay out of Ask.
7. **Lint.** Lint is an explicit "Lint wiki" action (a palette entry, and the word "lint" typed in the chat). The client runs `wiki_check`, groups and caps the findings, and sends them with the turn, like the vault context. The model explains the findings, looks for contradictions in pages it reads, and proposes fixes as one group. The server loop gets no client-run tools, so ADR 0065 does not change. ADR 0067 already sends a capped `wiki check` summary in the vault context. Slice 2 decides whether lint reuses that summary or sends a fuller one.
8. **URL ingest flow.** For a URL, the model first proposes a clip card, because a clip writes a file. After the user confirms, the client clips the page and starts a follow-up turn on its own with the saved source path. The model then proposes the wiki updates as a second group, which the user confirms.
9. **Filing an answer back.** In a wiki vault, the model can propose "file this answer as a wiki page" as a create-page card. The existing Save answer flow stays as it is.
10. **Loop limits.** The tool loop keeps 5 rounds and 4 calls per round. One group holds at most 15 actions.
11. **Undo.** There is no undo button. Every confirmed action makes a backup, and the docs say backups are the way back.
12. **Frontends.** One shared proposal model. The TUI ships first and the GUI follows, each after you test it by hand. This reverses ADR 0067 decision 8, which said the GUI card ships first. The amendment records the reason: the TUI has users and the GUI has none yet.

13. **Entry points.** Both frontends offer lint and ingest as a palette entry and a leader leaf, and typing the request in the chat also works. The GUI Ask view adds two buttons, "Lint wiki" and "Ingest". Both buttons appear only in a vault that declares a wiki (decision 2). "Lint wiki" starts a lint turn with one click and runs the same client action as the palette entry. "Ingest" opens a small chooser with one input for a URL or a note name, and a filtered note list (see the GUI amendment, which also changes when the buttons show). It then starts the same flow as a typed request, so a URL goes through the clip card first (decision 8). The buttons belong to the GUI step of slices 2 and 3, because they need lint and ingest to exist. The TUI gets no buttons, and it keeps the palette entry and the leader leaf.

## Wire design (from ADR 0067, plus this design)

- The request field `allow_actions: bool` (default false) turns the proposal tools on. The server ignores unknown fields, so an old server or an old client works as before.
- If `allow_actions` is true, the server adds one tool, `propose_action`, to the tool list. The server parses each call, queues it, and answered with a short result: queued for confirmation, outcome not visible. The model cannot see the outcome of an action in the same turn.
- The answer carries `proposals`, an ordered list. The server drops a proposal whose kind is not allowed, whose path lies in the sources folder, or that is over the cap. When the app runs the action, core applies every rule again. A shared server is not trusted for safety.
- Both answer paths carry `proposals`: the polled job result and the streamed `answer` event.

## Slices

Each slice ends with a review and a green gate. The GUI follows each slice after you test the TUI by hand.

1. **Cards and plain actions (TUI).** The wire design, the group card, and five action kinds: create, append, rename or move, set property, remove property. Plan: `design/plans/2026-11-29-ask-wiki-actions-slice-1-plan.md`.
2. **Lint.** The "Lint wiki" action, the findings sent with the turn, fix groups, and the GUI "Lint wiki" button.
3. **Ingest.** The clip card, the follow-up turn, the "revise page" action, stamp, the file-answer-back card, and the GUI "Ingest" button with its chooser.

## Out of scope

Auto-apply, undo, overwrite and delete from Ask, tools the server calls back into the client, and selecting text inside an answer.

## Open items

- Slice 1 keeps the group state in `tui/src/ask/`, free of drawing code, so the GUI can share it under ADR 0049. When the GUI step starts, make sure that this reuse works.
- Both frontends possibly lack a trail UI. Before slice 2, make sure that it exists, because lint progress needs it.
- ADR 0067 needs an amendment for decisions 4, 5, 6, 8, and 12. The `adr/` directory is outside this worktree, in the main working copy. The slice 1 plan includes the ADR edit as a last task.

## Amendment, 2026-11-30: lint decisions (slice 2)

These decisions came from a second design interview. They settle the open part of decision 7 and change decision 13 and the open items.

1. **Wire.** Lint uses one new optional request field, `lint`. It holds a fresh grouped report with the message of each finding. An older server ignores the field. The thread's cached vault context stays unchanged. When `lint` is present, the server uses it in place of `vault_context.check`, so the prompt never holds two lists of findings. The server adds a lint section to the prompt.
2. **Caps.** The report has the count for every rule, up to 10 findings for each rule, and at most 50 findings in total. It says how many findings were left out, and the answer says so too. A lint run has no "continue". Each run starts fresh. The user fixes findings and runs lint again, and fixed findings drop out of the report.
3. **Fresh check.** Every lint run runs `wiki check` again, off the UI thread, with a limit of 30 seconds. If the check runs out of time or fails, the turn fails with a plain message and nothing goes to the model.
4. **Fixes in slice 2.** The model proposes fixes only for `missing_property` (set the property), `orphan` (append a link to an index page), and `unresolved_link` (create the missing page). For `ambiguous_link`, `source_modified`, `unstamped`, `stale_page`, and "claims the sources do not support", the model only explains. It never sets `updated` to clear `stale_page`, because that hides the problem. These rules get fixes in slice 3, with the "revise page" and stamp actions.
5. **Entry points in the TUI.** A leader leaf `lint wiki` in the `+ask` group, which also shows in the palette. The exact word `lint` (trimmed, any case) in the question box also starts a lint run, but only in a vault with a wiki. In a vault without a wiki, the typed word is a normal question. The leaf in a vault without a wiki fails the turn with the plain message "This vault has no wiki. Lint needs a wiki.", because the wiki check is asynchronous and a flash would need a synchronous test. This replaces the flash that the interview proposed.
6. **The GUI.** Slices 2 and 3 are TUI only. After them, one GUI slice builds the proposal card, the "Lint wiki" button, and the "Ingest" button together, on the same state module. This replaces the GUI buttons in the slice lists above.
7. **The trail.** Slice 2 needs no trail UI. A lint turn shows its normal Thinking state. The open item about the trail is dropped. The trail stays a separate effort.
8. **What the model judges.** The model explains the findings and reads the pages that the findings name, within the usual tool limits. It mentions a contradiction or a stale claim only if it sees one in those pages. There is no scan of the whole vault for contradictions. The answer says so.

Rulings that follow from these decisions:

- Regenerating a lint turn runs a fresh check and sends a fresh report.
- The turn shows the question `Lint wiki`. The text sent to the server is a fixed instruction that tells the model to use the lint report and to say that the server cannot lint if it received no report. An older server that ignores `lint` then answers honestly and does not invent findings.
- Plan: `design/plans/2026-11-30-ask-lint-slice-2-plan.md`.

## Amendment, 2026-11-30: ingest decisions (slice 3)

These decisions came from a third design interview. They replace decision 8 and decision 3 where they differ, and they settle decisions 6 and 10 for ingest. Lint taught us two things: the model cannot be relied on to start a fixed step by calling a tool, and a run that reads many pages needs more tool rounds than a normal question.

1. **Source text travels in the request.** The client reads the saved source from disk and sends its title, path, and text in a new optional request field `ingest`. The server cannot read a source that was just saved, because the client must push it and the server must embed it first, which takes 10 seconds or more. The text is capped at 30,000 characters, cut on a character boundary. If the source was cut, the request says so and the answer says so. There is no automatic continuation. The model still uses `search` and `read_note` for the existing pages.
2. **The user starts an ingest, and the client builds the first card.** The user types `ingest <URL or note path>`, or uses a new `ingest` leaf in the `+ask` group, which puts `ingest ` in the question box. The client builds the first card itself. For a URL, the card says "save this page as a source". For a note outside the sources folder, the card says "copy this note into the sources folder". After the user confirms, the client clips or copies, and the follow-up turn starts on its own. The model first acts in the follow-up turn. This replaces decision 8, where the model proposed the clip card. The clip and copy cards are client-only actions in the TUI, because the fetch code lives in the TUI. Core keeps only the actions that the model can propose.
3. **Supported sources.** A URL and any note in the vault. Pasted text is out of scope, because the question box is one line and ignores paste. A user can create a note and ingest it. The clip uses the existing strict fetch policy: https only, and no private address.
4. **Extra tool rounds.** Lint runs and ingest runs get 4 more rounds after the normal 5, with `propose_action` as the only tool. This replaces the 2 rounds that lint had. 16 proposals fit in 4 rounds of 4 calls. Normal questions are unchanged. After the extra rounds, the cap fallback applies as before.
5. **First search.** The text sent as the question for an ingest begins with the source title and the first 300 characters of the source, so that the first search finds the related wiki pages. The turn shows a short title to the user. The fixed instructions travel in the system prompt.
6. **New actions.** The model can propose two new actions. `revise_page` replaces one exact span of text in a page, with the same rules as `replace_in_note` without `all`: it fails if the text is missing or appears more than once, it makes a backup, and it refuses a page in the sources folder. Core also refuses a revise that would turn valid frontmatter into frontmatter that does not parse. `stamp_sources` stamps every source that has no hash. The card shows a revise as one line: the page, the old text cut to 60 characters, and the new text cut to 60 characters. A full diff view is out of scope.
7. **Ingest in a vault with a wiki.** The follow-up turn lets the model follow the schema note: update the pages the source touches or create a page for a new concept, add the source to `sources` on every touched page, set `updated` to today, add the new pages to the index, and add a line to the log. It proposes at most 15 actions in one group. If the source needs more, the user types `ingest` with the same source again. The model checks which pages already cite the source and proposes only what is missing.
8. **Ingest in a vault without a wiki.** The typed word and the leaf work in every vault. The page is clipped as a plain note into the inbox folder, because Ask does not know the folder the user is browsing. A note that the user names is read as it is and is not copied. The model proposes one new summary note, linked to the clipped note with `[[name]]`, in the folder where related notes live (it learns this from the paths in search results), or in the folder of the clip. It may append a link to a related note. It may not revise the text of an existing note. No wiki rule applies: no required property, no log entry, and no stamp.
9. **Edge cases.** A URL that was clipped before is not clipped again: ingest reads the existing source, and the turn says so. If the user dismisses the first card, or the clip fails, no follow-up starts, and a failed card shows the plain reason. Regenerating the follow-up turn sends the source text again from disk. A URL that is not https, or that points to a private address, is refused by the existing policy with its plain message.
10. **Lint gains three fixes.** `unstamped` is fixed by `stamp_sources`. `unresolved_link` and `ambiguous_link` are fixed by a link edit with `revise_page`, when the model is sure which note was meant. `stale_page`, `source_modified`, and `missing_source` stay explain-only, because each needs a human judgment about the content.
11. **Links to the notes that lint only explains.** After a lint turn, the client adds the flagged notes of the explain-only rules to the turn's Sources list, with numbers above the server's, and appends one line to the answer, such as `Pages to review: /wiki/old.md [7]`. The numbers are real citations, so a click or the `o` key opens the note, with no change to the answer renderer.
12. **Filing an answer back (decision 9 above).** It needs no new code. A user who asks to file an answer as a page already gets a create card.
13. **The GUI.** Slice 3 is TUI only. The one later GUI slice covers the cards, the Lint wiki button, the Ingest button, and the review links.

Rulings that follow from these decisions:

- The ingest prompt follows the lint lessons. Running ingest is the user's request for the changes. The model calls `propose_action` right away. It quotes a YAML value that has a colon. It never writes a list of proposals instead of calling the tool, and it never says that it queued something when it did not call the tool.
- When `ingest` is present, the server skips the two citation notices, as it does for lint, because the source text has no `[n]` numbers.
- Plan: `design/plans/2026-11-30-ask-ingest-slice-3-plan.md`.

## Amendment, 2026-11-30: the add_to_list action

`set_property` replaces a whole value, so ingest could not add a new source to the `sources` list of an existing page. The prompt told the model to name those pages instead. This amendment adds one action for that.

1. **Shape.** The action is `add_to_list`, with `path`, `key` and one `item`. To add two items, the model sends two actions.
2. **What it does.** A missing key becomes a list with the one item. A list gets the item at the end. A single text value becomes a list of the old value and the item. A key with no value (`key:`) becomes a list with the one item. A number, a boolean or a date fails with a clear message.
3. **An item that is already there.** The match ignores case, after trimming spaces at both ends. The note is not written, and the action counts as done, so the card line shows `done`. A second ingest of the same source is then safe.
4. **The item is stored as written.** Core builds the list value itself and does not infer a type, so `[[name]]` is written in quotes and stays a followable property link. An empty item, or an item with a line break, is refused.
5. **Safety.** The same rules as `set_property`: a backup, the refusal inside the sources folder, and the refusal when the properties block of the note does not parse. The read and the write happen under the same note lock.
6. **Prompt.** The wiki ingest text no longer tells the model to name the existing pages. On an existing page it calls `propose_action` with kind `add_to_list`, key `sources`, and the link as the item, for example `[[name]]` without quote marks. Core adds the YAML quotes when it writes the list. It still writes `sources` with `create_note` text on a new page, and it still never calls `set_property` for `sources`. The card line reads `Add "[[name]]" to sources on page.md`, in the style of the sibling line `Set key = value on page.md`.
7. **Scope.** Core, the server, the TUI card, and the shared wire fixture. The desktop app needs nothing, because it shows no cards until its own slice.

Plan: `design/plans/2026-11-30-ask-add-to-list-plan.md`.

## Amendment, 2026-11-30: revise matches the text that the model sees, and one sort by kind

A hand test failed. The model reads a page through the server, and the server holds the indexed text of the page, not the raw file. The indexed text shows a link without its markup: `[[hive-health]]` reads as `hive-health`, `[[a|Alias]]` as `Alias`, `[b](b.md)` as `b`, `**bold**` as `bold`. The model copies that text as the old text of a revise, and the exact match on the raw file fails. The revise was also first in its group, so the safe add and append after it never ran.

1. **A second match.** When the old text of a revise is not in the page, core tries a second match before it fails. The second match ignores the markup that the indexed text drops: link brackets, the target of a link with an alias, the address of a Markdown link, emphasis markers, the `<` and `>` of an autolink, the `!` of an embed, and the `#` of a tag. The indexed text writes each list item with `* ` and 4 spaces of indent for each level, whatever marker the file uses, so the second match also reads that prefix as the raw marker of the item. It also folds accents, as the indexed text does. It looks only in the body of the page, below the properties block, and only inside one line.
2. **Only one place.** The second match must find exactly one place in the body. Zero places fail with the message that the text is not found. Two or more fail with the message that the text appears more than once. When the exact text is in the page more than once, the second match does not run, and the revise fails as today.
3. **What is replaced.** The new text replaces the raw text of the matched place, markup included. The new text is written as the model wrote it. If the model drops a link from the new text, the link is gone. The card shows the old text as the model wrote it, because the card is built before the run.
4. **The same rules as before.** The second match goes through the same replace code: a backup, the refusal inside the sources folder, and the refusal when the change breaks a properties block that parsed before. It applies only to the revise action of Ask. The `replace_in_note` tool of the MCP server keeps its exact match, because an MCP client reads the raw file.
5. **The rule stays tied to the indexer.** A test renders sample lines through the same code that builds the indexed text and checks that the second match finds each rendered line in its raw line. A change to the indexer that the second match does not follow then fails a test.
6. **One sort by kind.** The server sorts the actions of a group by kind in one pass: creates first, then appends, adds, sets, removes and stamps, then revises last, because a failed revise stops the group. The sort is stable, so actions of the same rank keep the model's order. It never moves an action across a rename, because a rename changes which path the later actions mean: the group is sorted in stretches between renames. This replaces the creates-first step. The card shows the sorted order. The 15-item cap cuts after the sort. The prompt sentence about the order also names `add_to_list`.

Plan: `design/plans/2026-11-30-ask-revise-match-plan.md`.

## Amendment, 2026-11-30: the GUI slice

The desktop app gets the Ask actions that the terminal app has: the card, lint, ingest, and the review links. The desktop app has no users yet, so its keys and layout can differ from the terminal app where that gives a better desktop design. The terminal app keys do not change.

1. **When the buttons show.** The `Ingest` button shows in every vault, because an Ingest run works in a plain vault too. The `Lint wiki` button shows only in a vault that declares a wiki. This replaces the sentence in decision 13 that both buttons show only in a wiki vault.
2. **One plan.** The tasks land in this order: shared code, the card, lint, ingest, docs. The owner tests the whole slice by hand at the end.
3. **Shared code.** The code that ties the jobs to a turn moves from the terminal app component into the shared `ask` module, as plain functions that both apps call. It confirms and dismisses a group, ticks an item, submits a Lint run, starts an Ingest run, and continues it after the first card. The function that turns a finished run into reload and file messages moves with it. The terminal app behavior and its tests stay the same.
4. **The card.** Each Action group shows as a card under its answer. It has a checkbox row for each Proposed action, with the same text as the terminal app line, and a `Confirm` and a `Dismiss` button. After a run, each row shows the same state words as the terminal app: done, failed with the reason, or not run. On the selected answer, `1` to `9` tick or untick a row, `c` confirms, and `x` dismisses, as in the terminal app. A click on a row or a button does the same. The desktop app sends `allow_actions=true`.
5. **The buttons.** `Lint wiki` and `Ingest` sit in the header row of the Ask view, next to `New`, `Copy` and `Save`. Both are disabled while a turn runs or while an Action group runs.
6. **Lint.** The leader leaf `a l` and the palette row start a Lint run, the same as the button. In a vault without a wiki, they show the same plain message as the terminal app. The view reads the wiki declaration when it opens and when the vault changes. A click on `Lint wiki` reads it again.
7. **Ingest.** The button, the leader leaf `a i` and the palette row open one modal with one input. A URL in the input ingests that URL. Typed text filters a list of notes under the input, and Enter on a highlighted note ingests that note. Both go through the same start code as a typed `ingest <URL or note>`, so the first card and the follow-up turn are the same as in the terminal app. `Esc` closes the modal. The terminal app leaf keeps filling the question box.
8. **Review links.** The review pages of a Lint run are numbered citations, built by the shared code. A click on one opens the Sources view at that note, like any other citation.
9. **The paste box is out.** Neither app can save pasted text as a source. The amendment of 2026-12-01 drops the later item.
10. **A changed note.** The desktop editor already loads a note that a run changed, and it keeps unsaved typing with a short message, as the terminal app does. The docs say so for both apps.

Plan: `design/plans/2026-11-30-ask-gui-slice-plan.md`.

## Amendment, 2026-12-01: cleanup

A review of the whole effort found logic written twice and small differences between the two apps. The cleanup plan moves that logic to shared places. One rule is new: both apps refuse a typed `lint` or `ingest <arg>`, and a Lint run started from the leader chord or the palette, while Ask is busy, with the message "Ask is busy. Try again when the answer is done.", and keep the typed text. A normal question stays allowed while busy. Before, the terminal app started a second run alongside the first. The desktop property-link list also removes duplicate targets, as the terminal app does.

Plan: `design/plans/2026-12-01-ask-actions-cleanup-plan.md`.

## Amendment, 2026-12-01: pasted text as a source is dropped

The later item "paste text as a source" is dropped from both apps. A note already does the job: paste the text into a new note and run `ingest <that note>`. In a wiki, the first card copies the note into the sources folder as a stamped source, with the title from its first heading, and a second ingest of the same note saves nothing. In a vault without a wiki, Ask reads the note as it is. A note made directly inside the sources folder also works, but it has no content hash, so the next lint reports it as `unstamped` until the stamp fix runs. The cost of a paste feature (a new ingest kind, a paste path in the terminal app, a paste mode in the desktop chooser) is not worth one saved step.

## Amendment, 2026-12-05: the out-of-scope lines are replaced

`design/adr/0073-ask-is-a-harness-that-proposes-every-change-and-can-undo-a-group.md` replaces these lines. Overwrite, delete, and a diff view are now in scope, and the confirm step stays. Decision 1 (no auto-apply) still holds. Decision 11 (no undo button) is replaced by an undo for the last confirmed Action group. Pasted text is a normal part of a request, such as "create a note summarizing this", and the amendment of 2026-12-01 is reversed. The full design is in `design/specs/2026-12-05-ask-harness-design.md`.
