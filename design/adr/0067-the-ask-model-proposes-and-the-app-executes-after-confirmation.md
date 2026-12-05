# 0067. The Ask model proposes and the app executes after confirmation

Date: 2026-11-27

## Status

Accepted. It builds on ADR 0065 and ADR 0018. ADR 0065 makes the answer a bounded tool loop over pushed data. ADR 0018 says the server never reads the vault.

## Context

The wiki workflow needs the Ask view to change the vault. A user can say "save this answer into the wiki" or "fix the unresolved links".

The Ask loop runs in the Kimün server. The server has no access to the vault. Its model cannot write a note, move one, or run `wiki check`.

ADR 0065 rejected a design in which the server calls tools back into the client. That design needs a two-way channel. If the client is offline or the server is shared, that design fails.

A model that picks the wrong target is the main risk of the feature. A write that the user did not see is worse than a write that the user must confirm.

## Decision

1. **The model proposes. The app executes.** The answer can carry a list of proposed actions (see "Proposed action" in `CONTEXT.md`). The Thread shows each one as a card with Confirm and Dismiss. Nothing runs before the user confirms. The server never writes to the vault.
2. **One core operation for each action.** The app runs a confirmed action through the same core function as the matching agent connector tool. Every action counts as an automated edit. It always produces a backup, even in a frontend where interactive edits do not.
3. **The first version has six action kinds.** They are create a note, append to a note, and move or rename a note. The others are set or remove a property, clip a URL into the sources folder, and stamp the unstamped sources.
4. **Overwrite, replace, and delete are not in the list.** These three can lose text. The agent connector keeps them, because the user's own agent and its own approval apply there. Ask can add them later.
5. **The app sends a vault context with each question.** It holds four parts. They are the parsed wiki declaration, the schema note text, the folder list, and the `wiki check` summary. Each part has a size cap. The app sends it as it sends the local date. The app does not push it with the notes, so no hash changes and no re-embedding happens. A vault without a declaration sends an empty context.
6. **The server filters, and core applies the rules again.** The server drops an action unless its kind is in the list. It also drops an action whose path lies outside a known folder. It drops an edit that targets the sources folder. This keeps the cards sensible. When the app runs the action, core applies every rule again. A shared server is not trusted for safety.
7. **A client flag turns the actions on.** The server sends proposed actions only to a client that says it can show cards. An older client sees no change.
8. **Shared logic comes first, then the frontends.** The shared logic layer (ADR 0049) holds the action list and the confirm and dismiss intents. It also holds the call into core. The GUI card ships first. The TUI card follows.

## Considered options

- **The server calls tools back into the client.** The model can then read the result of a write and chain steps. Rejected, because it needs the two-way channel that ADR 0065 ruled out.
- **The server writes to the vault.** Rejected. It breaks ADR 0018, and a remote server cannot reach a local vault.
- **Run the actions without confirmation.** Rejected. The user does not see what the model chose, and tests do not cover the model's judgment.
- **Push the vault structure with the note fields.** The server can then keep it between questions. Rejected. It needs a new stored shape and a migration. After each folder change, it needs a re-push. The per-question context is small and has no state to go stale.

## Consequences

- The model cannot read the result of an action in the same turn. It cannot chain write steps. Each step needs a new question or a new confirmation.
- Read-only facts, such as the findings of `wiki check`, reach the model through the vault context. They do not use the tool loop.
- Each question carries a few kilobytes more. The size caps bound this.
- The server API gains a vault context in the request and a proposed-action list in the answer. Few servers are deployed, so there is no migration.
- A TUI that updates before the server, or the reverse, works as before. The client flag makes this safe.
- Tests do not cover the model's choice of action. They cover the server filter, the core rules, the backup, and the flag. A fake model that returns scripted actions drives these tests.

## Amendment, 2026-11-28: the vault context ships first

The work splits in two. The vault context ships first. The action cards stay accepted and are not built yet. This amendment changes decision 5 and decision 7 for the first part.

