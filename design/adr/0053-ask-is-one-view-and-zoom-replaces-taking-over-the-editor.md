# 0053. Ask is one view, and zoom replaces taking over the editor

Date: 2026-11-08

## Status

Accepted

Supersedes ADR-0030.

## Context

ADR-0030 made the Ask workspace a rail-selected pair: ASK swapped the drawer to
the **Sources view** and the editor area to the **Thread**. Every other rail
icon only toggled a drawer view, so ASK was a mode switch disguised as a toggle,
and it hid the note the user was asking about. With the layout now a tree of
placeable slots (ADR-0052), the pair has no fixed home to swap into.

## Decision

1. **Ask is one drawer view, ASK.** It shows the **Thread**, with the sources
   list and the **Source reader** folded in as a list that expands in place. It
   is toggled from the rail like any other view and is placed in a slot on the
   right by default. No rail action replaces the editor area.
2. **Zoom is a layout state.** Any focused view (or the editor) can take over
   everything to the right of the rail, every other slot, editor group and split,
   while the footer stays to show the exit hint. The zoomed view keeps its slot;
   nothing is moved or hidden, and leaving zoom restores the arrangement exactly.
   This is the way to get Ask's wide reading layout.
3. **Zoom exits by a dedicated chord only.** Esc never exits zoom: it already
   means input-to-list in a **SearchList**, leave-insert in vim, and close for
   overlays, and a conditional rule would need a "does this view still want Esc"
   query on every view. A restore button in the footer is the pointer path.
   Making Esc a fall-through later breaks nothing. The default chord is chosen at
   implementation.
4. **Ask docked beside the editor does not yet use the open note as context.**
   Ask's context comes entirely from server-side retrieval (ADR-0027, ADR-0029)
   and nothing knows which note is open. A note-aware Ask is a separate feature;
   its likely shape is an explicit "Use open note" toggle in the composer, off by
   default, because an implicit source would silently change what is sent to the
   LLM depending on where the view is docked.

## Considered options

- **Keep the two-part workspace, with Thread and Sources as independent views
  placed by default in a right and a bottom slot.** Rejected: it keeps two
  surfaces with separate state and makes the rail entry toggle two views.
- **Keep ADR-0030 and add zoom for other views only.** Rejected: leaves the
  mode switch the review objected to.
- **Zoom over the editor area only, or over the whole window including the
  rail.** Rejected: the first leaves a cramped column; the second hides the way
  back.
- **Tabs instead of zoom.** Not an alternative: a tab is a persistent second
  instance in the editor area, tied to editor-group splitting (ADR-0050,
  ADR-0052) and to one Thread per tab, which contradicts the one-thread rule.
  Deferred, and zoom needs no change when it arrives.

## Consequences

- The rail's ASK entry stays capability-gated (server reachable with an LLM
  configured). Losing the capability mid-use keeps the view readable with asking
  disabled, as ADR-0030 required; that part of ADR-0030 carries over.
- Thread state stays in memory, per vault session, one thread at a time.
- ASK must reflow at a narrow slot width, so its registry minimum size decides
  when it collapses or shows a placeholder (ADR-0052).

## Deviations and clarifications (as built, 2026-11-08)

- **Zoom chord (§3).** `ToggleZoom`, bound to primary+Shift+M in the GUI;
  the footer's restore button is the pointer path.
- **Zoom also ends** when a command gives another leaf the keyboard (a rail
  click landing in another slot, opening a note or attachment from the zoomed
  view, the picker, a side toggled on). Esc, the focus cycle and directional
  focus never end it; while zoomed, directional focus sees only the zoomed
  leaf and the rail, and moving a view in a direction does nothing. Zoom is
  session-only.
- **Close slot while zoomed** closes the zoomed slot, which ends zoom (the
  slot's views go hidden to the absorbing slot as for any close); with an
  editor group zoomed it does nothing.
- **ASK persistence.** ASK is a regular placed view: presets and the saved
  layout keep it, and capability gating is the rail's concern only. A layout
  restored or a preset applied while the server lacks the LLM capability shows
  ASK with an empty, read-only Thread (composer disabled) and no rail cell;
  once hidden in that state the rail and leader cannot bring it back until the
  capability returns.
- **Sources part.** The sources list and the Source reader are a part of the
  ASK view; keys typed in the part never reach the Thread's commands.
  Amended after use: drawn under the selected turn at a fixed height, the part
  made the view cluttered and hard to browse, even zoomed. It is now
  responsive. In a wide slot (zoomed, or 48 rem and up) it is a 26 rem pane
  at the view's right, beside the Thread, at full height. In a narrow slot it
  replaces the Thread (drill-in): a `← Thread` header goes back, and so does
  Esc once the reader has stepped back, as does any command that gives the
  composer the keyboard. The selected turn and scroll are kept. The view stays
  one view.
- **Citation click** now opens the Source reader on the cited source (before,
  it only selected the source), as CONTEXT.md's **Source reader** says.
- **Opening a source's note** opens it in the editor and gives the editor the
  keyboard; ASK stays where it is (which ends a zoom on ASK).
- **TUI.** The TUI keeps ADR-0030's pair (ASK swaps its drawer and editor
  area); this ADR changes only the GUI. ADR-0030 stays superseded by this one.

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

### As built, 2026-12-06

The button shows whenever the keyboard goes to the editor region and that
ends a zoom on ASK. So `FocusEditor` and the leader's focus-editor route
also show it, though they open nothing. The rule lives in one place,
`Workspace::end_zoom_for_editor`. Every zoom end that gives the editor the
keyboard calls it: a note or attachment open, a picker or search result,
an open in a new tab, and `FocusEditor`. A rule for opens only needs a
second path for these commands, and the user sees the same layout after
both. A tab switch is the exception, on purpose. `NewTab`, `NextTab`,
`PrevTab` and a click on a tab label end the zoom with no button, because
another tab shows.
