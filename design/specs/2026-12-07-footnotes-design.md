# Footnotes in the editor

Date: 2026-12-07. Status: approved on 2026-12-07. Decision record: `design/adr/0075-footnotes-render-in-the-editor-with-a-peek.md`. Glossary terms: Footnote and Footnote peek in `CONTEXT.md`.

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

A plus B means that the follow on a marker opens the peek, and the peek offers the jump. Waiting for reading mode was also rejected, see ADR-0075.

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

## Amendment, 2026-12-07: markers show a superscript number

The user approved this change on 2026-12-07, after a hand check in the desktop app. A marker drawn as its bare label ran into the word before it, for example `by handwoz.`, and only the color set it apart. ADR-0075 has a matching amendment.

Three looks were considered:

- Muted brackets in both apps, `by hand[woz].` It keeps the label and costs little, but it is not superscript.
- A small raised label in the desktop app only. The editor is a grid of equal cells in both apps, so the small letters sit in full-width cells with gaps. The terminal app cannot raise text, so the two apps look different.
- A superscript number in both apps, `by hand¹.` Unicode has superscript forms of all ten digits, but not of every letter. The user picked this one.

The rules change as follows.

- Rule 1 changes. A marker draws as a superscript number in the link color, without an underline. The whole `[^label]` is hidden off the cursor, and the number takes its place. `see [^wozniak-supermemo] for more` reads as `see ¹ for more` when it is the first label in the note. A number of two or more digits uses one superscript digit for each digit, such as `¹²`.
- New rule 1a. Each distinct label key gets a number, in the order of its first marker in the note, from 1. A broken marker gets a number too. Markers in code and in the front matter count for nothing (rule 7). When the text changes, the numbers can change. Only the display changes, never the note text.
- Rule 2 changes. A definition line draws its `[^label]:` start as the number of its label in the same superscript, then a space, then the definition text. `[^woz]: Steve Wozniak` reads as `¹ Steve Wozniak`. A definition that no marker uses has no number. It keeps the old look: the label in the link color, with `[^`, `]` and `:` hidden.
- Rule 3 changes. A broken marker draws its number in the error color.
- Rule 4 stays. With the cursor on a marker or a definition label, the raw text shows with the sigils muted.
- Rule 14 changes. The peek shows a first line with the number and the label, such as `¹ woz`, above the definition. Rule 13 counts this line toward the limit of 10 lines. A broken marker's peek shows the same first line above "No definition for `[^label]`".
- Rule 25 changes. A facet view chunk numbers its markers and definition labels from the whole note, so a marker shows the same number in the facet view and in the editor.
- The non-goal "Numbered markers" is removed.
- The numbers come from the pass that already collects the defined labels when a parse lands. It adds one map from label key to number for each parse, and no work on each frame. The number draws in place of the hidden marker through the same mechanism as the image placeholders, so wrap, cursor and click mapping count the width of the number and not the width of the label.

The planner decides how the GUI draws a superscript digit that the editor font does not have, so that it still takes one cell.

## Amendment, 2026-12-07: planner decisions for the superscript numbers

The plan `design/plans/2026-12-07-footnotes-plan.md` (its amendment of the same date) fills these gaps in the amendment above.

- The number does not use the image placeholder path. That path draws text that the wrap does not count. Each digit draws in place of one hidden character of `[^label]` that is ASCII graphic. So the wrap, the cursor and the clicks count the right width.
- `[`, `^` and `]` always qualify, so a number of up to three digits always fits. If a number has more digits than the span has such characters, the span keeps the label look.
- A numbered definition with no space after `[^label]:` draws the space in place of one more hidden character.
- The desktop app draws a superscript digit in one cell, also from a fallback font. The existing grid code forces each one-cell character to the cell advance.
- The peek heading draws in the muted sigil color, in both apps.
- The peek number comes from the whole-note model in core, as the peek definition does. The marker number comes from the editor parse. They differ only for a marker in an HTML block.

## Amendment, 2026-12-07: one footnote model per revision

An architecture review of 2026-12-07 found two sources of footnote facts. The drawn number and the red mark came from the editor parse. The follow and the peek came from a second scan in core. Inside an HTML block, the two scans disagreed. So a marker drew red while its peek showed a definition, or drew one number while its peek showed another. The plan is `design/plans/2026-12-07-footnote-model-plan.md`.

The user decided on 2026-12-07 that the editor parse is the one rule for what is a footnote. The Architecture section changes as follows.

- Core still owns the footnote model, its label key, its pairing and its numbers. Core no longer applies rule 7 itself. Its builder takes the spans that count from the caller.
- The editor parse applies rule 7: a span in a code block row, an inline code span or the front matter rows does not count. The front matter rows come from core's `frontmatter_lines`.
- One model per revision gives the drawn number, the red mark, the follow, the peek and the jumps.
- A facet chunk receives the model of its whole note.

Two behaviors change. A marker in an HTML block now follows and peeks, as it already drew. While a large note waits for its first full parse, a follow on a marker does nothing, and the marker does not draw yet.

On 2026-12-07, a core scan of the whole note cost 2.6 ms at 5000 rows. At 1 MB it cost 13 to 15 ms. The editor parse budget for one keystroke is under 1 ms. This cost is why the rule moved to the editor parse.

## Amendment, 2026-12-08: one follow rule and one peek rule for both apps

The plan is `design/plans/2026-12-08-footnote-follow-and-peek-plan.md`. The follow rules are rules 15, 21 to 23, 27 and 29. The peek rules are rules 12, 13, 18, 19 and 30. Both sets now live in the shared logic layer, and both apps follow them. Where the two apps differed, the user decided on 2026-12-08:

- Rule 19: an editor peek closes on any cursor move since it opened, in both apps. The desktop app also closes it on a window resize, and on a group that is no longer shown. No visible change.
- Rule 13: both apps count the rows the same way: at most 10, with the heading and the "Go to definition" row. A terminal pane with fewer than 3 inner rows drops the heading. No visible change.
- Rule 13: in both apps the peek fits its content, up to 60 columns or editor cells. "Go to definition" sets the smallest width. On the desktop, a short definition now gets a narrow peek.
- Rule 12: near the bottom edge, the desktop peek opens above the marker, as the terminal peek does. The desktop already did this through gpui's `Anchored::attach`, so this needs no desktop code and is no visible change.
- Rule 19 and its amendment of 2026-12-07: a wheel step over the peek scrolls it, and a wheel step elsewhere closes it, in both apps. In the terminal, the wheel over the peek now scrolls a long definition.
- Rule 18: in the terminal, a key that the screen handles before the editor, such as a leader chord, now closes the peek. The follow shortcut still jumps.


## Amendment, 2026-12-08: review fixes

- Rule 12: the side rule does not live in the shared module. The terminal app places the peek with `anchored_rect` in `tui/src/components/autocomplete/popup.rs`. The desktop app places it with gpui's `Anchored::attach`.
- Rules 9 and 29: the Link menu item on a definition label is "Go to marker", not "Go to reference". The glossary avoids the word "reference" for a footnote.
- Rule 22: a follow on another marker ends the remembered marker. Before this fix, the jump back after a peek on a third marker went to the marker of the earlier jump.
