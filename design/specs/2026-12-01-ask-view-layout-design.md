# Ask view layout: design

Date: 2026-12-01
Status: proposed. It comes from a UX review of the desktop Ask view on 2026-12-01. It has no plan yet.

## Goal

The desktop Ask view puts every command in one row of buttons above the composer. In a wiki vault the row holds seven buttons: Copy, Save as note, Regenerate, New, Lint wiki, Ingest and Zoom. This design gives each command a place near the object that it changes. It also makes the answers easier to read and removes copy that came from the terminal app.

This design changes the desktop app only. The terminal app keeps its layout, keys and words. The desktop app has no users yet, so its layout and copy can change freely.

## Problems found

The review compared the view with the gpui-kit design guides and with `.impeccable.md`. It found these problems.

1. The row mixes four scopes. Copy, Save as note and Regenerate act on the selected turn. New acts on the thread. Lint wiki and Ingest act on the vault. Zoom acts on the layout. No label says which scope a button has.
2. The turn commands are far from their turn. On a long answer, the question of the selected turn scrolls out of view. Nothing near the buttons then shows which turn Copy or Regenerate acts on.
3. The row wraps. At the default slot width, five buttons already need two lines, and seven buttons need three.
4. The selected turn fills its whole block with the selected background. On a long answer, the user reads most of the text on a highlight. The citations, in the accent color, lose contrast on that fill.
5. Every question uses the accent color, and so do the citations. The accent no longer marks one thing.
6. New deletes the thread at once, with no confirmation and no undo. The thread exists only in memory, so a misclick loses the conversation.
7. An empty thread is a blank area. It does not say what Ask does, and it does not show Ingest or Lint.
8. Lists in an answer show a literal `- ` and wrapped lines return to the left edge. The editor beside the view draws a bullet with a hanging indent.
9. The sources of a turn show as small muted text, `Sources (22) s`, at the end of the answer. The evidence for every claim reads as a footnote.
10. Several words come from the terminal app: `… thinking`, `✗`, `[r] retry`, `← Thread`, the bare key `s`, and the composer label `server unavailable`. The failed turn has no Retry button for a mouse user.
11. The Action group card says `Confirm` and `Proposed changes`, which do not name the result. It shows the digits 1 to 9 beside its rows for every user. While the group runs, the buttons change to the word `Running`.

## Decisions

### 1. The turn footer

Each answered turn gets a footer under its answer. If the turn has an Action group card, the footer comes after the card. The footer holds four ghost buttons, small size, in this order:

- `Copy`
- `Save as note`
- `Regenerate`
- `N sources`, for example `22 sources`, which opens or closes the Sources view of that turn. If the turn has no sources, this button does not show.

The footer shows on every answered turn, not only on the selected one. A click on a footer button selects that turn first, then runs the command on it. The scope of each command is then the turn that the user sees beside it.

A pending turn and a failed turn have no footer. A failed turn has its own `Retry` button, see decision 7.

`Regenerate` keeps its rules and its tooltip that says why it is off. The `N sources` button replaces the `Sources (n)` toggle. It keeps the element id `ask-sources-toggle`, its expanded state and its accessible name.

The keys on the turn list do not change: `y` copies, `e` saves, `r` regenerates and `s` opens the sources of the selected turn.

### 2. The answer context menu

A right-click on an answer opens a menu with these items:

- `Copy selection`. If no text in the answer is selected, this item is off. This is the present `Copy` item, renamed so that it differs from the footer `Copy`.
- `Copy answer`
- `Save as note`
- `Regenerate`

The menu items act on the turn under the pointer, and select it first.

### 3. The view header and the slot menu

The actions row above the composer is removed. The composer stays at the bottom of the view, after a hairline.

The slot header of Ask gets one ghost icon button beside the `⋯`. It starts a new conversation. Its tooltip says `New conversation` and shows its chord. It keeps the element id `ask-new` and its rules: it is off while Ask is busy, with the present tooltip that says why.

The slot menu (`⋯`) gets a hook. A view can add its own items above the shared items `Move view…` and `Close slot`, after a separator. A view that adds no items keeps the present menu. For Ask the items are:

- `New conversation`
- `Ingest…`
- `Lint wiki`, only in a vault that declares a wiki

Each item has the same enabled state and the same result as the present button. Ingest and Lint wiki are off while a turn or an Action group runs.

Zoom is a layout command that CONTEXT.md makes available to every view. It becomes a shared item of the slot menu for every view, above `Move view…`. The item says `Zoom` or `Leave zoom`, and shows the zoom chord. The word stays `Zoom`, because the glossary, the footer hint and the chord all use it. The Zoom button in the drill-in header of the narrow Sources layout goes away, and the slot menu takes its place there too.

