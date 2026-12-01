# Links in properties: design

Date: 2026-11-30
Status: agreed in a design interview on 2026-11-30. The plan is `design/plans/2026-11-30-property-links-plan.md`.

## Goal

A wiki page that Ask creates lists its source in the `sources` property, as a quoted link such as `"[[2026-11-30-the-guide]]"`. A user wants one click or one key from the page to that note. Today a link inside a property value is plain text in both properties dialogs, in the TUI and in the desktop app. This design makes such a link followable. It helps every note, not only the pages that Ask creates.

## What exists today

- The editor follows a `[[link]]` with the action `FollowLink`. Its default key is `Ctrl+U`, and `Ctrl+Enter` also works where the terminal sends it. A double-click, or a `Ctrl` or `Alt` click, follows too. The action is configurable in the key bindings. The desktop app follows with a double-click or a `Ctrl` or `Cmd` click. Both frontends resolve the target with the same code (`logic/follow.rs`, `NoteTarget::from_wikilink`, `NoteVault::resolve_note_target`) and open the note.
- The editor can already follow a `[[link]]` on an open property row, because the row is plain text in the buffer. This was not tested.
- The TUI properties dialog (`tui/src/components/dialogs/properties_dialog.rs`) lists a key, a type, and one flat string for the value. The desktop dialog (`gui/src/workspace/properties.rs`) is similar. Neither has any link handling.
- A link in a property is not a note link in core. `get_markdown_and_links` ignores the frontmatter, and backlinks come only from the body. So the source note gets no backlink from a page that lists it, and the orphan check ignores such links. The wiki check does resolve the items of `sources`.

## Decisions

1. **Scope.** One shared helper in core that finds the links in a property value, the TUI properties dialog, and the desktop properties dialog. The editor box and the collapsed `properties` row stay as they are.
2. **What counts as a link.** A `[[wikilink]]`, with an optional alias or heading, in a text value or in any item of a list value. The target is resolved by the same code that the editor uses. Markdown links, web addresses, and bare paths are not links in this effort. A web address would need an "open in the browser" step that the dialogs do not have.
3. **The TUI dialog.** The dialog follows a link with the same `FollowLink` action as the editor: the key that is bound to it (default `Ctrl+U`, and `Ctrl+Enter` where the terminal sends it), and a double-click on the row. If the user rebinds `FollowLink`, the dialog follows the new binding. No new key is added. A row with one link opens the note. A row with several links opens a short pick list. A row with no link ignores the key. The footer hint of the dialog shows the key that is really bound.
4. **The desktop dialog.** Each link inside a value is drawn as clickable text, in the app's link style. One click opens the note. The cell shows the first link. A row with more links shows a `+N` marker, and a row with one link after text shows a `link` marker. The marker opens a list of all the links of the row, with a Back button. (Changed during the build: rows cannot wrap, so extra links were clipped and could not be reached.)
5. **After the click.** The dialog closes, and the note opens in the current pane, the same way as when a link is followed in the editor. A link to a note that does not exist, or that matches several notes, shows the same short message that the editor shows. The effort adds no new message.
6. **Out of scope: backlinks.** Making a link in a property a real note link means indexing frontmatter links in core. That touches renames (`retarget_links` skips the frontmatter), the orphan check, and the test `the_markdown_rewrite_leaves_a_link_in_the_frontmatter_alone`. It needs its own decision and its own effort.

## Open decisions

- Whether links in properties should become real note links (backlinks, the orphan check, rename retargeting). See decision 6.
- Whether the collapsed `properties` row in the editor should also follow the first link. Decision 1 leaves it out.

## Slices

One slice with five tasks: the core helper, the shared TUI logic, the TUI dialog, the desktop dialog, and the docs. The desktop dialog comes after the TUI dialog is checked by hand. The GUI has no users yet, so there is no migration concern.
