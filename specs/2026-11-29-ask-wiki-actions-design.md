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
3. **Ingest sources.** A source can be a URL, text pasted in the chat, or a note already in the vault. The client fetches a URL with the existing clip code and its strict policy, which refuses private addresses. The server never touches the web or the vault.
4. **Group confirmation.** One answer carries one group of up to 15 proposed actions. The Thread shows the group as one card. The user can untick single items. Confirm runs the ticked items in order and stops at the first failure. The card then reports which items ran. If the model reaches the cap, the card says so, and the user can ask Ask to continue.
5. **Source protection.** Every action that Ask runs turns on `protect_sources`, so raw sources are write-once from Ask. Only the clip action writes a new file into the sources folder. Nothing edits an existing source.
6. **Revise page.** A new action replaces one exact text span in a page. The card shows a before and after diff. If the span no longer matches, the action fails. A backup is made before it runs. Overwrite and delete stay out of Ask.
7. **Lint.** Lint is an explicit "Lint wiki" action (a palette entry, and the word "lint" typed in the chat). The client runs `wiki_check`, groups and caps the findings, and sends them with the turn, like the vault context. The model explains the findings, looks for contradictions in pages it reads, and proposes fixes as one group. The server loop gets no client-run tools, so ADR 0065 does not change. ADR 0067 already sends a capped `wiki check` summary in the vault context. Slice 2 decides whether lint reuses that summary or sends a fuller one.
8. **URL ingest flow.** For a URL, the model first proposes a clip card, because a clip writes a file. After the user confirms, the client clips the page and starts a follow-up turn on its own with the saved source path. The model then proposes the wiki updates as a second group, which the user confirms.
9. **Filing an answer back.** In a wiki vault, the model can propose "file this answer as a wiki page" as a create-page card. The existing Save answer flow stays as it is.
10. **Loop limits.** The tool loop keeps 5 rounds and 4 calls per round. One group holds at most 15 actions.
11. **Undo.** There is no undo button. Every confirmed action makes a backup, and the docs say backups are the way back.
12. **Frontends.** One shared proposal model. The TUI ships first and the GUI follows, each after you test it by hand. This reverses ADR 0067 decision 8, which said the GUI card ships first. The amendment records the reason: the TUI has users and the GUI has none yet.

13. **Entry points.** Both frontends offer lint and ingest as a palette entry and a leader leaf, and typing the request in the chat also works. The GUI Ask view adds two buttons, "Lint wiki" and "Ingest". Both buttons appear only in a vault that declares a wiki (decision 2). "Lint wiki" starts a lint turn with one click and runs the same client action as the palette entry. "Ingest" opens a small chooser with a URL field, a paste box, and a vault note picker. It then starts the same flow as a typed request, so a URL goes through the clip card first (decision 8). The buttons belong to the GUI step of slices 2 and 3, because they need lint and ingest to exist. The TUI gets no buttons, and it keeps the palette entry and the leader leaf.

## Wire design (from ADR 0067, plus this design)

- The request field `allow_actions: bool` (default false) turns the proposal tools on. The server ignores unknown fields, so an old server or an old client works as before.
- If `allow_actions` is true, the server adds one tool, `propose_action`, to the tool list. The server parses each call, queues it, and answered with a short result: queued for confirmation, outcome not visible. The model cannot see the outcome of an action in the same turn.
- The answer carries `proposals`, an ordered list. The server drops a proposal whose kind is not allowed, whose path lies in the sources folder, or that is over the cap. When the app runs the action, core applies every rule again. A shared server is not trusted for safety.
- Both answer paths carry `proposals`: the polled job result and the streamed `answer` event.

## Slices

Each slice ends with a review and a green gate. The GUI follows each slice after you test the TUI by hand.

1. **Cards and plain actions (TUI).** The wire design, the group card, and five action kinds: create, append, rename or move, set property, remove property. Plan: `specs/2026-11-29-ask-wiki-actions-slice-1-plan.md`.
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
- Plan: `specs/2026-11-30-ask-lint-slice-2-plan.md`.
