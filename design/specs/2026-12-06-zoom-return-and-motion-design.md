# Zoom return and zoom motion: design

Date: 2026-12-06

Status: agreed in a design interview with the owner. Built on 2026-12-06, with two changes that the last section records. The records are amendments to `design/adr/0053-ask-is-one-view-and-zoom-replaces-taking-over-the-editor.md` and `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`. The text of both amendments is in this spec. The planner adds them to the ADRs word for word.

## Goal

A design review on 2026-12-06 kept the GUI Ask view as a slot view. It found two follow-ups:

1. If a note opens from a zoomed ASK view, the zoom ends. The user has no one-step way back to the wide Ask.
2. Zoom starts and ends with no motion, because ADR-0060 decision 8 makes zoom snap.

This work adds a `Back to Ask` button to the footer, and it makes zoom move.

## Scope

Only the GUI changes. The GUI has no users, so its behavior and chords can change freely. The logic crate and the TUI do not change. The TUI keeps the ADR-0030 pair.

The work has two slices, in this order:

1. Back to Ask (the ADR-0053 amendment).
2. Zoom motion (the ADR-0060 amendment).

## Starting point

This is how zoom works today. The code facts were read on 2026-12-06.

- `toggle_zoom` and `leave_zoom` in `gui/src/workspace.rs` set the zoom in the layout model.
- A zoom ends in three places. If another leaf has focus or the zoomed leaf is not drawn, `settle_zoom` in `gui/src/workspace/tree_view.rs` ends it on the next frame. If the open shows another tab or a slot is zoomed, `focus_group` in `gui/src/workspace/group.rs` ends it. If `open_note_in_new_tab` in `gui/src/workspace/note/open.rs` makes a tab, it ends the zoom.
- ASK opens a note in two ways. Open note on a source row (the `o` key, the row menu or a double-click) calls `open_source_note` in `gui/src/workspace/ask_sources.rs`. Save as note with Open checked opens the new note from `gui/src/workspace/create.rs`. Both call `open_chosen` in `gui/src/workspace/picker.rs`. The note picker and the search results call `open_chosen` too.
- A zoomed slot draws the footer under itself. A zoomed editor carries its own footer. With no zoom, the footer is under the editor region.
- In its wide layout, ASK shows the sources pane beside the Thread. If the layout model says that ASK is zoomed, or if its slot is 48 rem wide or more, ASK uses the wide layout.
- `SnapFacts` in `gui/src/motion.rs` has a `zoom_changed` fact, set in `gui/src/workspace/motion.rs`. It makes every zoom change snap.

## Slice 1: Back to Ask

### Behavior

1. If an open in the editor region ends a zoom on ASK, the button shows. The rule does not depend on the command. A note or an attachment from an ASK source row, from Save as note, from a picker or from a search result all count.
2. The button takes the place of the zoom restore button in the footer. The restore button shows only during a zoom, and `Back to Ask` shows only when no zoom is on, so the two never show together.
3. Its visible label is `Back to Ask`. Its accessible name is "Zoom Ask again". It has its own element id.
4. A click zooms ASK again. The selected turn, the scroll and the Source reader stay as they were.
5. A click gives the keyboard to the part of ASK that had it when the zoom ended: the composer, the turn list or the sources list. After a source open, that is the sources list, on the same row. If that part is not drawn, the turn list gets the keyboard.
6. A focus change does not remove the button. A new thread does not remove it either, because the button means "zoom Ask", not "go back to that thread".
7. These events remove the button:
   - A zoom starts, on any leaf.
   - A slot opens, closes or moves.
   - ASK is hidden, or ASK moves to another slot.
   - Another tab shows, after the open. If the open itself shows another tab (the note is already open in a hidden tab), the button stays. Slots belong to the whole window, so the button works from any tab.
   - The vault closes, or the workspace changes. The state lasts only for the session.
8. A view that shows in another slot through a rail click does not remove the button, because no slot opened.
9. An open from a zoomed editor, or from any zoomed slot other than ASK, shows no button.
10. No chord and no palette entry are added. `ToggleZoom` keeps its meaning: it zooms the focused leaf. A keyboard user moves focus to ASK and presses the chord.

### Rules for the build

- Keep the state in the workspace zoom code. The logic crate does not change.
- Set the state in one place: where an open in the editor region ends a zoom. Do not set it once per command. The places that end a zoom today (see Starting point) must all reach that one place, or be reduced to it.
- Draw the button in `gui/src/status_row.rs`, next to the restore button. Take its colors from the theme and its sizes from shared constants.

### Tests

- The button shows after a source open from a zoomed ASK, and after Save as note with Open checked.
- The button shows after a picker open from a zoomed ASK.
- A click restores the zoom, the turn, the scroll and the reader, and the keyboard goes to the part that had it.
- A focus change keeps the button. A new thread keeps it.
- Each removal event in item 7 removes it. An open that shows another tab keeps it.
- An open from a zoomed editor shows no button.

