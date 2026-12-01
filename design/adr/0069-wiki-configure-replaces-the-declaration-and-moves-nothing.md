# 0069. Wiki configure replaces the declaration and moves nothing

Date: 2026-11-28

## Status

Accepted. It builds on ADR 0068, which declares a wiki in the vault. It builds item 15 of that ADR.

## Context

ADR 0068 lets the command `wiki init` set up a wiki with folder names that the user picks. After that, a user who wants other folders has no tool. The user must edit `.kimun/wiki.toml` by hand, and a typo there breaks every wiki command.

The desktop app needs one place to set up a wiki and to change its folders. The change touches the sources folder, which Kimün protects. So the change needs clear rules about what happens to existing notes.

## Decision

1. **Core has one function, `wiki_configure`.** It takes a full declaration. It replaces the old one. `wiki_init` shares the private step `ensure_wiki_layout` with it.
2. **It creates what is missing.** `wiki_configure` makes the folders and the notes first and writes the declaration last. If a step fails, the old declaration stays. `wiki_init` still writes the declaration first.
3. **It never reads the old file.** A broken file can be replaced, because nothing parses it.
4. **It moves nothing.** A new folder is created. The old folder and its notes stay where they are.
5. **A new sources folder moves the protection.** The old folder is no longer protected. The section of Preferences says so before the user applies the change.
6. **The schema template follows the required properties.** An existing schema note is never changed. The section tells the user to edit it.
7. **Item 15 of ADR 0068 is built.** The desktop app has a Preferences section, Wiki, and a command palette row, Set up wiki. The app never shows a prompt for it.
8. **The section acts at once.** It is outside the Save draft of Preferences, as Indexing is. The declaration travels with the notes and is not app configuration, so Cancel must not leave it half set.
9. **New folder roles are an open question.** Examples are several source folders and an unprotected reference folder. They need a new declaration format and their own ADR.

## Considered options

- **Wiki fields in the Preferences draft.** Rejected. Save and Cancel belong to the app configuration, and the declaration is a file in the vault.
- **Edit `.kimun/wiki.toml` as text.** Rejected. A typo breaks the wiki commands, and the user gets no note about protection.
- **Move the folder when the user changes it.** Rejected. The move touches protected sources and breaks links.

## Consequences

- Core gains one function. Tests cover a missing declaration, a new sources folder, a broken file, an invalid declaration, and a note where a folder is wanted.
- A changed sources folder leaves old sources unprotected until the user moves them back or declares them again.
- The schema note can name a layout that no longer exists. The section warns the user.
- The desktop app gets no screen for check, clip, or stamp.
