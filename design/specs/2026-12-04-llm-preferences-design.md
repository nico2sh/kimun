# The API key and the card switch in Preferences

Status: agreed 2026-12-04. Plan: `design/plans/2026-12-04-llm-preferences-plan.md`.

## Problem

Ask needs an API key, and Kimün can write retrieval cards during Ask. Neither one can be set in the apps today.

1. The key lives in `llm.toml`, and only `kimun llm key` writes it. A user who has only the desktop app must edit the file by hand.
2. The card switch is `write_cards` in `.kimun/retrieval.toml` inside the vault. No app writes this file, so a user must create it by hand.

A retrieval card is a short summary of one note that Ask writes, with keywords and likely questions. The term is defined in `CONTEXT.md` under **Card**.

## Decisions

### Scope

1. Both apps get both controls. They go into the existing AI provider section, which the GUI draws in `gui/src/workspace/preferences/llm.rs` and the TUI in `tui/src/components/preferences/llm_section.rs`. The shared rules live in the logic layer (`tui/src/logic/preferences.rs`), beside `LlmDraft`.
2. Both controls join the section's draft. They count in the dirty check, and only Save writes them, like the provider and the model.

### The card switch

3. The control is a checkbox, "Write retrieval cards during Ask". It edits `write_cards` in `.kimun/retrieval.toml` of the open vault.
4. The hint under the checkbox reads: "A card is a short summary that Ask writes for each note it reads, with keywords and likely questions. Search uses these words to find a note even when your words differ from the note's words. Saved in this vault (.kimun/retrieval.toml), so it applies on every computer that syncs it. Existing cards stay."
5. A missing file or key means "on", so the checkbox shows as checked.
6. If the saved value equals the value in effect, Kimün does not write the file. A vault that never touches the switch never gets a new file to sync.
7. Turning cards back on writes `write_cards = true`. It does not delete the file, because the file can hold other keys.
8. The write changes only `write_cards`. Other keys and comments in the file stay.
9. If the file does not parse, the row shows the error and the checkbox is disabled. Kimün never writes over that file.
10. Turning cards off stops new cards only. Existing cards stay in the index, as decision 2 of the 2026-12-01 amendment in `design/specs/2026-12-01-local-retrieval-design.md` says. The section offers no way to delete them.
11. With no workspace open, the row is disabled and says "Open a workspace to change this."
12. The switch needs no reopen of the workspace. The agent reads it at the start of each question.

### The API key

13. The control is a write-only field, "API key". It never shows the stored key.
14. With no saved key, the placeholder is "Type a new key". With a saved key, the placeholder is "A key is saved. Type to replace it."
15. In the GUI, the field is the kit's masked input with its reveal toggle. The toggle shows only what the user typed in this form. In the TUI, `SingleLineInput` gets a masked mode that draws one `•` per character, with no reveal.
16. An empty field keeps the current key. Kimün trims the typed key, as `kimun llm key` does.
17. "Remove key" marks the draft for removal. The key line then reads "key: will be removed", and Save applies it. Save is the last step, so no dialog appears.
18. The field shows for every provider. For `openai` with a base URL on another host, its hint says that the key is optional for a local server.
19. One Save writes the fields and the key in one write of `llm.toml`. A first-time user picks a provider, types a model and a key, and presses Save once.
20. If the provider or the base URL changes in the same Save, Kimün still keeps a typed key. If no key is typed, the drop rule of `save_fields_at` applies.
21. A typed key needs a model, because `llm.toml` needs the provider and the model. While the model is empty, the key does not make the draft dirty, and the field hint says "Type a model first."
22. A saved key change, new or removed, reopens the workspace, as a provider change does today. The next question uses it.
23. The environment variable of the provider can be the key in effect. If it is, a line reads "ANTHROPIC_API_KEY is set and overrides the key saved here." The name changes with the provider. The user can still save a key. If the variable goes away later, the saved key is used.
24. When `base_url` points to a host other than the provider's own, Kimün never sends the variable. The saved key is then in effect, and the override line does not show. This is the existing rule of `LlmFileView::key_source_with`.
25. The key stays in `llm.toml` with mode 0600, as ADR 0071 decision 4 says. No OS keychain is added.
26. `kimun llm key` stays. The section no longer names it, and the docs name it as the other way to set the key.

### Records and docs

27. No new ADR. ADR 0071 does not change: one per-machine file, mode 0600, the environment variable wins. A dated amendment in `design/specs/2026-12-01-local-retrieval-design.md` points to this spec.
28. `docs/content/using-kimun/ai.md` and `docs/content/getting-started/configuration.md` change in these ways:
    1. Preferences becomes the first way to set the key, and `kimun llm key` becomes the alternative.
    2. The docs state the environment override and its `base_url` exception (decisions 23 and 24).
    3. The card checkbox replaces the hand edit of `retrieval.toml`. The file stays documented for people who edit it. The docs say that each card adds output tokens to a question.
29. The release PR scaffolds `release-notes/<version>.md`. The release note goes into that file at that time. The plan leaves a ready text for it.

## Out of scope

- An OS keychain for the key.
- A way to delete existing cards.
- A reveal toggle in the TUI.

## Amendment, 2026-12-04: Undo remove and the terminal card switch

These changes came from the code review of the built feature.

1. Decision 17 asks for "Remove key" only. Both apps make it a toggle. After a press, the button reads "Undo remove", and a second press keeps the key. The user docs describe this.
2. Decision 1 says that both apps get both controls. In the terminal app, a `llm.toml` that cannot be read hid the card checkbox. The section now shows the error and the checkbox below it, as the desktop app does.
3. The masked field of the terminal app draws one `•` per character on every render path, in every build.

## Amendment, 2026-12-04: Second review of the built feature

These changes came from the second code review of the built feature.

1. Decision 11 covers a session with no workspace. A workspace whose folder does not exist also disables the row, with the reason "The workspace folder does not exist. Choose an existing folder to change this." Without this rule, a save created the missing folders for the card file.
2. Decision 14 names two placeholders. While "Remove key" is marked, the empty field shows a third one: "The saved key will be removed. Type to replace it."
3. A card change belongs to the vault it was made for. If the workspace changes inside Preferences before Save, both apps drop the change, as before, and the row now says "The workspace changed, so your unsaved change to this switch was dropped." The next change of the switch takes the line away.
4. Decision 15 and item 3 of the first amendment name `•` as the mask of the terminal app. That character is ambiguous width: some CJK terminals draw it two columns wide, and the cursor then drifts. The mask is now `*`, which is always one column wide.