1. **The context has three parts.** They are the parsed wiki declaration, the text of the schema note, and a summary of the `wiki check` findings. The folder list is dropped for now. It existed to filter action cards by path, and the first part has no cards.
2. **The caps.** The schema text is cut at 8,000 characters on a line boundary, with a short mark when it is cut. The summary has the count for each rule and the first 20 findings, problems before information. Each finding has its rule and path.
3. **One summary for each thread.** The app runs `wiki check` off the UI thread on the first question of a thread, with a limit of two seconds. It reuses the result for the later questions of the thread. If the run is too slow, the thread has no summary, and the next thread tries again. The app stores no result between threads and does not follow note changes.
4. **No client flag.** The request field is optional and the server ignores unknown fields. A new app with an old server, or the reverse, works as before. Decision 7 returns with the cards.
5. **The context changes only what the model knows.** The first search and the tools still cover the whole vault. A journal entry or any other note stays in scope. The model warns when it relies on a page that has a known problem, and when a wiki page and a source disagree. The server rules win over the schema note, so a schema line cannot turn off the citation rule.
6. **Both answer paths get it.** The tool loop gets the context in its system prompt. The single-pass fallback gets it as a block of text before the question, like the date.
7. **The app shows the role.** The Sources view of both frontends shows a small word for a wiki page or a source. The role follows from the path and the declaration, so the model labels nothing. A vault without a declaration shows no word.

A journal that feeds the wiki is a folder role question. It stays with the open item on new folder roles.

## Amendment, 2026-11-29: the TUI ships the cards first

The action cards are now built for the terminal app. This amendment changes decision 8 and adds the wire and safety rules of the first slice.

1. **The TUI ships first.** Decision 8 said that the GUI card ships first. This is reversed. The TUI has users and the GUI has none yet. The GUI shows no card until it has one.
2. **One card for each answer.** An answer carries a group of at most 15 actions. The card shows one line with a tick for each action, and the chips `Confirm` and `Dismiss`. Confirm runs the ticked actions in order and stops at the first failure. Each line then shows `done`, `failed` with the message, or `not run`.
3. **Safe by force.** Ask runs every action with `protect_sources` and backups forced on, whatever the vault setting says. Core also refuses an append, a create, or a rename that would write a new file into the sources folder.
4. **The request field.** The request has the field `allow_actions`. It defaults to false, and the frontend chooses it. The TUI sends true. The GUI sends false until it has a card. When it is false, the server does not offer the tool.
5. **The tool and the answer fields.** The model proposes through the server tool `propose_action`. The answer carries `proposals`, the kept list, and `proposals_dropped`, the count of items that the server dropped as not valid or over the cap.
6. **The action kinds of slice 1.** They are create a note, append to a note, rename or move a note, set a property, and remove a property.
7. **Planned later.** The "revise page" action belongs to a later slice. It is not built yet.

## Amendment, 2026-11-30: the lint run

The terminal app now has a lint run. It explains the findings of `wiki check` and proposes fixes for three kinds of problems.

1. **A new request field.** Read-only facts for a lint run travel in the new optional field `lint`. It holds a fresh report. The cached `check` summary in the vault context stays small. The tool loop stays unchanged (ADR 0065). An older server ignores the field.
2. **The server uses the report in place of the cached summary.** When `lint` is present, the prompt holds one list of findings and not two. The server adds a lint section to the prompt.
3. **The caps.** The report has the count of every rule, up to 10 findings for each rule, and at most 50 findings in all. A message is cut at 300 characters and a path at 500. The report says how many findings were left out, and the answer says so too. There is no "continue". The user fixes findings and runs lint again.
4. **The 30 second limit.** Every lint run runs `wiki check` again, off the UI thread. If the check runs out of time or fails, the turn fails with a plain message and nothing goes to the model.
5. **The three fix rules.** The model proposes fixes only for `missing_property` (set the property), `orphan` (append a link to an index page), and `unresolved_link` (create the missing page). For all other rules, it only explains. It never sets `updated` to clear `stale_page`, because that hides the problem and does not fix it.
6. **The entry points.** The exact word `lint` in the question box starts a lint run, but only in a vault with a wiki. Elsewhere it is a normal question. The leader leaf `lint wiki` in the `+ask` group does the same, and it fails the turn with a plain message in a vault with no wiki.
7. **The GUI waits.** The terminal app ships lint first. The GUI gets it in one later slice, together with the proposal card and both buttons.

## Amendment, 2026-11-30: the ingest run

The terminal app now has an ingest run. It saves a source, then the model proposes the wiki changes. This amendment settles the plan for ingest and changes what lint taught us.

