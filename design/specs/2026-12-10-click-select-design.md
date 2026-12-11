# Click selection and edge arrows in the editor

Date: 2026-12-10. Status: approved by the user on 2026-12-10.

## Intent

For mouse selection, the GUI note editor does not act as a desktop editor. A double-click does not select a word, and a triple-click does not select a line. The GUI search fields already do both, so the editor is the odd one out. Also, Down on the last row and Up on the first row do nothing. Desktop editors move to the end or the start of the text.

This change makes the GUI editor select by click as other desktop editors do. In the GUI, the mouse follows a link by Cmd+click only. The plain editor of both apps gets the edge rule for Down and Up.

## Findings that shaped the design

- The GUI editor counts its own presses (`ClickRun` in `gui/src/editor_view/pointer.rs`): two presses on the same cell within 400 ms follow a link (`design/adr/0043-mouse-follow-is-a-double-click.md`). A fired double starts over, so a triple-click cannot exist on a link today.
- That rule exists because a terminal cannot deliver Cmd+click. The GUI receives real modifier flags. Since the 2026-11-19 amendment of ADR 0043, it already follows on the primary modifier (Cmd on macOS, Ctrl elsewhere).
- `gui/src/input.rs` drops the GPUI `click_count` in every pointer conversion. `PointerKind` has no multi-click.
- The read-only views (facet chunks) already select a word on a double press, in `gui/src/editor_view/read_only.rs` (`word_at`). That rule is the sibling this change copies.
- The editor paints the hand cursor over every follow target on every frame (`gui/src/editor_element.rs`, `paint`).
- In the plain editor, Up and Down move by drawn (wrapped) row through `visual_vertical` in `tui/src/ropetext/motion.rs`. At the first and the last drawn row the motion saturates and the cursor stays.
- A drag already rebuilds its selection from the press point (`select_dragged` in `tui/src/logic/editor/editor.rs`).
- The GUI has no users yet. The TUI has users.

## Goals

1. In the GUI editor, a double-click selects a word, and a triple-click selects a line.
2. A drag that starts on a double-click or a triple-click grows by whole words or whole lines.
3. In the GUI editor, the primary-modifier click is the only mouse gesture that follows.
4. The hand cursor shows over a follow target only while a click there follows.
5. In the plain editor of both apps, Down on the last drawn row goes to the end of the note. Up on the first drawn row goes to the start.

## Non-goals

- The TUI mouse does not change. Its double-click still follows (ADR 0043), and it gets no word or line selection by click.
- Vim mode keeps its arrow and `j`/`k` behavior in every mode, Insert included.
- One-line fields (the find bar, line fields, the Ask input) keep their own key rules.
- No paragraph or whole-note selection on a fourth click.
- No underline or color change on a link while the modifier is held.

## Approaches

- A. Keep the double-click as follow on a follow target, and select a word everywhere else. This keeps ADR 0043 in the GUI. But the user cannot select link text by a double-click. A triple-click on a link line also needs a special case, because a fired double starts over.
- B. The double-click always selects a word in the GUI editor, and the primary-modifier click is the only mouse follow there. This matches VS Code and other desktop editors, and the GUI text fields. The TUI keeps ADR 0043.

The user chose B. ADR 0043 has a dated amendment for it.

## Decisions

### Words and lines

1. A word is a run of letters, digits and `_`, or else a run of spaces, or else a run of other characters. It is the read-only `word_at` rule and the Ctrl+Right unit of the plain editor. So in `#idea` the `#` and `idea` are two words, and in `[[my note]]` a double-click on `note` selects only `note`. The glossary term is **Word** in `CONTEXT.md`.
2. A triple-click selects the whole logical line, however many rows it wraps over, and includes its line break. On the last line of the note there is no line break, so the selection ends at the end of the text.
3. A fourth or later fast click keeps the line selection.
4. In a table, a double-click selects the word in the source row under the pointer, and a triple-click selects that whole source row.
5. On an inline image line, a double-click selects a word as on any other line. It no longer opens the image.

### Click counting