### User documentation

`docs/content/using-kimun/desktop-app.md` describes zoom. Add one sentence on `Back to Ask`.

## Slice 2: zoom motion

### Behavior

1. A zoom that starts or ends is drawn as a motion. The zoomed leaf's rectangle tweens between its cell in the arrangement and the area that the rail leaves. The rail can sit on any side.
2. The motion uses the standard speed and the one curve. The rectangle is drawn in a layer over the arrangement.
3. While the motion runs, the arrangement is drawn under the layer at its true sizes. It fades out on enter and fades in on exit, and it takes no pointer input. The zoomed leaf's cell in the arrangement is a blank frame with ids of its own, so the view is drawn once.
4. The content keeps the reveal order of ADR-0060 decision 5. On enter, the frame stage draws the view at its cell size, pinned and clipped. The content stage then fades in the wide layout. On exit, the wide content fades out first, and then the frame shrinks with the cell-size layout.
5. The change from the narrow to the wide layout has a short dip: the narrow content goes, and the wide content fades in from blank. A crossfade draws the view twice, and ADR-0060 decision 9 forbids that. The editor follows the same rule, so its text blinks once. The editor is pinned only while a zoom moves.
6. A view that picks its layout by zoom reads the zoom as drawn, not the model. ASK uses its wide layout only from the content stage on enter, and up to the end of the content stage on exit. So the sources pane changes from drill-in to side pane at the end of the enter motion.
7. A zoomed slot draws the footer under it. That footer belongs to the content stage: it fades in with the wide content on enter and fades out first on exit. For a zoomed slot, the rectangle tweens to the whole area, footer row included. The footer of the arrangement fades with the arrangement. A zoomed editor carries its own footer, which moves with the rectangle.
8. A zoom still snaps in these cases: another tab shows, the window size changed, the first frame, reduced motion, and a zoomed leaf that is no longer drawn in the arrangement. The last case covers three events during a zoom: Close slot, ASK hidden through the rail, and a cell that collapsed in a small window. The exit has no cell to shrink into, so it snaps, and the arrangement runs its own motion (a slot close with its ghost).
9. A change during the motion starts a new motion from what is on screen (ADR-0060 decision 7). A reverse in the middle starts from the rectangle on screen.
10. If the arrangement changes during an exit, both motions run together. For example, a rail click into another slot ends the zoom and opens a slot. The arrangement under the layer draws with its own slot motion while it fades in. The zoomed leaf shrinks to its cell as that cell is drawn on each frame.

### Rules for the build

- Remove zoom from the snap facts. Keep every other snap fact, and add the snap for a leaf that is no longer drawn.
- Tween the rectangle with the value tween that exists (`ValueSpec`, `sample_values` in `gui/src/workspace/motion/weights.rs`). Do not add a tween engine.
- Run `fit` for the hidden arrangement while an exit motion runs, so its first frame has true sizes.
- Do not change the presence store or the ghost cells. If the work needs a change there, stop and report to the owner.

### Fallback

If the exit cannot draw the arrangement with the current layout pass, keep the frame snap. Then fade in only the content of the zoomed view. The developer tells the owner before taking the fallback, and records it in a dated "As built" note under the ADR-0060 amendment.

Hand check 1 can show that the editor blink of item 5 is bad. In that case, a second fallback lets the editor reflow during the frame stage with no fade. This is a planner note, not a decision now.

### Tests

Tests use `open_animated` or `open_shell_motion` from `gui/src/workspace/tests.rs`. They cover:

- Enter and exit, from a left, a right and a bottom slot, and for the editor.
- A reverse in the middle of the motion.
- Each snap case of item 8.
- One draw of the view on each frame.
- ASK keeps the narrow layout during the frame stage and has the wide layout at rest.
- An exit that runs together with a slot that opens.

## Amendment text

The planner adds these two sections to the end of the two ADRs, word for word. The text below includes the changes that the design interview made to the leader's brief.

### Amendment for `design/adr/0053-ask-is-one-view-and-zoom-replaces-taking-over-the-editor.md`

