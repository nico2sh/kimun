# The Wiki section of the terminal app: design

Date: 2026-11-29. Status: approved by the user in conversation.

This design builds on ADR 0068 and on the GUI design of 2026-11-28. The GUI work made the logic model `tui/src/logic/wiki_settings.rs`. The terminal app now uses it.

## Intent

A user of the terminal app can set up a wiki and change its folders without leaving the app. The command `kimun wiki init` sets up a wiki, but only the Preferences section changes the folders without an edit of `.kimun/wiki.toml`.

## Goals

- A Wiki section in the terminal Preferences, after Server. The user asked for this place because the wiki is mostly work with an AI agent, and Server is the other section for that work.
- The same five fields, rules, effect note, and result lines as the GUI. The shared logic gives them.
- A leader leaf, "set up wiki", that sets up the default layout. In the terminal it is `Ctrl+B v w`. In the desktop app it is `Ctrl+Shift+B v w`. The palette, the keyboard help, and the which-key overlay show it, because they read the same tree.
- The GUI uses the same leaf. Its own "Set up wiki" row goes away.
- The GUI Wiki section moves after Server too. This is done.

## Non-goals

- New folder roles. This needs a new ADR.
- Moving notes. A change of folder moves no note.
- Running `wiki check`, `wiki clip`, or `wiki stamp` from the app.

## Anti-goals

- The app never asks the user to set up a wiki. A vault that is not a wiki shows no prompt and no badge outside the Wiki section, the palette, and the which-key overlay.
- The app never deletes or moves a note for this feature.
- The section never saves with the Preferences Save step. It acts at once, as in the GUI and as the Indexing section does.

## Design

### The section

- Add `PreferencesSection::Wiki` after `Server`. The title is "Wiki".
- The section is a component in `tui/src/components/preferences/wiki_section.rs`. It follows `IndexingSection` for the action that runs at once, and it uses `single_line_input` for the fields.
- From top to bottom it shows:
  - a two-line explanation of what a wiki is, only while the vault is not a wiki
  - the state line
  - the words of the declaration reader, when the declaration is broken
  - the five fields, each with a label and a one-line hint under it
  - the effect note
  - one button, labeled by the logic (`button_label`)
  - the result lines of the last action
- The parse error shows in its own bordered box.
- The two-line explanation says what a wiki is. The first line says that an AI agent writes the pages and keeps them up to date from your sources. The second line says that Kimün saves web pages as sources and protects them from automated edits. The builder shortens the GUI text to fit.
- When no vault is open, the fields are off and a line says why. The GUI has the same rule.
- Tab and Shift+Tab move between the five fields and the button. Enter on the button applies. A click on a field or the button works through the `ClickMap` helpers of the other sections.
- When the user opens the section, it calls `wiki_settings::load` off the UI thread. It shows a reading line until the result arrives.
- A result that arrives after a change of workspace is dropped. The GUI has the same rule.
- Leaving the section keeps unapplied edits for the visit to Preferences, as the GUI does (commit `55b71839`).

### The leaf

- Add `LeaderAction::VaultWikiSetup`. Put it in the +vault group on `w`, with the label "set up wiki". Give it a stable id and a label in the tables of `tui/src/keys/leader.rs`.
- The route runs `wiki_settings::setup_defaults` off the UI thread and flashes one message. The message text comes from one shared function in `wiki_settings.rs`, named `setup_message`, which moves out of the GUI. The GUI and the terminal both call it.
- After `Created`, the app refreshes the file list as the reindex job does.
- The GUI handles the leaf in the same way. It removes `PaletteRun::WikiSetup` and its special row.

### Documents

- `docs/content/using-kimun/wiki.md`: the section "In the desktop app" gains a short twin for the terminal app, and a line about the chord. Fix the keymap pages that list the +vault group.
- `skills` and the CLI skill text need no change.

## Constraints

- The logic layer `tui/src/logic` names no UI crate (`check-logic-layer.sh`).
- Core keeps all vault filesystem work. The terminal never calls a filesystem write.
- All seven CI gates and the agent guidance check pass.
- The terminal and GUI tests are headless. A hand check of both stays with the user.

## Tests

- Logic: `setup_message` for the four results. The leader tree has the `w` leaf, and every leaf still has a route, an id, and a label.
- Terminal section, with a fake workspace for each state:
  - the fields and the button load
  - the Tab order
  - apply acts at once
  - a late result is dropped
  - the broken-declaration box shows
  - the explanation shows only for a vault that is not a wiki
- Terminal leaf: the route runs setup and flashes the message.
- GUI: the leaf runs setup, the special row is gone, and the palette lists the leaf once.

## Left to the builder

- The names of types and functions inside the rules above.
- The exact look of the section, inside the style of the other terminal sections.
- The order of the work inside the layers.
