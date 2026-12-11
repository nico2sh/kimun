+++
title = "TUI"
weight = 11
+++

# Terminal app

![The terminal app with the rail on the left, the file list, and the editor](/img/tui-rail.png)

The terminal app has one screen. It has a strip of icons on the left (the rail), a side panel (the drawer), the editor, and a status bar at the bottom. You can use the mouse for most things. Every mouse action also has a keyboard shortcut.

```
┌──┬────────────────┬───────────────────────────────┐
│  │                │                               │
│R │     DRAWER     │            EDITOR             │
│A │  (one of:      │                               │
│I │   FIL FND TAG  │                               │
│L │   LNK OUT CFG) │                               │
│  │                │                               │
├──┴────────────────┴───────────────────────────────┤
│ hints                                             │
│ path · line/col · saved · backlinks               │
└───────────────────────────────────────────────────┘
```

The rail lists the views: FIL (files), FND (find), TAG, LNK (links), OUT (outline), and CFG (settings). If you set an [AI provider](@/using-kimun/ai.md#set-an-ai-provider), it also lists ASK.

Click an icon in the rail to change what the drawer shows. Press `Ctrl+T` to hide or show the drawer. Press `Tab` to move focus between the panels.

## Commands

Click `≡ Commands` in the title bar, or press `Ctrl+P`. Type to find a command, then press `Enter`.

Most commands also start with `Ctrl+B`. This is the leader key. Press it, then one or two more keys:

```
Ctrl+B f f    find a note by name
Ctrl+B n n    make a new note
Ctrl+B n j    open today's journal
Ctrl+B v t    pick a theme
```

If you wait after `Ctrl+B`, a panel shows the keys that you can press next. See [Keybindings](@/using-kimun/keybindings.md) for the full list.

## The drawer

- FILES shows your folders and notes. Type to filter. Press `Enter` to open a note. Right-click a note, or press `F2`, to rename, move, or delete it. Press `Ctrl+R` to change the sort order.
- FIND is a live [search](@/using-kimun/search.md). Type a query and the results update. Press `Enter` to see more of a result. Press `Ctrl+Enter` or `Ctrl+U` to open it.
- TAGS lists every `#tag` and how many notes use it. Press `Enter` to find the notes.
- LINKS shows the notes that link to this note (backlinks), the notes that this note links to (outgoing), and notes that mention it without a link (unlinked).
- OUTLINE shows the headings of the note. Press `Enter` to jump to one.
- CFG shows your main settings. Press `t` to pick a theme or `p` to open Preferences.

## New notes and directories

- Press `Ctrl+N` and pick Note (`N`) to make a note, or use `Ctrl+B n n`. Type its name and press `Enter`. The note goes in the folder that FILES shows, or in the folder of the open note. A name with slashes, such as `projects/ideas`, makes the folders for you. Start the name with `/` to begin at the top of the vault.
- Click `[+]` in the FILES header for a small menu with three choices. It shows their keys. Press `N` for a note, `D` for a directory, or `C` to clip a web page.
- The dialog shows the directory under the title. Press `Tab` to choose another one: type to filter the list, use `Up` and `Down`, and press `Enter` to pick. `Tab` or `Esc` takes you back to the name.
- Press `Ctrl+B n d` to make a directory. It works the same way. Pick Directory (`D`) in the `Ctrl+N` menu for the same.
- The dialog shows where the entry will go and tells you if the name is already taken or is not allowed.
- If you type a name in the FILES filter or in `Ctrl+O` and nothing matches, pick `Create: …` to open the same dialog with that name filled in.

## Find notes fast

- `Ctrl+O` finds a note by name. If no note matches, it offers to create one, and asks you to confirm the name.
- `Ctrl+K` searches the content of all notes, with a preview.
- `Ctrl+E` jumps to FIND.

## Write a note

The editor shows Markdown with style, such as bold headings and colored links. You edit plain text. The line with the cursor shows the Markdown marks.

- Type `[[` to link to a note. Type `#` to add a tag. Press `Tab` or `Enter` to accept a suggestion.
- Double-click a `[[link]]` or a `#tag` to follow it. You can also press `Ctrl+Enter` or `Ctrl+U`. If no note matches the link, Kimün offers to create it.
- Hold `Ctrl` or `Alt` and click a link or a tag to follow it with one click. On macOS, Terminal.app and iTerm2 turn `Ctrl`+click into a right-click, and `Alt`+click works only if you turn on "Use Option as Meta key". Double-click works everywhere.
- Outside vim mode, `Down` on the last line moves the cursor to the end of the note, and `Up` on the first line moves it to the start. With `Shift`, the selection grows to the same place.
- Press `Ctrl+B t b` for bold, `Ctrl+B t i` for italic, and `Ctrl+B t s` for strikethrough.
- Paste an image with `Ctrl+V`. Kimün saves it in `/assets/` and adds the link.
- Paste a web address over selected text to make a link.

### Find and replace

Press `Ctrl+F` to find text in the note. Press `Enter` for the next match and `Shift+Enter` for the previous one. Press `Tab` to add a replacement field. Then press `Enter` to replace one match, or `Ctrl+A` to replace all. `Ctrl+Z` undoes it. Press `Esc` to close.

### Footnotes

A footnote has two parts. The marker `[^label]` sits in the text. The definition `[^label]: text` sits on its own line. The editor shows each marker as a small raised number, such as ¹, in the link color. The numbers follow the order in which the labels first appear as markers. A second marker with the same label shows the same number. The definition line shows the number of its label before the text. A definition that no marker uses shows its label. If no definition has the label of a marker, the marker shows in red. To see and edit the label as you typed it, move the cursor onto the marker or onto the definition label.

To read a footnote without leaving your place, open the peek on its marker. The peek is a small box under the marker that shows the definition. If there is no room under the marker, the peek opens above it. The peek is as wide as its text, up to 60 columns. Its first line shows the number and the label, such as `¹ woz`. Open it as you follow a link: double-click the marker, hold `Ctrl` or `Alt` and click it, or put the cursor on it and press `Ctrl+Enter` or `Ctrl+U`.

While the peek is open, these keys work:

- `Ctrl+Enter` or `Ctrl+U` moves the cursor to the definition. A click on Go to definition in the peek does the same.
- `Page Up` and `Page Down` scroll a long definition. The mouse wheel over the peek also scrolls it.
- `Esc` closes the peek.

Any other key closes the peek and then acts. This includes a screen shortcut, such as a leader chord. A click outside the peek, a cursor move, or a scroll of the note outside the peek also closes it. Click a link in the peek to follow it.

To go back from a definition, follow its label. The cursor moves to the marker you came from, or to the first marker with that label.

### Tables

If the cursor is outside a table, the editor draws the table as a grid. The columns line up, and thin lines separate the cells. The header row is bold, in the accent color. If the cursor is in any row of the table, the whole table shows its text as you typed it, so you can edit it. The pipes stay muted and the header stays bold.

A click in a grid moves the cursor there. The table shows its text when you release the mouse button. A table inside a list item or a blockquote never draws as a grid. It always shows its text. A table of more than 256 rows is slower to edit: each key reparses the whole note. In a long note, a key in such a table can draw one frame without Markdown styling.

A table that is wider than the editor scrolls sideways. A `›` at the right edge or a `‹` at the left edge marks a cut side. An edit to the note, or closing it, scrolls each table back to its first column. To scroll a wide table, point at it and use the sideways wheel, or hold `Shift` and use the wheel. Some terminals send no sideways wheel events and no `Shift` with the wheel. In those terminals, move the cursor into the table to read all of its text.

## Properties

Properties are facts about a note, such as `status` or `due`. Kimün stores them at the top of the file. Press `Ctrl+B n p`, or click `props` in the status bar, to see them. In the window you can add (`a`), edit (`e`), and delete (`d`) a property.

A property value can hold a link to a note, such as `[[Project plan]]`. Select the row and press the key bound to Follow link. The default is `Ctrl+U`. `Ctrl+Enter` also works in terminals that send it. A second click on the selected row does the same. The window closes and the note opens. If the row has several links, a short list opens. Pick one with the arrow keys and `Enter`, or press `Esc` to cancel. A row with no link ignores the key. The key does nothing while you add, edit, or confirm a delete. The footer shows the key when the selected row has a link.

When Ask creates a page, it records the source in the `sources` entries of the page. The footnote in the page names the source. Open the source from the sources folder. When you write a link in a property yourself, put it in quotes, such as `"[[Project plan]]"`. Without the quotes, the property shows as `[]` and has no link to follow. A link in a property is not a note link. It does not create a backlink, and the orphan check ignores it.

![The properties window in the terminal app](/img/tui-properties.png)

## Saved searches

Press `Ctrl+D` in a search to save it under a name. Press `F3` to see your saved searches. Type `?` in any search box to use one by name.

## Pinned notes

You can pin up to nine notes. Press `Ctrl+B m p` to pin or unpin the open note. Press `Ctrl+B 1` to `Ctrl+B 9` to open a pinned note.

## Clip a web page

Clipping saves the text of a web page as a note. Press `Ctrl+B n c`, or click `[+]` in the FILES header and pick Clip web page (`C`). Type an https address and press `Enter`.

- If the clipboard holds one https address, the dialog shows "Paste from clipboard: ADDRESS (Tab)" under the field. Click it, or press `Tab` to fill the field. Kimün reads the clipboard only when the dialog opens.
- A plain note goes in the folder that a new note would use. Its name comes from the page title. It has the property `source_url`, which holds the address. Press `F3` to change the folder.
- A plain note opens when the clip is done.
- The message "Clipping HOST…" is brief. The result appears when the fetch ends. A result that needs reading, such as a failure, opens a small window. Press `Esc` to close it. If another dialog is open at that time, Kimün leaves it as it is and shows the result in the footer.
- In a vault that is [set up as a wiki](@/using-kimun/wiki.md), the dialog saves a source by default. A source is a raw note in the sources folder. Press `F2` to save a plain note instead. A source does not open. A message names the note.
- If you clipped the address before, a message says "Already clipped as PATH." Kimün makes no second note.

Kimün loads only https addresses of public sites. It stops after 20 MB, 60 seconds, or 5 redirects. It saves text only. Images stay as links to the web. A page that needs a login or a script can fail with a message. It can also save as a very short note with a warning. In both cases, copy the text of the page and paste it into a new note.

## Quick note and journal

- `Ctrl+W` opens a box. Type a thought and press `Enter`. Kimün saves it in your inbox. Press `Shift+Enter` to save it and open it.
- `Ctrl+J` opens today's [journal](@/using-kimun/journal.md).

## Workspaces and settings

Press `F5` to switch [workspace](@/getting-started/workspaces.md). Press `Ctrl+,` or `F4` for Preferences.

## Mouse

| Action | What it does |
|---|---|
| Click | Focus a panel or select a row |
| Double-click a row | Open it |
| Right-click a note | Rename, move, or delete it |
| Right-click in the editor | Menu for the open note |
| Drag the divider | Resize the drawer |
| Click `props` or `backlinks` in the status bar | Open properties or the backlinks |

Kimün uses the mouse, so your terminal cannot use it for copy and paste at the same time. Hold `Shift` for one action. To turn this off, see [Troubleshooting](@/getting-started/troubleshooting.md#middle-click-paste-or-text-selection-does-not-work).