6. The GUI editor uses the GPUI `click_count` of each press, which carries the platform's double-click time and movement tolerance. The editor's own `ClickRun` is removed from the editable path.
7. The click count applies only to a plain left press. A press with Shift, Alt or the primary modifier does what it does today, whatever its count. Two fast Cmd+clicks follow once per press and select nothing.
8. On the frontmatter summary row, only the first press of a run toggles the pin. The second and the third press do nothing there, so a double-click does not pin and then unpin.

### Drag

9. A drag that starts on a double-click grows the selection one whole word at a time. After a triple-click it grows one whole line at a time. If the drag goes back past the press point, the first word or line stays selected.

### Follow and the hand cursor

10. In the GUI editor, a plain double-click never follows. The primary-modifier click follows links, labels, footnote markers (the peek or the jump), inline images (the Attachment view) and remote images (the browser). Ctrl+Enter and the other keyboard follows do not change.
11. Over a follow target, the editable GUI editor shows the I-beam. It shows the hand only while the primary modifier is held. Pressing or releasing the modifier with no mouse move updates the cursor at once.
12. With the find bar open, the primary-modifier click is an ordinary press, so no hand shows.
13. The read-only views keep the hand without a modifier, because a plain click follows there.
14. The buttons of a remote image placeholder keep the hand always, because a plain click runs them.

### Read-only views

15. The read-only views get the same triple-click line selection and the same word and line drag as the editor.
16. A press right after a click that followed, on the same place, stays a plain press, as today. So a double-click on a link in a facet view follows once and selects nothing.

### Vim mode in the GUI

17. A double-click enters charwise Visual (`v`) on the word. A triple-click enters linewise Visual (`V`) on the line.
18. In Insert mode, a click selection stays a plain selection, as a drag does today.

### Down and Up at the edges

19. In the plain editor of the GUI and the TUI, Down on the last drawn row moves the cursor to the end of the note. Up on the first drawn row moves it to the start of the note.
20. Shift+Down and Shift+Up extend the selection to the same points.
21. Text can be selected when the user presses Down or Up without Shift on that edge row. Then the selection goes away, and the cursor goes to the end or the start.

### Where the code lives

22. The word rule, the line rule and the drag unit live in the shared editor logic (`logic::editor` in `tui/`). The read-only `word_at` moves there, so both GUI views use one rule. The GUI passes the click count in. The TUI does not pass one.
23. The edge rule for Down and Up lives in the shared vertical motion of the plain editor, so both apps get it from one place.

### Records and user docs

24. ADR 0043 has the amendment "the GUI double-click selects a word" (2026-12-10).
25. `CONTEXT.md` has the new term **Word**, and the entries **Follow target**, **Inline image** and **Remote image** name the primary-modifier click in the GUI.
26. The user docs change with the build:
    - `docs/content/using-kimun/desktop-app.md`: the link section, the footnote peek and the remote image section say Cmd+click (Ctrl+click), and describe double-click and triple-click selection.
    - `docs/content/using-kimun/facet-view.md`: add the triple-click and the drag by words.
    - `docs/content/using-kimun/desktop-app.md` and `docs/content/using-kimun/tui.md`: describe Down on the last row and Up on the first row.

## Left to the builder

- How the click count reaches the shared logic: a field on `PointerInput`, a new `PointerKind`, or a separate editor call. Keep the TUI conversion unchanged.
- How the editor learns of a modifier change for the cursor (for example the GPUI modifiers-changed event and a repaint).
- Whether the read-only views also move to the GPUI click count, provided decision 16 holds.
- The test names and the split into tasks.

## Tests

- Shared logic, words and lines: the moved `word_at` cases, and the line rule with and without a final line break.
- Shared logic, drag: the word drag and the line drag in both directions.
- Shared logic, edges: Down, Up, Shift+Down, Shift+Up, and an edge key with a selection.
- Vim: the edge rule does not change `j`, `k` or the arrows in any mode. Double-click and triple-click enter `v` and `V`.
- GUI editor, counts: double-click, triple-click and a fourth click. A modifier press ignores the count. The frontmatter row toggles once.
- GUI editor, follow: Cmd+click follows each kind of target. A plain double-click on a link selects a word and follows nothing.
- GUI cursor: the I-beam over a target without the modifier, and the hand with it. No hand with the find bar open. The hand in a read-only view.
- Existing tests that follow by double-click (for example `gui/src/workspace/footnote_peek_tests.rs`) change to the primary-modifier click.
- TUI: the double-click still follows, and Down and Up at the edges follow decision 19.