This design adds no other items to the slot menus of other views. If a command acts on the whole view and users need it seldom, a later review can add it to the menu of that view. Controls that users need often, such as `+ New` and the sort button in Files, stay visible.

### 4. Discovery of Ingest and Lint

A menu alone hides a command from a user who never saw it. Ingest and Lint wiki therefore stay reachable in these places:

- the empty thread, see decision 5
- the composer placeholder, see decision 7
- the slot menu, see decision 3
- the palette and the leader chords `a i` and `a l`, which do not change
- a typed `ingest <URL or note>` or `lint`, which do not change.

Later use can show that a wiki vault needs Ingest often. If it does, the next step is a visible Ingest button in the header, in a wiki vault only. This design does not add it.

### 5. The empty thread

An empty thread shows a short text block at the top of the turn list, in the muted text color:

- One sentence that says what Ask does: `Ask a question about your notes. Answers cite the notes they come from.`
- A row of ghost buttons for starter actions: `Ingest a page or note`, and in a wiki vault also `Lint wiki`.

The buttons run the same commands as the slot menu items. When the server cannot answer, the block shows the reason and how to fix it, see decision 7, and no starter buttons.

### 6. Selection and emphasis

The selected turn no longer fills its whole block. The selection shows as a quiet fill behind the question line only. The answer stays on the normal background.

Questions use the normal text color, semibold, with more space above each turn than between the question and its answer. The accent color stays for citations and for links.

Selection still decides which turn the keys act on. The footer and the context menu act on their own turn, so the selection no longer needs to be loud.

### 7. Copy

These strings change. The terminal app keeps its own strings.

| Place | Now | New |
| --- | --- | --- |
| Pending turn | `… thinking` | `Thinking…`, muted, with the role Status |
| Failed turn | `✗ {message}` | `{message}` in the error color, no glyph |
| Failed turn hint | `[r] retry` | a `Retry` ghost button. Its tooltip shows the key `r` |
| Composer label | `Ask a question` above the input | removed. The input keeps the accessible name `Ask a question` |
| Composer placeholder | none | `Ask a question, or type ingest and a URL` |
| Composer, no server | label `server unavailable` | placeholder and empty-thread text: `Ask needs a server with a model. Set one up in Preferences, Server.` |
| Drill-in back button | `← Thread` | `Back to answers` |
| Sources key hint | `s` beside the toggle | removed. The tooltip of `N sources` shows the key |

When the server reports a more exact reason why it cannot answer, the text uses that reason and keeps the pointer to Preferences, Server.

### 8. The Action group card

- The heading `Proposed changes` stays.
- The confirm button says `Apply N changes`, where N is the count of ticked rows. If the user ticks or unticks a row, the count changes. With one row it says `Apply 1 change`. With no ticked row it is off.
- `Dismiss` stays.
- The digit hints 1 to 9 show only while the turn list has the keyboard.
- While the group runs, both buttons stay visible and off, and the confirm button says `Applying…`.

The keys do not change: `1` to `9` tick a row, `c` applies, `x` dismisses.

### 9. Undo for New

New conversation keeps the cleared thread and shows a notification: `Conversation cleared` with an `Undo` button. Undo puts back the thread, its selection and its drawn answers. The undo stays available until the user sends the next question, or for 10 seconds, whichever comes first. One cleared thread is kept, never more.

There is no confirmation dialog, because the action can be undone. Regenerate keeps its present behavior. The user guide says that Regenerate replaces the answer.

### 10. Lists in answers

The desktop app draws a list line in an answer with a bullet and a hanging indent, like the editor. A wrapped line starts under the text of the item, not under the bullet. Nested items indent one more step. Numbered items keep their number. The change is in the desktop drawing of the shared answer lines. The terminal app keeps its present look.

## Out of scope

- A multi-line composer.
- Items in the slot menus of other views, except the shared Zoom item.
- Any change to the terminal app.
- The trail UI.

## Open items

- The slot menu hook is shared code. The plan must make sure that every view keeps its present menu.
- The plan must make sure that the Zoom item works for the editor groups too, or it leaves the editor out.
- Pick the icon for New conversation from the icons that the app already uses.
- The user guide pages for Ask in `docs/` describe the actions row. They change with this work.

## Amendment, 2026-12-05: the composer takes several lines

"A multi-line composer" is no longer out of scope. Ask must accept long pasted text, such as "create a note summarizing this: <text>". The composer accepts several lines, and a long paste shows as a short chip such as "pasted 2,400 characters". See `design/specs/2026-12-05-ask-harness-design.md`, Q17.
