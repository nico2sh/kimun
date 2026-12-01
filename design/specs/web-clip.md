# Web clip: save a web page from the apps

Status: design, agreed with the owner in conversation on 2026-11-29. Built.

## Intent

A user can save a web page into the vault from the GUI or the TUI. The user gives an https address. The app saves the page as markdown, either as a plain note or as a wiki source. The feature must not get in the way. It does nothing until the user asks, and a vault with no wiki never sees the word wiki.

## Findings that shaped the design

- `kimun wiki clip URL` and the MCP tool `wiki_clip` already fetch a page, convert it to markdown and save it as a source. The code is in `tui/src/clip/` (`clip_url`, `FetchPolicy::strict`, `ClipOutcome`). ADR 0068 item 12 gives the reasons for its limits.
- The GUI crate already depends on `kimun-notes`, so both apps can call `clip_url`. No new crate is needed.
- Core is network-free and has `save_source`, which writes a source with its ingest properties. Core has no function that saves a plain clip.
- If the address is already saved, the CLI clip today makes a second note. The apps must not do that.
- The TUI leader tree has a `+note` group with `new`, `new directory`, `daily` and `from template`. The key `c` is free in that group.
- The GUI command palette is built from the leader tree (`gui/src/workspace/palette.rs`). A leaf in `+note` appears there as "+note · clip web page". No second list exists.
- The GUI Files view has a `New` button. Its menu offers a note, a directory, today's journal and a quick note (`gui/src/workspace/files.rs`). The new-note dialog is in `gui/src/workspace/new_entry.rs`.

## Goals

- One named action, "Clip web page", in both apps.
- A plain note and a wiki source from the same fetch and the same conversion.
- A default destination that follows the wiki state, with one toggle to change it.
- An address on the clipboard offered as a suggestion, never used without the user.

## Non-goals

- A change to the CLI or the MCP tools. `kimun wiki clip` and `wiki_clip` stay source-only.
- A way to loosen the fetch policy (http, private addresses, a larger size, a login). A user who needs these pastes the text into a note.
- Downloading images. Image links stay remote links. Saving images in the attachments is a later feature with its own limits.
- A change to what the clipboard or a paste does in the editor. The editor never reacts to a pasted address.
- A background or scheduled clip.

## Decisions

### The action and the prompt

- The action is named "Clip web page". It is a note action, not a vault or wiki action, so it sits with the note actions.
- In the TUI, the leader leaf is `n c`, "clip web page", in the `+note` group.
- In the GUI, the same leaf appears in the command palette as "+note · clip web page". The Files view `New` menu also gets a row "Clip web page", after "Quick note". This row serves the user who looks for a way to make a note and uses no chord. The `New` button label and tooltip then name the new row too.
- The prompt is a small dialog in the style of the new-note dialog in each app. It has no place in the editor, the activity rail or a toolbar. The feature stays out of sight until the user looks for it.
- The prompt has an address field, a destination line, and a suggestion line. Enter on an empty field does nothing. Esc closes the prompt.
- The address field starts empty. When the prompt opens, the app reads the OS clipboard once. If the text is a valid https address, the suggestion line shows "Paste from clipboard: ADDRESS (Tab)". Tab or a click fills the field. The app never reads the clipboard before the prompt opens, and it never fills the field by itself.
- The app checks the address with the same rules as `check_url` before it starts. A bad address shows its reason in the prompt and keeps the text.

### The destination

- In a vault with a Wiki declaration, the default destination is the sources folder, and the clip is a source. The destination line has one toggle to change it to a plain note.
- In a vault without a Wiki declaration, the clip is a plain note. The prompt shows no toggle and does not mention wikis.
- A source carries the ingest properties `source_url`, `ingested_at`, `content_type` and `content_hash`, and its name is the date and the title. This is what `save_source` does today.
- A plain note goes in the folder that the new-note flow uses at that moment. The destination line shows it as "Saving in: FOLDER", and the user can change it. The note name is the page title, with no date. A name clash gets the ending `_0`, the same rule as the CLI.
- A plain note has the property `source_url` and no other property. It has no `ingested_at`, no `content_hash` and no `created`, because the new-note flow writes no `created` either. No `wiki check` rule reads it.

### What happens after the clip

- When the user presses Enter, the prompt closes. The fetch runs in the background, and a status line shows "Clipping HOST…". The fetch limits keep the wait to 60 seconds at most.
- When the clip finishes, a plain note opens in the editor.
- A source does not open. The user stays where they are. A message shows the note name, the word count and an "Open" action.
- A page under `THIN_PAGE_WORDS` (100) words saves, and the message adds the same warning that the CLI prints.
- A failure shows the real reason in plain words, for example "The site refuses automated requests", and saves nothing. The message for a page that needs a login or a script suggests pasting the text into a new note.

### Duplicates

- Before the fetch, the app looks for a note in the vault whose `source_url` equals the address. If one exists, no fetch runs and no second note is made. The message says "Already clipped as PATH." and offers "Open".
- The match covers sources and plain notes. The match is exact, on the address as the user gave it after the spaces at both ends are trimmed. A trailing slash or a different letter case counts as another address.

### The fetch

- The apps call `clip_url` with `FetchPolicy::strict()`: https only, public addresses only, 20 MB, 60 seconds to finish, 15 seconds to connect, 5 redirects. There is no override in version 1.
- Core stays network-free. Core gains one function that saves a plain clip with its properties. It lives in the same module as `save_source`. It uses `VaultPath` and the existing name cleanup. No frontend builds a path.
- The fetch is one function. `clip_for_app` is the entry point for the apps: it takes a destination (source or plain note). `clip_url` is unchanged, so the CLI and MCP keep saving a source with no duplicate check.

### Glossary

- `CONTEXT.md` has the term **Clip**. It says that source names one destination of a clip, not the clip itself.

## Open questions

- The exact place of the folder change on the destination line in each app (a key in the TUI, a click in the GUI). The design needs only that it exists.
- Whether the default chord list (`design/specs/default-shortcuts.md`) gets a direct chord. Version 1 has none, and the leader leaf and the menu row are enough.

## Tests

- Core: the plain-clip function saves the properties, drops the ingest properties, applies the `_0` rule, and refuses a path outside the vault.
- Clip module: the duplicate lookup finds a source and a plain note by `source_url`, and the fetch does not run on a match.
- Prompt logic, in both apps and headless: the suggestion shows only for a valid https address on the clipboard. Tab fills the field. Enter on an empty field does nothing. A vault with no declaration shows no toggle.
- Results: a plain note opens, a source does not, a thin page adds the warning, and each `ClipError` shows its message and saves nothing.
- The strict policy test that exists for the CLI keeps passing, so the apps cannot loosen it.

## Later

- Download the images of a clip into the attachments, with a size cap and a name rule.
- If users ask for it, a `kimun clip URL` command for plain notes. It calls the same core function.
