# Footnotes in the editor

Date: 2026-12-07. Status: approved on 2026-12-07. Decision record: `design/adr/0074-footnotes-render-in-the-editor-with-a-peek.md`. Glossary terms: Footnote and Footnote peek in `CONTEXT.md`.

## Intent

A wiki page cites every source with a footnote, `[^id]` in the text and `[^id]: text` at the end of the page. In the editor today, both show as raw Markdown. The user has two complaints. The raw markers make the text noisy. To read what a marker cites, the user must scroll to the end of the note and then find their place again.

This feature makes the editor show footnotes as footnotes, in the terminal app and in the desktop app. A marker reads as a quiet label. A follow on the marker opens a footnote peek, a small read-only box at the marker that shows the definition. From the peek, the user can jump to the definition and back.

## Goals

- A footnote marker reads as its label, with the brackets hidden off the cursor.
- The user reads a definition without leaving their place in the text.
- The user can jump from a marker to its definition and back, to edit the definition.
- Both apps behave the same, except where one app already has a surface that the other lacks (the Link menu, the facet view).

## Non-goals

- Inline footnotes, `^[text]`.
- A gathered list of footnotes at the end of the note. If a reading mode is built later, it can add one.
- A lint or a `wiki check` report for broken footnotes.
- The nvim backend of the terminal app. It draws its own text.
- Ask answers and the Sources preview. They keep their own Markdown rendering.
- A Link menu in the terminal app.
- A hover trigger for the peek.
- Numbered markers.

## Anti-goals

- The peek must never take typing away from the editor. A key that the peek does not use closes the peek and then acts in the editor, so no keystroke is lost.
- The marker must stay editable. When the cursor is on the marker, Reveal shows the raw `[^label]`, as for every other styled construct.
- The feature must not change how the editor styles other Markdown. All existing styling tests must still pass.

## Terms

The terms are in the glossary, `CONTEXT.md`. A footnote has two parts. The footnote marker `[^label]` sits in the text. The footnote definition `[^label]: text` sits on its own line and can continue on indented lines. The label pairs them, and one definition can serve many markers. A marker with no definition is a broken footnote. The footnote peek is the read-only box that shows a definition at its marker.

## Approaches

Three ways to see the definition were considered. The user picked A plus B.

- A, peek box. A follow on a marker opens a small box at the marker. The reader stays in place. It is a new overlay in each app.
- B, jump. A follow on a marker moves the cursor to the definition, and a follow on the definition label jumps back. It reuses the follow gestures and costs little, but the reader leaves their place.
- C, inline. The definition shows muted after the marker all the time. Rejected, because long citations make the text noisier, which is the first complaint.

A plus B means that the follow on a marker opens the peek, and the peek offers the jump. Waiting for reading mode was also rejected, see ADR-0074.

## Behavior

### The marker and the definition label

1. The shared editor parser (`tui/src/logic/editor/markdown/`) knows footnotes. Both apps draw a marker as its label in the link color, with `[^` and `]` hidden. The text `see [^wozniak-supermemo] for more` reads as `see wozniak-supermemo for more`.
2. A definition line draws its `[^label]:` start the same way: the label in the link color, with `[^`, `]` and `:` hidden. The definition text that follows keeps the usual inline styling.
3. A broken marker draws its label in the error color.
4. Both follow Reveal. With the cursor on the marker or the definition label, the raw text shows with the sigils muted.
5. Labels match as in CommonMark. Case does not matter, and a run of spaces counts as one space. So `[^Wozniak]` finds `[^wozniak]:`.
6. When two definitions have the same label, the first one counts. The second one draws as a normal definition, but no marker reaches it.
7. A marker or a definition in a code span, a code block or the front matter is plain text, as for links.

### Opening the peek

8. The follow gestures that follow a link today open the peek on a marker: a double-click, a Ctrl-click, and the `FollowLink` shortcut (Ctrl-U in the terminal app). A single click only places the cursor, as today.
9. In the desktop app, a right-click on a marker opens the Link menu with these items: Peek footnote, Go to definition, Copy label. On a definition label the items are Go to reference and Copy label. On a broken marker the items are Peek footnote and Copy label. Each item has a single menu letter, like the other Link menu items. The planner picks letters that do not clash.
10. In the terminal app, a right-click on a marker opens the note menu, as a right-click on a link does today.
11. Nothing opens on hover.

### The peek

12. The peek opens below the marker. Near the bottom edge, it opens above the marker.
13. The peek is at most 60 columns wide in the terminal app, and the matching width in the desktop app. It is at most 10 lines high. A longer definition scrolls inside the peek.
14. The peek shows the whole definition, with its indented continuation lines, in the editor's inline styling. It is read-only.
15. The peek shows a "Go to definition" row. A click on the row, or the follow shortcut, jumps to the definition.
16. A click on a link in the peek follows that link, as a follow on it in the editor does. A keyboard user follows a link from the definition after the jump, because the follow shortcut in the peek always jumps.
17. For a broken marker, the peek says "No definition for `[^label]`" and has no "Go to definition" row.
18. The peek leaves the keyboard to the editor, with three exceptions. Esc closes the peek. The follow shortcut jumps to the definition. Page Up and Page Down scroll a long definition. Every other key closes the peek and then acts in the editor as usual.
19. A press outside the peek or any cursor move closes it. At most one peek is open in the window. If its group closes, shows another note, or the note text changes, the peek also closes.

### The jumps