## Amendment, 2026-12-10: where a primary-modifier click follows

A review of the build found three places where the hand and the click did not agree, which breaks decision 11. The user settled each case on 2026-12-10. The rule is now one rule: in the GUI editor, the hand shows with the primary modifier exactly where a primary-modifier click follows, and nowhere else.

27. A link under the cursor shows its raw text. With the modifier held, that raw text shows the hand, and a click on it follows.
28. A drawn inline image shows the hand with the modifier, and a click on it opens the Attachment view. A drawn remote image shows the hand and opens the browser.
29. On an image line with the cursor on it, a click opens the image only on the embed text, such as `![alt](pic.png)`. A click elsewhere on that row is a plain press.
30. The body of a remote image placeholder shows no hand and follows nothing. Only its buttons act, as in decision 14.
31. A link written inside code follows as it does today, by click and by key, in both apps. The hand now shows there with the modifier. Its color does not change.

The keyboard follow (Ctrl+Enter and the other follow keys) does not change: it still acts on the cursor's line.

## Amendment, 2026-12-10: fast presses after a follow

The press classifier changed decision 7 on purpose (`design/plans/2026-12-10-press-classifier-plan.md`, amendment "what Task 2 changed from the plan"). The user accepted the change on 2026-12-10. The rule is in `gui/src/editor_view/press.rs`, rule 5 of the classifier.

32. After a press that followed, every later press of the same run is a plain press that follows nothing. The platform counts these presses as 2 or more. This replaces the sentence "Two fast Cmd+clicks follow once per press and select nothing" in decision 7. Now a fast Cmd double-click follows once, so a web link does not open twice.
33. A follow can keep the view, for example a web link, a footnote peek or an image. After such a follow, two fast plain presses on the same spot select no word. This is the read-only rule of decision 16, so the editor now matches its sibling.

## Amendment, 2026-12-10: copy from the footnote peek

In the hand check, a selection in the GUI footnote peek went away at once, after a double-click and after a drag. So the user could not copy footnote text from the peek. The peek body is a read-only view that never takes the keyboard, so the user can keep typing in the editor below. A read-only view without the keyboard drops its selection (`drop_unreachable_selection` in `gui/src/editor_view/read_only.rs`), because the copy chord reaches only the view with the keyboard. The drag case was the same on main.

The user settled these decisions on 2026-12-10. The rejected alternative was a press in the peek that gives it the keyboard, as a facet chunk does. It was rejected because the peek must keep the "keep typing" behavior.

34. The peek keeps its selection, although the keyboard stays in the editor below. Typing still goes to the editor.
35. There is only one selection at a time. When a selection appears in the peek, by a drag or by a double-click or a triple-click, the selection of the editor below goes away. In vim mode, the editor then leaves Visual mode.
36. While the peek has a selection, the copy chord (Cmd+C on macOS, Ctrl+C elsewhere) copies it. The peek stays open, and the chord does not reach the editor. With no selection in the peek, the copy chord closes the peek and copies in the editor, as today.
37. The peek selection lives only as long as the peek. It goes when the peek closes, for each reason that closes it today: another key, a press outside, a caret move, an edit. A new press or drag in the peek body replaces it.
38. Only the copy chord gets this rule. Cut, Select all and every other key close the peek as today.
39. The change applies only to the GUI footnote peek, opened from an editor or from a facet view. Facet chunks take the keyboard on a press, so they keep the drop rule. The TUI does not change, because a press on its peek body selects nothing.
40. The user docs list the copy chord among the peek keys in `docs/content/using-kimun/desktop-app.md`.
41. In every GUI read-only view (facet chunks and the footnote peek), the copy chord with an empty selection leaves the clipboard as it was. Before, it wrote empty text there. The peek needs this for decision 36: after a single click, the peek body holds an empty selection, and the chord must still close the peek and copy in the editor. The user approved this change on 2026-12-10.