```markdown
## Amendment, 2026-12-06: Ask stays a slot view, and a zoom that an open ends has a way back

A review on 2026-12-06 asked whether Ask belongs in the editor region as a
tab. Ask stays a slot view, for three reasons:

1. Every rail entry is a view that goes into a slot. An Ask in the editor
   region brings back the mode switch that this ADR removed.
2. A tab is a lasting workspace of notes that the app restores (ADR-0058).
   The Thread lives in memory, one at a time, so a restored Ask tab comes
   back empty. `Save as note` keeps an answer, so saved threads are not
   planned.
3. Most use is a quick lookup while writing. A check of a source or of a
   proposed change needs the note beside Ask.

If threads become saved documents, review this decision again.

An open in the editor still ends a zoom on ASK. The open means that the
user wants to edit, and the layout behind the zoom shows the note beside
Ask. The Source reader's Full mode reads the whole note without leaving
zoom.

After an open in the editor ends a zoom on ASK, the footer shows a
`Back to Ask` button in the place of the zoom restore button. The open can
come from ASK, from a picker or from a search result. A click zooms ASK
again and gives the keyboard to the part of ASK that had it when the zoom
ended. The selected turn, the scroll and the Source reader stay as they
were. A focus change does not remove the button, and a new thread does not
remove it. The button goes away when a zoom starts, when a slot opens,
closes or moves, when ASK is hidden or moves to another slot, when another
tab shows, or when the vault closes. A tab switch that the open itself
makes does not remove it. The `ToggleZoom` chord keeps its meaning: it
zooms the focused leaf. A keyboard user moves focus to ASK and presses the
chord.
```

### Amendment for `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`

```markdown
## Amendment, 2026-12-06: zoom moves

Decision 8 no longer lists zoom. A zoom that starts or ends is drawn as a
motion:

1. The zoomed leaf's rectangle tweens between its cell in the arrangement
   and the area that the rail leaves. It uses the standard speed and the
   one curve, and it is drawn in a layer over the arrangement.
2. While the motion runs, the arrangement is drawn under the layer at its
   true sizes. It fades out on enter and fades in on exit, and it takes no
   pointer input. The zoomed leaf's cell in it is a blank frame with ids of
   its own, as decision 9 does for a moved view, so the view is drawn once.
   At rest, zoom draws as before: the zoomed leaf alone.
3. The content keeps the reveal order of decision 5. During the frame
   stage, the view is laid out at its cell size, pinned and clipped. The
   content stage then fades in the wide layout. On exit, the wide content
   fades first, and the frame then shrinks with the cell-size layout. The
   editor follows the same rule, and it is pinned only while a zoom moves.
   A view that picks its layout by zoom reads the zoom as drawn, not the
   model. The footer that a zoomed slot draws under it belongs to the
   content stage.
4. A zoom still snaps when another tab shows, when the window size changed,
   on the first frame, under reduced motion, and when the zoomed leaf is no
   longer drawn in the arrangement. A change during the motion starts a new
   motion from what is on screen (decision 7). A change of the arrangement
   during an exit runs its own motion under the layer, and the leaf shrinks
   to its cell as that cell is drawn on each frame.
```

## Glossary

`CONTEXT.md` now names `Back to Ask` in the **Zoom** entry.

## Hand checks for the owner

Headless tests cannot show how motion feels. The owner checks these by hand:

1. Zoom ASK and the editor, from a left slot, a right slot and a bottom slot. Look at enter, exit and a quick double toggle.
2. Open a source from a zoomed ASK, then use `Back to Ask`.
3. Watch the ASK sources pane change from drill-in to side pane only at the end of the motion.
4. Turn on reduced motion, and make sure that zoom snaps.

## Decisions of the design interview

The interview on 2026-12-06 settled these questions. The owner accepted each recommendation.

1. One rule for the button: an open in the editor region that ends a zoom on ASK. It is not a list of ASK commands.
2. A tab switch that the open itself makes keeps the button.
3. The click gives the keyboard to the part of ASK that had it when the zoom ended.
4. No chord and no palette entry. The accessible name is "Zoom Ask again".
5. The removal list adds an ASK move and a vault change. A new thread and a rail click into another slot keep the button.
6. The motion targets "the area that the rail leaves", because the rail can sit on any side.
7. A zoomed slot's footer belongs to the content stage.
8. The narrow-to-wide dip is accepted for ASK and the editor.
9. Views read the zoom as drawn, so ASK changes layout at the content stage.
10. An exit with no cell to shrink into snaps.
11. An arrangement change during an exit runs its own motion at the same time.

## Amendment, 2026-12-06: as built

The build differs from this spec in two places. The owner settled both after the spec was approved. The planner decisions in `design/plans/2026-12-06-zoom-return-and-motion-plan.md` give the reasons.

1. `Back to Ask` also shows on `FocusEditor` and on the leader's focus-editor route. Both open nothing, but they end a zoom on ASK and give the keyboard to the editor region. One rule covers every such case.
2. The zoom motion uses a presence key, `MotionKey::Zoom`, and not a `ValueSpec` tween. The key gives the reveal order, the reverse from the value on screen and reduced motion with no new code in the motion store.

The "As built" notes under the amendments of `design/adr/0053-ask-is-one-view-and-zoom-replaces-taking-over-the-editor.md` and `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md` record what was built.