1. **The source text travels in the request.** The optional field `ingest` holds the title, the path, and the text of the source. The text is capped at 30,000 characters, cut on a character boundary, and the request says when it was cut. The server cannot read a source that was just saved, because the client must push it and the server must embed it first. An older server ignores the field. When `ingest` is present, the server skips the two citation notices, as it does for lint.
2. **The client builds the first card.** The user types `ingest <URL or note>`, or uses the `ingest` leaf in the `+ask` group, which fills the question box and does not send. The card saves the page as a source, or copies a note into the sources folder. The model skipped fixed steps in lint, so a step that must happen does not depend on a tool call. The fetch code also lives in the terminal app. Core keeps only the actions that the model can propose. The follow-up turn starts on its own after the card ran. If the user dismisses the card or the save fails, nothing follows. A URL or a note that was saved before is not saved again. This replaces the clip kind of decision 3.
3. **Two new model actions.** The revise page action (wire tag `revise_note`) replaces one exact span of text. It fails when the text is missing or appears more than once. It makes a backup and refuses a page in the sources folder. Core also refuses a revise that turns frontmatter that parses into frontmatter that does not. `stamp_sources` stamps every source that has no hash. The card shows a revise as one line. Each text is a short preview of about 60 characters around the change. This closes the "planned later" item of the 2026-11-29 amendment.
4. **Four closing rounds.** A lint run and an ingest run get 4 rounds after the normal rounds, with `propose_action` as the only tool. This replaces the 2 rounds that lint had. Normal questions do not change.
5. **The wiki form.** The model follows the schema note. It updates pages, creates pages, lists the source in `sources` on each page that it creates, sets `updated`, adds new pages to the index, and adds a line to the log. The set property action replaces the whole value, so the model does not set `sources` on an existing page. The answer names the existing pages that need the source, and the user adds it. One group holds at most 15 actions. If the source needs more, the user types `ingest` again, and the model finds which pages already cite the source.
6. **The plain-vault form.** The word and the leaf work in every vault. A URL is saved as a plain note in the inbox folder. A named note is read as it is. The model proposes one summary note linked to the saved note, in a folder near related notes, and it may append links to related notes. It does not revise an existing note. No wiki rule applies.
7. **Lint gains three fixes.** `unstamped` is fixed by `stamp_sources`. `unresolved_link` and `ambiguous_link` are fixed by a link edit with the revise page action, when the model is sure which note was meant. The rules `stale_page`, `source_modified`, and `missing_source` stay explain-only, because each needs a human judgment. This replaces point 5 of the lint amendment.
8. **Review links.** After a lint turn, the client adds the flagged notes of the explain-only rules to the Sources list, with numbers above the server's. It ends the answer with a line `Pages to review: <path> [n]`. A click or the `o` key opens the note.
9. **Sources stay as they were.** The model never edits the text of a source. Two confirmed actions write into the sources folder. The save of the first card adds a source. The lint fix `stamp_sources` adds the stamp properties to the existing sources that have none and does not change their text.
10. **The GUI waits.** The terminal app ships ingest and the review links first. The GUI gets the cards, the lint button, the ingest button, and the review links in one later slice.

## Amendment, 2026-11-30: add an item to a list

The set property action replaces a whole value, so an ingest could not add a new source to the `sources` list of an existing page. A new model action closes that gap. This replaces two sentences of point 5 of the ingest amendment: the sentence that the model does not set `sources` on an existing page, and the sentence that the answer names those pages for the user.

1. **The action.** The wire tag is `add_to_list`, with `path`, `key`, and one `item`. A missing key, or a key with no value, becomes a one-item list. A list gets the item at the end. A single text value becomes a list of the old value and the item. A number, a boolean, or a date fails with a plain message.
2. **No duplicates.** An item that is already there, matched without case and without the spaces around it, is not added again. The note is not written, and the card line shows done. A second ingest of the same source is then safe.
3. **The item is text.** Core does not infer a type for the item, so a `[[name]]` link is written in quotes and stays a link that the properties dialogs can follow. The model sends the link without quote marks.
4. **Safety.** The same rules as the set property action: a backup, the refusal inside the sources folder, and the refusal when the properties block does not parse. Core also refuses a list that holds an unquoted `[[name]]` item, because a rewrite would drop it. The message asks the user to put quotes around the link.
5. **The ingest prompt.** On an existing page that the source touches, the model adds the source with this action. It never sets `sources` with the set property action.

## Amendment, 2026-11-30: revise matches the indexed text, and one sort by kind

A hand test showed that the model reads a page as indexed text, which shows a link without its brackets. It copied that text as the old text of a revise, and the exact match failed. The revise was first in its group, so the safe changes after it never ran.

