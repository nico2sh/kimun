+++
title = "Desktop app"
weight = 10
+++

# Desktop app

The desktop app is a normal window. It uses the same notes, settings, themes, and search as the [terminal app](@/using-kimun/tui.md). You can use both apps on one workspace.

The desktop app is new. The developer tests it on Linux. The Windows and macOS builds can have rough edges.

To start it, open Kimün from your application menu. To open one note, run `kimun-gui path/to/note.md`.

## The window

![The desktop app with several views open: Files, Find, the editor, and Ask](/img/gui-views.png)


- The rail is a strip at the edge. It lists the views: FILES, FIND, TAGS, LINKS, and OUTLINE. If you set an [AI provider](@/using-kimun/ai.md#set-an-ai-provider), it also lists ASK. Click a view to open it.
- Views sit in slots next to the editor. Drag a view by its slot header to move it. Drag it to an edge of the window to give it a new slot. Drag a divider to resize a slot.
- The footer shows the note path, the cursor position, the backlink count, and whether the note is saved.
- Press `Alt+M` (`Cmd+Option+M` on macOS) to zoom the view that has focus. Press it again to go back. In a tab with several panes, zoom shows the current pane only. The focus keys still move to the other panes, and the zoom then shows the pane they reach. The `⋯` menu in the header of every side view also has `Zoom`. If you open a note from a zoomed Ask view, the zoom ends and the footer shows `Back to Ask`. Click it to zoom Ask again.
- To hide or show the rail, press `Alt+A` (`Cmd+Option+A` on macOS). To move it to another edge, use `Rail position` in Preferences.

On macOS, use `Cmd` in place of `Ctrl`.

## Tabs and panes

A tab holds one or more panes. A pane shows one note. Press `Ctrl+T` to open a new tab with an empty pane. Open a note in it with `Ctrl+O`.

- With two tabs or more, a tab strip shows above the editor. Each tab shows the name of its note, and a dot when the tab has unsaved text.
- Click a tab to show it. Press `Ctrl+Tab` and `Ctrl+Shift+Tab` to go to the next and the previous tab.
- Press `Ctrl+W`, or click the small cross on a tab, to close the tab. Kimün saves the text first. In vim mode, `Ctrl+W` closes the tab only in normal mode.
- Press `Alt+Shift+R` to open an empty pane to the right of the current one. Press `Alt+Shift+D` to open one below it. Press `Alt+Shift+W` to close the current pane. If you close the last pane of a tab, the tab closes.
- With two panes or more in a tab, each pane has a header. It shows the note name, a dot for unsaved text, and a small cross that closes the pane.
- A note is open in one pane only. If you open a note that another pane shows, the keyboard moves to that pane.
- Press `Alt+Shift` and an arrow key to move the current pane. It swaps places with the pane on that side. If no pane is on that side, it moves to that edge of the tab and fills the whole width or height of the tab. A pane that already fills that edge stays. While a pane is zoomed, these keys do nothing and a message tells you to leave zoom first.
- On Linux and Windows, `Alt+Shift+Left` and `Alt+Shift+Right` do not select by word in the editor. Use `Ctrl+Shift+Left` and `Ctrl+Shift+Right`.
- To move a pane with the mouse, drag it by its header. Drop it on the edge of another pane to place it on that side. Drop it on the middle of another pane to swap the two. Drop it on a tab to move it into that tab. Drop it on the plus button to move it into a new tab. Press `Esc` to cancel.
- Drag the line between two panes to resize them.
- Kimün remembers the tabs, the panes, and the note in each pane for each workspace. When you start Kimün again, they open as you left them. If a note was deleted or moved outside Kimün, its pane opens empty and Kimün tells you which note is gone.

On macOS, the pane keys use `Cmd+Option+Shift` in place of `Alt+Shift`, and the tab keys use `Cmd` in place of `Ctrl`, except `Ctrl+Tab`.

## The note menu

The note menu acts on a pane and its note. To open it, right-click in a pane (not in a facet view), click the small `...` button, or press `F2`. The button sits in the header of each pane when a tab has two panes or more. In a lone pane, it sits in the top right corner, dimmed until you point at the pane. While the pane shows a facet view, it is not dimmed.

The first items work on the note: Facet view, Properties, Rename, Move, and Delete. Press `F`, `P`, `R`, `M`, or `D` to pick one. In a facet view, the first items are Edit note and Properties (`E` and `P`). Rename, Move, and Delete are hidden there. The next items change the layout: Split right, Split down, New tab, Close pane, and Close tab. They show their keys. The menu hides an item that cannot work. For example, an empty pane shows only the layout items. Press `Esc`, click outside the menu, or press `F2` again to close it.

The menu also has `Facet view`. It shows the note in a read-only view that you can narrow by heading, tag, or link. You can tick tasks in it. See [Facet view](@/using-kimun/facet-view.md). In that view, the menu has `Edit note` to go back. A pane that shows a [collection](@/using-kimun/facet-view.md#collections) has no note, so its menu has the layout items only.

The funnel button beside the `...` button does the same as `Facet view` and `Edit note`: click it to open the facet view, and click it again to go back. The command palette has the same switch as `Toggle facet view`. It has no key by default. A pane that shows a facet view, and its tab, have a small funnel before the title.

## The link menu

Right-click a link or a tag (also called a label) in a note to open the link menu. The menu depends on the target:

- A link to a note: Open, Open in new tab, Open in split right, Open in split down, and Copy link.
- A link to an attachment: Open, Open in new tab, Open in default app, and Copy link.
- A link to a web address (`http` or `https`): Open in browser and Copy link.
- A link that Kimün cannot follow, for example a `mailto:` link: Copy link only.
- A label: Search for label and Copy label.

If the note is already open in a pane, Kimün goes to that pane and does not open it again. In a [facet view](@/using-kimun/facet-view.md#click-in-the-text), the menu has no plain Open item.

If you right-click with text selected in an editor, Kimün copies the text and opens no menu. In a facet view, a right-click with text selected does nothing. A right-click on plain text opens the note menu. While the find bar is open, a right-click on a link also opens the note menu.

## The row menu

Right-click a row in FILES, FIND, LINKS, or the pinned notes to open the row menu. The items depend on the row:

- A note: Open, Open in new tab, Open in split right, and Open in split down. Then Copy path, Pin note (or Unpin note), and Reveal in file browser. Then Rename…, Move…, and Delete….
- A folder: Copy path. Then Rename…, Move…, and Delete….
- An attachment: Open, Open in new tab, and Open in default app. Then Copy path and Reveal in file browser. Then Rename…, Move…, and Delete…. An attachment has no Pin item. Only notes can be pinned.

In FILES, the menu has no Reveal in file browser item. If the note or file was moved or deleted, Open and Reveal show an error and open nothing.

## New notes and directories

- Press `Ctrl+N` to make a note. Type its name and press `Enter`. The note goes in the folder that FILES shows, or in the folder of the open note. A name with slashes, such as `projects/ideas`, makes the folders for you. Start the name with `/` to begin at the top of the vault.
- Press `Ctrl+Shift+N` to make a directory. It takes the same kind of name.
- The window shows the folder it will use. Click `Change…` to pick another one: type to filter the list, use `Up` and `Down`, and press `Enter` or click a folder. `Esc` closes the list first, then the window.
- The window shows where the entry will go, and tells you if the name is already taken or is not allowed.
- The `+` button in FILES opens a small menu with both choices. If you type a name in the FILES filter or in the note finder and nothing matches, pick `Create: …` to open the same window with that name filled in.
- You can also press `Ctrl+Shift+B n n` for a note and `Ctrl+Shift+B n d` for a directory.

## Clip a web page

Clipping saves the text of a web page as a note. Press `Ctrl+Shift+P` and pick "+note · clip web page", or click the `+` button in FILES and pick Clip web page. You can also press `Ctrl+Shift+B n c`. Type an https address and click `Clip`.

- If the clipboard holds one https address, the window shows "Paste from clipboard: ADDRESS (Tab)" under the field. Click it, or press `Tab` to fill the field. Kimün reads the clipboard only when the window opens.
- A plain note goes in the folder that a new note would use. Its name comes from the page title. It has the property `source_url`, which holds the address. Click `Change…` to pick another folder.
- A plain note opens when the clip is done.
- In a vault that is [set up as a wiki](@/using-kimun/wiki.md), the window saves a source by default. A source is a raw note in the sources folder. The window shows both choices, `Wiki source` and `Plain note`. Click one, or press `F2`, to switch. A source does not open. A message appears with an `Open` button.
- If you clipped the address before, a message says "Already clipped as PATH." The message has an `Open` button. Kimün makes no second note.

Kimün loads only https addresses of public sites. It stops after 20 MB, 60 seconds, or 5 redirects. It saves text only. Images stay as links to the web. A page that needs a login or a script can fail with a message. It can also save as a very short note with a warning. In both cases, copy the text of the page and paste it into a new note.

## Search

Click FIND in the rail, or press `Ctrl+K`. Type a query and the results update as you type. Click a result to see more of it. In this example, `<carlos or:title` finds the notes that link to `carlos`, sorted by title.

![The Find view with a query, a list of results, and a preview](/img/gui-find.png)

To read all the results as one document, click `Open as collection` in the tool bar of FIND. See [Collections](@/using-kimun/facet-view.md#collections).

## Write a note

- Type `[[` to link to another note. Type `#` to add a tag. Press `Tab` or `Enter` to accept a suggestion.
- Hold `Ctrl` (`Cmd` on macOS) and click a link to open it. The mouse pointer over a link is a pointing hand only while you hold `Ctrl` (`Cmd` on macOS).
- A double-click selects a word, and a triple-click selects the whole line. If you drag after a double-click or a triple-click, the selection grows by whole words or whole lines.
- Outside vim mode, `Down` on the last line moves the cursor to the end of the note, and `Up` on the first line moves it to the start. With `Shift`, the selection grows to the same place.
- Press `Ctrl+F` to find text in the note.

### Footnotes

A footnote has two parts. The marker `[^label]` sits in the text. The definition `[^label]: text` sits on its own line. The editor shows each marker as a small raised number, such as ¹, in the link color. The numbers follow the order in which the labels first appear as markers. A second marker with the same label shows the same number. The definition line shows the number of its label before the text. A definition that no marker uses shows its label. If no definition has the label of a marker, the marker shows in red. To see and edit the label as you typed it, move the cursor onto the marker or onto the definition label.

To read a footnote without leaving your place, open the peek on its marker. The peek is a small box under the marker that shows the definition. If there is no room under the marker, the peek opens above it. The peek is as wide as its text, up to 60 characters. Its first line shows the number and the label, such as `¹ woz`. Open it as you follow a link: hold `Ctrl` (`Cmd` on macOS) and click the marker, or put the cursor on it and press `Ctrl+Enter` (`Cmd+Enter` on macOS).

While the peek is open, these keys work:

- `Ctrl+Enter` (`Cmd+Enter` on macOS) moves the cursor to the definition. A click on Go to definition in the peek does the same.
- `Page Up` and `Page Down` scroll a long definition. The mouse wheel over the peek also scrolls it.
- `Ctrl+C` (`Cmd+C` on macOS) copies the text you selected in the peek. The peek stays open. Drag, double-click, or triple-click in the peek to select text. If nothing is selected in the peek, the key closes the peek and copies in the editor.
- `Esc` closes the peek.

Any other key closes the peek and then acts in the editor. A click outside the peek, a cursor move, or a scroll of the note outside the peek also closes it. Click a link in the peek to follow it.

To go back from a definition, follow its label. The cursor moves to the marker you came from, or to the first marker with that label.

Right-click a marker to open the link menu with Peek footnote, Go to definition, and Copy label. If the note has no definition for the marker, the menu has no Go to definition. On a definition label, the menu has Go to marker and Copy label. Copy label copies the marker, such as `[^label]`.

In a [facet view](@/using-kimun/facet-view.md), one click on a marker opens the peek. A marker shows the number that it has in the whole note. The peek shows the definition from the whole note, also when the picks hide it. Go to definition opens the note at the definition. A click on a definition label, or Go to marker in its link menu, opens the note at the first marker with that label. A facet view has no cursor. So in a facet view, these close the peek: `Esc`, a click outside the peek, a scroll of the view, and a change of the picks. `Page Up` and `Page Down` scroll the peek. Any other key closes the peek and then acts in the facet view.

### Tables

If the cursor is outside a table, the editor draws the table as a grid. The columns line up, and thin lines separate the cells. The header row is bold. If the cursor is in any row of the table, the whole table shows its text as you typed it, so you can edit it. The pipes stay muted and the header stays bold.

A click in a grid moves the cursor there. The table shows its text when you release the mouse button. A table inside a list item or a blockquote never draws as a grid. It always shows its text. A table of more than 256 rows is slower to edit: each key reparses the whole note. In a long note, a key in such a table can draw one frame without Markdown styling.

A table that is wider than the editor scrolls sideways. A `›` at the right edge or a `‹` at the left edge marks a cut side. An edit to the note, or closing it, scrolls each table back to its first column. To scroll a wide table, point at it and swipe sideways, or hold `Shift` and use the wheel.

In a [facet view](@/using-kimun/facet-view.md), a table row shows under the header of its table. A facet view has no cursor, so its tables always show as a grid. A sideways swipe over a wide table scrolls it, and so does `Shift` with the wheel. A swipe up or down scrolls the view.

### Images

The desktop app shows an image inside the note. Put the image on a line of its own with `![alt](path)` or with `![[name]]`. The image shows below that line. The terminal app shows no images.

- When the cursor is on the line, the line shows as plain text and the image shows below it. Move the cursor away and the line gives way to the image.
- The image can be in your vault or on the web. A web image does not load until you ask. See [Remote images](#remote-images).
- Kimün shows PNG, JPEG, GIF, WebP, and SVG files. A GIF shows its first frame only.
- An image shows at its natural size. It is never wider than the text. It is never taller than 60% of the height of the pane.
- If the image is missing or Kimün cannot read it, a short note shows in its place.
- Point at an image to see its alt text.
- Click an image to put the cursor on its line. Hold `Ctrl` (`Cmd` on macOS) and click the image to show the image file in the attachment view. When the cursor is on the line, you can also hold `Ctrl` (`Cmd` on macOS) and click the embed text, such as `![alt](path)`. The pointer shows a hand where such a click opens the image. Right-click the image to open the row menu of the image file. The menu has the items for an attachment, with Reveal in file browser.
- If you rename or move an image, Kimün does not update the notes that use it. Change the path in those notes yourself.
- Paste an image with `Ctrl+V` (`Cmd+V` on macOS), as in the terminal app. Kimün saves it as a PNG file in `/assets/` and adds the link at the cursor. A pasted image can be PNG, JPEG, GIF, WebP, BMP or TIFF. If the clipboard holds another kind of image, such as SVG, Kimün pastes the text that came with it, when your system offers that text.
- The clipboard can hold an image and text together. In that case, `Ctrl+V` pastes the image on Windows and on Linux with X11. On macOS and on Linux with Wayland, `Cmd+V` or `Ctrl+V` pastes the text.

Images also show in other views. They use the same sizes and formats as in the note.

- The facet view shows an image in place of its line. A chunk never shows the raw line.
- The search preview and the Ask source reader keep the raw text of the note. An image line becomes the picture. If the line holds a search match, the raw line shows first and the picture shows below it. In the source reader, the marked section plays the part of the match.
- Only the first 100 images of a note show in a preview. A facet chunk also shows only its first 100 images. A preview reads only the first 256 KB of a note.
- Point at a picture to see its alt text. There is no click and no menu on a picture in these views.

### Remote images

A note can embed an image from the web with `![alt](https://host/path)`. A remote image can tell its server that you opened the note. For this reason Kimün loads nothing until you ask.

Each remote image first shows a placeholder. The placeholder names the host and has two actions.

- **Load** fetches this one image.
- **Always load from** fetches this image and allows the host. An allowed host is a host whose images load on their own.

The placeholder looks the same in the note, the facet view, the search preview, and the Ask source reader. You can use both actions in all four places.

How it works:

- An allowed host is one exact name. `cdn.example.com` does not allow `example.com` or `tracker.example.com`.
- An image on an allowed host loads on its own once it is on screen. In the note, the image on the line that you edit waits until you leave that line.
- Kimün saves each loaded image in a cache in its own folder, never in your vault. A saved image shows with no network request, so it also shows offline. A changed image keeps its old saved copy until you reload it.
- The cache can hold 200 MB. When it is full, the oldest copies go first.
- A redirect to a host that is not allowed stops and names the new host. **Load** there lets that one address follow the redirect until you close the app. **Always load from** allows the new host.
- Kimün never loads an `http` address. The note says "Not loaded: http is not secure".
- A remote address can point at a device on your own network. Click **Load** only for addresses that you trust.
- Kimün never checks where a host name points, so it also loads from an allowed host whose name points at an address in your own network.
- Kimün checks the certificate of the server with the certificate store of your system. On a network that inspects HTTPS traffic, remote images load when the certificate of that network is installed in your system. The `SSL_CERT_FILE` environment variable replaces the system store with the certificates in that file.
- Kimün draws PNG, JPEG, GIF (first frame), and WebP. It does not draw an SVG or any other format.
- An image can be at most 20 MB and at most 64 megapixels. A load stops after 15 seconds without data, and after 60 seconds in total.
- Kimün loads at most 2 images at a time from one host. If a server answers that it is busy or gets too many requests, Kimün waits a few seconds and tries once more.
- If a load fails, the placeholder gives a short reason and a Retry action. Kimün does not save the failure.

In the note, right-click a loaded remote image to open its menu.

- **Open in browser** opens the address in your default browser.
- **Copy image address** copies the address.
- **Reload** fetches the image again. The new image replaces the saved copy. If the fetch fails, Kimün keeps the old saved copy and shows it.
- **Clear image cache** removes the saved copy of this image only. On an allowed host, the image loads again at once.

Hold `Ctrl` (`Cmd` on macOS) and click a loaded remote image, or press `Ctrl+Enter` on its line, to open the address in your browser. A placeholder acts only through its buttons. The facet view and the preview show a loaded image with its tooltip only.

If a saved copy is damaged, the note shows a failure note and the image has no menu. Use **Clear cached images** in Preferences to remove it.

Open Preferences and choose Remote images to manage this feature.

- The list shows each allowed host in alphabetical order. Click a host to select it. Or press `Tab` to move to the list, then press Up and Down. **Remove** (or the Delete key) takes the selected host off the list and asks nothing. The saved copies of that host stay, and **Always load from** allows the host again.
- **Clear cached images** removes every saved copy. The cache size shows next to it. Every address starts again from its placeholder. Images on allowed hosts load again once they are on screen.

### Images in the attachment view

When you open an image file, the image shows in the attachment view, below the header. This view is different from a note. The image can use the whole area.

- The image shows at its natural size. It is never larger. If it does not fit, Kimün scales it down to fit the whole area, both width and height. It stays in the center and there is no scrolling.
- The image fits again when you resize the window or the panel.
- A GIF shows its first frame only. A photo that was rotated by the camera shows upright.
- An SVG file shows as a picture. Its text does not show. Use Open externally to read the text.
- If Kimün cannot draw the file, the view shows "No preview" and gives the reason. The file may be missing, over 20 MB, or damaged.
- Other binary files, such as a zip or a PDF, show "No preview" and "Open it externally to view it." Text files still show their text.
- The size and date in the header do not update if the file changes while the view is open. Open the file again to refresh them.

## Properties

Properties are facts about a note, such as `status` or `due`. The footer shows how many a note has. Click it to open the list. Use `Add`, `Edit`, and `Delete`, or press `A`, `E`, and `D`.

A property value can hold a link to a note, such as `[[Project plan]]`. A link shows as underlined text. Click it. The window closes and the note opens. If the note is missing or the name fits more than one note, you see the same message as in the editor. A row with several links, or a link after other text, shows a marker such as `+2` or `link`. Click the marker to see all the links of that row. Use `Back` or press `Esc` to return to the list.

When Ask creates a page, it records the source in the `sources` entries of the page. The footnote in the page names the source. Open the source from the sources folder. When you write a link in a property yourself, put it in quotes, such as `"[[Project plan]]"`. Without the quotes, the property shows as `[]` and has no link to follow. A link in a property is not a note link. It does not create a backlink, and the orphan check ignores it.

![The properties window of a note](/img/gui-properties.png)

## Ask actions

Ask can change your notes, lint your wiki, and ingest a source. These actions need Ask: an [AI provider](@/using-kimun/ai.md#set-an-ai-provider). The desktop app and the terminal app share the same rules and the same text. This section describes only what is different in the desktop app.

### Answers

Each answer has a row of buttons under it: `Copy`, `Save as note`, `Regenerate`, and a button with the number of sources, such as `22 sources`. The buttons act on the answer above them. `Copy` copies the answer. `Save as note` saves it as a note. `Regenerate` asks the question again and replaces the answer. The sources button opens or closes the Sources view of that answer.

In a vault with a wiki, the row also has `Save to the wiki`, after `Save as note`. It saves the answer as a wiki page and opens it. See [Save an answer to the wiki](@/using-kimun/ai.md#save-an-answer-to-the-wiki).

To use the same items with the mouse, right-click an answer. The menu has `Copy selection`, `Copy answer`, `Save as note`, and `Regenerate`. In a vault with a wiki, it also has `Save to the wiki`. If no text is selected, `Copy selection` is off.

If an answer fails, a `Retry` button shows under the message. A list in an answer shows bullets, and a long item wraps under its own text.

### Start a new conversation

Click the `+` button in the Ask header to start a new conversation. The message `Conversation cleared` shows with an `Undo` button. Click `Undo` to bring the conversation back. `Undo` stays for about 10 seconds. It goes away sooner if you send a new question. The `+` button and the `New conversation` item are off while Ask answers or runs changes. They are also off when the conversation is empty or nothing can answer.

### The Ask menu

The `⋯` menu in the Ask header has these items:

- `New conversation` starts a new conversation, as the `+` button does.
- `Ingest…` adds a web page or a note to your vault.
- `Lint wiki` checks your wiki and explains the problems. It shows only in a vault with a wiki.
- `Zoom` zooms the view. While the view is zoomed, the item says `Leave zoom`.
- `Move view…` and `Close slot` work as in every view.

The items `Ingest…` and `Lint wiki` are off while Ask answers or runs changes. They are also off when nothing can answer.

If the conversation is empty and Ask can answer, Ask tells you what it does. It shows the buttons `Ingest a page or note` and, in a vault with a wiki, `Lint wiki`. If nothing can answer, it shows no buttons and says `Ask needs an AI provider. Set one in Preferences, AI provider, or run kimun llm set.` If your `llm.toml` has a mistake, it shows that error instead.

### Proposed changes

When Ask proposes changes, a card titled `Proposed changes` shows under the answer. Each change has a row with a checkbox and the same text as in the terminal app. The card also has the buttons `Apply N changes` and `Dismiss`. N is the number of ticked rows. Ask can show up to 15 changes. A line below the rows tells you how many changes are hidden. It shows only when Ask proposed more than 15 changes or a change that cannot be used. The apply button is off while no row is ticked. A card with nothing to apply shows only `Dismiss`. A delete row starts with its checkbox empty, and a line below the rows says that a delete runs only if you tick it. Nothing runs before you press `Apply N changes`. For the list of changes and how they run, see [proposed changes](@/using-kimun/ai.md#proposed-changes).

While the changes run, both buttons are off and the first one says `Applying…`. After a run, each row shows `done`, `done (already saved)`, `failed` with the reason, or `not run`. The card of the last changes you applied then has an `Undo` button. Click it, or press `u` when that answer is selected, to take the changes back. While the undo runs, the button says `Undoing` and is off. For what undo takes back and what it leaves alone, see [undo the last changes](@/using-kimun/ai.md#undo-the-last-changes).

After you ask, the keyboard stays in the question box. Press `Esc` to move it to the answers, and select the answer you want. The digits then show beside the rows, and these keys work:

- `1` to `9` tick or untick the change with that number.
- `c` runs the ticked changes.
- `x` dismisses the card.
- `w` moves every new note or added text that can move between the wiki and your notes.

You can also click a row to tick or untick it, and click a button to press it. Each row says where the change lands, such as `in the wiki`. In a vault with a wiki, a new note or added text has `Move to your notes` or `Move to the wiki` under its row. Click it to move that change before you apply it. When a new note comes from a source that a note of yours already has, its row names that note and has `Append instead` under it. Click it to add the text to the note you have instead of making a new note. Rows 10 to 15 have no key, so click them.

### Lint and ingest

`Lint wiki` and `Ingest…` are in the Ask menu. If Ask can answer, an empty conversation also shows the buttons `Ingest a page or note` and, in a vault with a wiki, `Lint wiki`.

- `Lint wiki` checks your wiki and explains the problems. It shows only in a vault with a wiki.
- `Ingest…` adds a web page or a note to your vault. In a vault with a wiki, it adds the source to the wiki. In any other vault, it makes a summary note. It shows in every vault.

The leader chords `a l` and `a i` do the same as the menu items, and so do the palette rows. In a vault without a wiki, `a l` shows the message `This vault has no wiki. Lint needs a wiki.` While Ask is busy, `a l` and `a i` show `Ask is busy. Try again when the answer is done.` and start nothing.

`Ingest…` opens a chooser with one input. Paste or type a URL, then press `Enter` to ingest it. Or type part of a note name, then press `Enter` on the highlighted note. Press `Esc` to close the chooser. To ingest a text or Markdown file from your computer, drop it on the Ask view, or type `ingest` and its path in the question box. If you drop several files, Ask reads the first one and shows `Ask reads one source at a time, so it reads the first file only.` A PDF, an image or another file that is not text gives the message `Ask reads text and Markdown files only. Add the text to a note, or paste it into the message.` The first card and the follow-up turn work as in the terminal app. See [lint your wiki](@/using-kimun/wiki.md#lint-your-wiki) and [ingest a source](@/using-kimun/wiki.md#ingest-a-source).

### Tasks

A message that starts with `task:` starts a task: a bigger job with higher limits. The leader chord `a t` and the palette row `start a task` put `task: ` in the question box. Ask first shows an estimate card with the buttons `Approve` and `Cancel`, and sends nothing before you press `Approve` (or `a` when the turn list has the keyboard). `Cancel` (or `x`) leaves the line `Task cancelled.`. See [Run a bigger job as a task](@/using-kimun/ai.md#run-a-bigger-job-as-a-task).

After a lint, the pages to review show as numbered markers. Click a number to open the Sources view at that note.

### Notes that are open

When a run changes a note that is open, the editor loads the change. If you typed in the note and did not save, the editor keeps your text and shows a short message. This works the same in the terminal app.

## Shortcuts

Press `F1` to see every shortcut. These are the most useful:

| Shortcut | What it does |
|---|---|
| `Ctrl+K` or `Ctrl+Shift+F` | Search your notes |
| `Ctrl+Shift+P` | Command palette: find any command |
| `Ctrl+S` | Save |
| `F5` | Switch workspace |
| `F4` | Preferences |
| `Ctrl+Shift+B` | Start a command sequence. For example, `Ctrl+Shift+B f f` opens the note finder |
| `Ctrl+T` / `Ctrl+W` | New tab / close tab |
| `Ctrl+N` / `Ctrl+Shift+N` | New note / new directory |
| `Alt+Shift+R` / `Alt+Shift+D` / `Alt+Shift+W` | Split the pane right / down, close the pane |
| `Alt+Shift+Left` / `Right` / `Up` / `Down` | Move the pane (or the view that has focus) that way |
| `F2` | Note menu |
| `F7` | In FIND or the search box: build the query from a list of conditions |

### Change a shortcut

You can change a shortcut in [Preferences](#keyboard-shortcuts). You can also edit the file by hand.

Add a `[gui.keys]` section to `config.toml`. Write the action name, then the new shortcut. An empty list removes a shortcut.

```toml
[gui.keys]
SaveNote = "primary+s"
OpenFileBrowser = ["primary+e", "f7"]
```

`primary` means `Ctrl`, or `Cmd` on macOS. The terminal app does not use this list.

These are the same lines as in a [keymap file](#export-and-import), but under `[gui.keys]` and not `[keys]`. Kimün skips a line it cannot load and writes the reason to its log file. It shows no message. In this file, a shortcut that another action already has stays with that action. Only the Keyboard section and an import move shortcuts.

## Preferences

Press `F4` or `Ctrl+,`. The list on the left has these sections:

- Workspaces: add, rename, or remove a workspace.
- Appearance: pick the theme.
- Display: the editor font and size, reduce motion, the rail position, and the update check.
- Keyboard: change the shortcuts. See [Keyboard shortcuts](#keyboard-shortcuts).
- AI provider: the provider and the model that Ask uses. See [Set an AI provider](@/using-kimun/ai.md#set-an-ai-provider).
- Sorting, Indexing, Editor, and Wiki: the other settings.
- Wiki: set up a wiki or change its folders. Press `Ctrl+Shift+B v w` to set up the defaults. See [In the desktop app](@/using-kimun/wiki.md#in-the-desktop-app).

![The Display section of Preferences](/img/gui-preferences.png)

Click `Save` or press `Ctrl+S` to keep your changes. If you changed nothing, the button next to it reads `Close`. Once you change something, it reads `Cancel` and asks before it throws your changes away.

Reduce motion stops the bouncing logo and the loading spinners. The default, System, follows the animation setting of your operating system. Choose Reduce or Allow to override it.

If the title bar looks wrong on your desktop, add `window_decorations = "system"` to the `[gui]` section of `config.toml`. Restart the app to apply it.

### The folder chooser

The folder chooser is the panel where you pick a folder. The setup assistant, Preferences > Workspaces and Preferences > Keyboard open it. When you import a shortcut file, the same panel lists `.toml` files too, and you pick a file.

Type in the Location field at the top. The cursor starts there.

- Type part of a name to narrow the list. The best match comes first.
- Type or paste a path and press `Enter` to go there. A path starts with `~`, is a full path, or has a separator in it. `..` goes up one folder. A relative path starts from the folder that the panel shows.
- On Windows, type `D:\` to switch to another drive.

To pick a folder, click `Choose this folder` or press `Ctrl+Enter` (`Cmd+Enter` on macOS). If you typed a path, the panel picks that path. When you import, a path to a keymap file picks that file.

If a path does not work, a message appears under the field and goes away at your next key: `That folder does not exist`, `That is a file, not a folder`, or `That is not a .toml file`.

The list grows with the height of the window. Scrolling it does not scroll the page behind it.

These keys work in the panel:

- `Up` and `Down` move the selection.
- `Enter` opens the selected folder, or goes to the path you typed. When you import, it also picks a selected file.
- `Esc` clears the Location field. When the field is empty, `Esc` closes the panel. While you name a new folder, `Esc` closes that field first.
- `Alt+Up` (`Cmd+Up` on macOS) or `Backspace` in an empty field goes up one folder.
- `Ctrl+N` (`Cmd+N` on macOS) makes a new folder in the folder you see. The import panel has no new folder.

### Keyboard shortcuts

Open Preferences and choose Keyboard. The list shows every action in groups, such as Notes, Editor and Tabs. Each row shows the action and its shortcut. A row with no shortcut shows `none` in a muted color. The leader key is one of the rows, named Leader.

Some shortcuts work in one place only. The row says where, for example "editor only".

To find an action, type in the `Filter shortcuts` field. Type part of the name or the keys, for example `Ctrl+E` (`Cmd+E` on macOS). Press `Esc` to empty the field.

Each row has these buttons:

- `Change` sets a new shortcut.
- `Clear` removes the shortcut.
- `Reset` gives back the default. It shows only on a row you changed.

To change a shortcut, click `Change` on the row and press the new keys. Each action has one shortcut, so `Change` replaces the old one. Press `Esc` or click `Cancel` to keep the old shortcut.

A shortcut needs `Ctrl`, `Alt` or `Cmd`. A function key such as `F6` works alone. The section refuses a plain letter, number or symbol, because it types text. It also refuses editing keys such as `Enter` and `Tab` without one of the three, and the `+` key. It tells you why.

If another action already has the shortcut, the row warns "{shortcut} was {action}. Saving clears it there." The new row keeps it, and the other row loses it. Two actions can share a shortcut when they work in different places, for example in the editor and in the search box. The row says which one wins where.

A row can also warn you about a key that the editor uses, such as the key for undo. With the new shortcut, the editor no longer reacts to that key. In vim mode, vim reads some keys before Kimün does, so a shortcut on such a key can fail.

On macOS, `Cmd+Q`, `Cmd+W`, `Cmd+H` and `Cmd+M` always act at once, so you cannot use them. A shortcut with `Option` and a letter can fail in the editor, because that key types a special character.

Kimün keeps nothing until you click `Save`. Click `Cancel` to throw the changes away. Saved changes work at once. `Reset all` puts every shortcut back to its default.

If you lose the shortcut that opens Preferences, click CFG in the rail, then `Preferences…`. Click `Reset all` in the Keyboard section, then `Save`.

### Export and import

You can save your shortcuts to a file and load them on another computer. The Keymap file area sits below the list.

To export, make sure that the path in the Export field is the one you want, then click `Export`. The path starts as `kimun-keys-<system>.toml` in your home folder, where `<system>` is `macos`, `linux` or `windows`. Type another full path or one that starts with `~`, or click `Choose folder…`. Kimün creates a missing folder. It replaces a file with the same name without asking.

The file holds every shortcut, the default ones too. If a later version changes a default, importing the old file brings your shortcut back.

To import, type the path of the file in the Import field, or click `Choose file…`, then click `Import`. The list shows the shortcuts of the file in place of your unsaved changes. Click `Save` to keep them, or `Cancel` to throw them away.

If a line asks for a shortcut that another action has, the import takes it from that action, as `Change` does. Kimün lists each shortcut it moved. It also lists each line it cannot read, with the reason.

A file can move between systems with one limit. Linux and Windows have the same defaults. macOS has different ones. If you import a file from the other group, Kimün skips each line that only repeats the defaults of the system that wrote it. It says how many lines it skipped. The shortcuts you changed come across. The file says which system wrote it, so you can rename it. An older file without that information imports in full.

A keymap file looks like this:

```toml
platform = "macos"

[keys]
SaveNote = "primary+s"
OpenFileBrowser = ["primary+e", "f7"]
NewTab = []
```

- `primary` means `Cmd` on macOS and `Ctrl` on other systems.
- An empty list, as in `NewTab = []`, means no shortcut.
- An action that is not in the file keeps its default shortcut.

## Updates

The app checks for a new version when it starts. If you installed with the install script, click `Update now` in the message. Your open note is saved first. When the update is installed, click `Restart now` to start the new version, or `Later` to keep working. For other installs, the message shows how to update. An update of the desktop app also updates the terminal app that comes with it.

To turn off the check, clear `Check for updates on startup` in Preferences, in the Display section. Click `Check now` to look right away.

When the desktop app starts, it compares its version with the version of the terminal app. If the two versions differ, a red message names both versions. Two versions can break the notes index, so update the older app:

- If the desktop app is older, click `Check now` in Preferences, in the Display section.
- If the terminal app comes with the desktop app, the message tells you to check for updates in Preferences. See [The terminal app that comes with the desktop app](#the-terminal-app-that-comes-with-the-desktop-app).
- If the terminal app is from the install script and is older, the message has the button `Update the terminal app…`. Click it to replace the terminal app with the one that comes with the desktop app.
- If the terminal app is older in another case, run `kimun update` in a terminal.

If you keep two versions on purpose, click `Do not warn for these versions` in the message. If either version changes and the two versions still differ, the message shows again. This check runs even when the update check is off.

### The terminal app that comes with the desktop app

The desktop app can install the terminal app and keep it at the same version as the desktop app. Such a terminal app "comes with the desktop app": each update of the desktop app also updates it. The install script sets this up when you run it with no option. Preferences shows the state in the Display section, in the row that starts with `Terminal app:`:

- `Terminal app: comes with the desktop app, version X.Y.Z`: the desktop app updates the terminal app.
- `Terminal app: not installed`, with the button `Install terminal app`: click it to install the terminal app that comes with the desktop app. On Linux and Windows, it goes next to the desktop app. On macOS, it is a link to the terminal app inside `Kimun.app`, in the folder of the install script (usually `~/.local/bin`).
- `Terminal app: X.Y.Z`, with the button `Update with the desktop app…`: a terminal app from the install script is installed, at the same version or older. Click the button to replace it with the one that comes with the desktop app.

While the install runs, the row says `Terminal app: installing…`. Before the desktop app replaces a terminal app, it asks you in a dialog titled `Update the terminal app with the desktop app?`. The dialog names the file that it replaces. After the replacement, `kimun update` tells you to update the desktop app when a new version is out.

The desktop app never changes a terminal app that you installed with Homebrew or Cargo. Update that one with its own command. If the install fails, the old terminal app stays as it was, and a message gives the reason.

## Not available yet

These features are planned but not built in either app: notes from templates, a graph view, git sync, and export.