20. A jump to the definition puts the cursor at the start of the definition text and scrolls it into view.
21. A follow on a definition label jumps back. If the user arrived by a jump, it goes to the marker the user came from. Otherwise, it goes to the first marker with that label in the note. A definition that no marker uses does nothing on a follow.
22. The editor remembers the marker the user came from until the next follow in that group. If that marker is gone, the jump goes to the first marker with that label.
23. A jump back puts the cursor at the start of the marker.
24. The app has no back and forward history, and these jumps add none.

### The facet view (desktop app)

25. Markers and definition labels in a facet view chunk get the same styling.
26. In the facet view a single click follows, so a single click on a marker opens the peek. The peek shows the definition from the whole note. This is also true if the facets hide the chunk that holds the definition.
27. In a facet view peek, "Go to definition" opens the note in an editor at the definition line. It uses the jump that a chunk already has: a new tab, or the pane that already shows the note.
28. The Link menu in the facet view has the same footnote items as in the editor.
29. In the facet view, a single click on a definition label, or "Go to reference" in its Link menu, opens the note in an editor at the first marker with that label. It uses the same jump as rule 27. A definition that no marker uses does nothing.
30. The facet view has no editor cursor. So in the facet view, Esc, a press outside the peek, a scroll of the view, or a change of the picks closes the peek. Page Up and Page Down scroll the peek. Every other key closes the peek and then acts in the facet view as usual. This choice is the spec writer's call, because it is the closest match to rules 18 and 19.

## Architecture

- Core owns the footnote model. A function in core reads a note text and returns its markers and its definitions with their ranges and labels, and the pairing between them. It applies rules 5 to 7. The likely home is `core/src/note/content_extractor.rs`, beside the link spans. It touches no files, so it is a plain function over text.
- The shared editor parser adds element kinds for a marker and a definition label. It hides the sigils through the existing sigil and Reveal machinery. The styling takes the markers, the definitions and their pairing from the core footnote model over the whole note, and not from the footnote events of pulldown-cmark. The editor parser re-parses only a slice of the note as the user types. In GFM mode, pulldown-cmark gives no event for a marker whose definition is outside the parsed text. So it cannot tell a broken marker from a good one (rule 3). The parser keeps its pulldown-cmark options as they are. This choice is the spec writer's call.
- When a definition is added or removed, markers far from the edit can change between the link color and the error color. The planner decides how the editor finds the rows to draw again.
- `FollowTarget` (`tui/src/logic/editor/claim.rs`) gets footnote variants: a marker with its label, and a definition label. The follow logic stays in the shared logic layer, and each app performs the result with its own surfaces.
- Each app draws its own peek. The desktop app anchors it like the Link menu (`gui/src/workspace/link_menu.rs`, `menu_overlay.rs`). The terminal app draws a bordered box over the editor text. Whether the peek becomes an editor claim holder, as the autocomplete popup is, is the planner's call, but rule 18 must hold.
- The Link menu items (`link_menu_items`) learn the footnote cases.

## Testing

- Core: unit tests for the footnote model, with the cases in rules 5 to 7, a definition with continuation lines, and a broken marker.
- Parser: tests that a marker and a definition label hide their sigils and reveal under the cursor. Tests that a marker turns to the error color when its definition is removed, and back when it is added again. All existing styling tests must still pass.
- Logic: tests for the follow on a marker, on a definition label, the remembered marker, and the fallback to the first marker.
- Each app: tests for opening, scrolling, and closing the peek, for the key rules in rule 18, and for the Link menu items. The desktop app also tests the facet view peek and its jump.
- A hand check in both apps on a real wiki page.

## Docs

- Update `docs/content/using-kimun/tui.md` and `docs/content/using-kimun/desktop-app.md` with how footnotes look and how to peek and jump.
- The user writes the release note.

## Left to the planner

- The menu letters for the footnote items.
- Whether the peek is an editor claim holder.
- The exact width of the desktop peek, matched to 60 terminal columns of the editor font.

## Amendment, 2026-12-07: planner decisions

The plan is `design/plans/2026-12-07-footnotes-plan.md`. The user approved the first three changes on 2026-12-07.

- Rule 9 changes. The desktop Link menu has no menu letters today. It takes only Up, Down, Enter and Esc. So the footnote items get no letters either, like every other Link menu item.
- Rule 19 changes. A wheel scroll in the editor also closes the peek, as it closes the autocomplete popup and the facet view peek.
- The developer builds the feature on a branch named `footnotes`.
- Rule 13: the limit of 10 lines counts the "Go to definition" row. The desktop peek is 60 editor cells wide, as the autocomplete popup measures them.
- The peek is not an editor claim holder. In the terminal app, Esc, Page Up and Page Down already reach the editor component, and the follow shortcut reaches the follow executor. The desktop app routes the peek keys in a capture handler on the workspace root, which also serves the facet view.
- The redraw of far rows: the parse result never holds the broken state. The display keeps the set of defined labels and derives a broken-marker overlay for the visible rows on every frame. Overlays are rebuilt every frame in both apps, so no far row needs a re-parse.
- Core owns one footnote syntax: line scanners for a marker and a definition, and a whole-note model built on them. The editor parser uses the scanners per line. The follow, the peek and the jumps use the whole-note model. A definition continues on lines indented by 4 or more spaces or a tab.
- A one-word definition, `[^woz]: Wozniak`, is a link reference definition for pulldown-cmark. The parser shows the definition text anyway, and the marker stays a footnote, not a link.
- A marker and a definition label draw in the link color without an underline.
- "Copy label" copies the marker syntax `[^label]`.