1. **A second match.** When the exact old text is not in the page, core matches it against each body line as the indexer renders it: links, emphasis, tags and list bullets as the index shows them, with accents folded. Exactly one place must match. The raw text of that place, markup included, then goes through the same replace code and guards. The MCP replace tool keeps its exact match.
2. **Links in the new text.** The prompt tells the model to write each link in the new text as `[[name]]`, because a revise replaces the link markup of the matched place.
3. **One sort by kind.** The server sorts a group in one stable pass: creates first, then appends, adds, sets, removes and stamps, then revises last. A rename never moves, and nothing moves across it. This replaces the creates-first step. The 15-item cap cuts after the sort.

## Amendment, 2026-11-30: the desktop app

The desktop app now has the card, the Lint run, the Ingest run, and the review links. This closes "The GUI waits" in the lint and ingest amendments.

1. **One shared layer.** The code that ties the Ask jobs to a turn lives in the shared Ask module, and both apps call it: confirm, dismiss, tick, the typed `lint` and `ingest` words, the start and the follow-up of an Ingest run, regenerate, and the handling of a finished run. Only drawing and keys stay in each app.
2. **Buttons.** The desktop Ask header has `Lint wiki`, only in a vault with a wiki, and `Ingest`, in every vault. Ingest works in a plain vault too, so its button does not depend on a wiki. The desktop leader leaf `a i` opens an Ingest chooser with one input for a URL or a note. The terminal app leaf still fills the question box.
3. **No paste box.** Neither app saves pasted text as a source. This replaces the paste part of the original source list. The amendment of 2026-12-01 drops the later item.

## Amendment, 2026-12-01: pasted text as a source is dropped

Neither app will get a "paste text as a source" step. To ingest pasted text, the user pastes it into a new note and runs `ingest <that note>`. In a wiki, the first card copies that note into the sources folder as a stamped source, and a second ingest of the same note saves nothing. A note made directly inside the sources folder also works, but the next lint reports it as `unstamped` until the stamp fix runs. One saved step does not justify a new ingest kind and a paste path in both apps.

## Amendment, 2026-12-01: the regroup action and the catalogue tool

A large wiki needs its pages moved into subfolders (ADR 0068, amendment of 2026-12-01). A split of 200 pages takes 14 groups of 15 renames, and the wiki stays half sorted between them. The full design is in `design/specs/2026-12-01-wiki-query-design.md`.

1. **The action.** The wire tag is `regroup`. Its one item holds the full map of pages to folders, with a summary for each new folder. Core refuses a map with a new folder that has no summary. The item counts as one item against the 15-item cap.
2. **The card.** The card shows the number of pages and folders, with a list that the user can open. It also shows how many notes outside the wiki change, because a move rewrites full-path links and links with a name that is not unique.
3. **One confirmation.** Confirm runs every move through the rename of core, with its link rewrites and backups. It creates a group page for each new folder. In a split, the old group page moves to the top of the wiki with a new summary, and the empty folder is removed. The refusal inside the sources folder still applies.
4. **The catalogue tool.** The app sends the catalogue with the vault context, once for each thread. The server offers it only through a `wiki_catalogue` tool and never puts it in the prompt. The first search of Ask does not change.
5. **The ingest prompt.** It no longer asks the model to add a page to an index. It asks for a `summary` that names what the page covers.

## Amendment, 2026-12-05: delete, overwrite, and pasted text

ADR 0073 replaces decision 4. Ask can now propose overwrite, replace, delete, and journal append. All of them need the confirm step, and a delete needs its own confirmation. Pasted text is no longer dropped as a source. It is part of a normal request, such as "create a note summarizing this". See `design/adr/0073-ask-is-a-harness-that-proposes-every-change-and-can-undo-a-group.md`.

## Amendment, 2026-12-05: a wrong proposal is refused where the model can fix it

Decision 6 says that the app drops an action that is wrong. This did not change in intent, but it changed in place. The app now checks a proposal once, at the moment the model proposes it. A path that does not parse, a path inside the sources folder, and the other checks that name a wrong call come back to the model as an error, so the model can fix the call in the same turn. Before, the app dropped these proposals after the turn, and the user saw only a count of hidden items. After the turn, the app still sorts the actions by kind, keeps one ingest, and cuts the list at the cap. Core still applies every rule again when it runs an action.
