# 0055. The rail has a position and can be hidden

Date: 2026-11-12

## Status

Accepted

Amends ADR-0054 §9 (the deferred movable rail). Amends ADR-0052 where it says
the layout tree fills the window "to the right of the rail", and ADR-0054 §3
(the rail's place keys).

## Context

The Activity rail is fixed at the left edge of the window and always drawn.
ADR-0054 §9 deferred two things: a movable rail, and a way to give its space
back. Some users keep the window narrow. Others want the editor alone. Today
neither group can change the rail.
The rail also has keyboard rules (ADR-0054 §3) that name Up, Down and Right
as if the rail were always on the left.

This ADR settles the rules before any code, so the work is a plan and not a
discussion. It covers the GUI only.

## Decision

1. **Two window-level fields, outside the layout tree.** `rail` is one of
   `left` (the default), `right`, `top` or `bottom`. `rail_hidden` is a
   boolean, default `false`. Both live in the `[gui]` table beside
   `layout_preset`, and `config.toml` keeps them as set. A missing or invalid
   value reads as the default, and an invalid value is logged. The rail is
   still not a leaf of the tree, and the tree never changes because the rail
   moves.
2. **A preset can set the position, not the visibility.** A preset's root
   table can carry `rail = "<position>"`. Applying a preset that has the key
   records it. Applying a preset without the key leaves the current position
   alone, because most presets describe slot arrangements and not where the
   user wants the rail. "Reset to default" puts the rail at `left`. Neither
   applying a preset nor resetting touches `rail_hidden`: whether the rail is
   shown is a user choice, not part of an arrangement.
3. **The user changes the position from commands, not by dragging.** The
   command palette offers one row per position, and Preferences has a control
   beside the window decorations. Dragging the rail to an edge is not built:
   the rail stays a drag source only (ADR-0054 §8) and gains no drop zones.
4. **The rail keeps its thickness.** `RAIL_REMS` is the rail's thickness on
   every side: its width for `left` and `right`, its height for `top` and
   `bottom`. The tree gets the rest of the window. The title bar stays above
   everything, so a `top` rail sits below it and never meets the system's
   window buttons. The footer is not a window row. Each editor group draws
   its own, and a zoomed slot has one under it. So a `bottom` rail sits
   under the whole tree, and every footer stays above it. The rail's border is on the edge that
   faces the tree.
5. **A horizontal rail lays out the same cells along the other axis.** Cells
   run from the start of the strip (left end), then free space, then the two
   side-toggle buttons, then the pinned settings cell at the end. Cursor
   rings, tooltips, the drag grab and the accessibility roles do not change.
   The side toggles keep their screen meaning in every position: the "left
   side" button opens the slots at the left of the window and the "right
   side" button the slots at the right.
6. **The place keys rotate with the rail.** On a vertical rail, plain Up and
   Down move the cursor between cells. On a horizontal rail, plain Left and
   Right do. The move chords (`MoveViewToNeighbour`) from the rail follow one
   rule. The two directions along the rail's axis place the cursor's view in
   a new slot on that side of the last focused slot. If no slot had focus,
   the new slot goes beside the slot that touches the rail. The direction
   from the rail into the layout shows the view in the slot beside the rail,
   as ADR-0052 Ruling 11 does for `left`. The direction away from the layout
   does nothing, and the key passes on.

   | Rail | Place | Show beside the rail | Not handled |
   |---|---|---|---|
   | left | Up, Down | Right | Left |
   | right | Up, Down | Left | Right |
   | top | Left, Right | Down | Up |
   | bottom | Left, Right | Up | Down |

   A horizontal rail loses the direct chords for "above" and "below". The
   "Move view to…" chooser (ADR-0054 §4) still lists all four, so no
   destination is lost.
7. **"The slot beside the rail" is the slot that touches the rail's edge.**
   For `left` it is the leftmost slot, then the topmost, as today. For
   `right` it is the rightmost, then the topmost. For `top` it is the
   topmost, then the leftmost. For `bottom` it is the bottommost, then the
   leftmost.
8. **Hiding the rail.** The `ToggleRail` command flips `rail_hidden`. Its
   default chord is `primary+shift+a` (A for Activity rail). No default
   holds it, and vim reads no Ctrl+Shift+letter chord. It is not `R`:
   Ctrl+Shift+R is the vim twin of the sort dialog. It works from every
   panel. A palette row, "Toggle rail", runs it too. A small
   button runs it for the pointer. It sits in the title bar, after the
   workspace switcher. When there is no title bar (system decorations or
   fullscreen), it is the first segment of each footer instead, as the
   workspace chip is. Either place is always on screen, because every layout
   has an editor group and a zoomed slot has a footer too. When the rail is
   hidden, this button is the way back. The button's icon shows the rail's side and is lit while the rail is shown.
   Its tooltip names the chord. The rail carries no hide button of its own.
9. **A hidden rail is out of everything.** It takes no space (the tree gets
   the whole window), no keyboard focus, and no step in the focus cycle or in
   directional focus. The side-toggle buttons are on the rail, so they hide
   with it. Their chords, the leader and the palette still open and place any
   view. Zoom ignores the rail (it takes over everything beside it), so hidden
   and zoomed do not interact. When the rail hides while it has the keyboard,
   the keyboard moves to the last focused slot. When that slot is not drawn,
   it moves to the active editor group. Focus never lands on something that
   is not drawn.
10. **The focus cycle is unchanged.** It wraps, so putting the rail first or
    last in the list gives the same cycle for every position. Directional
    focus does change: the direction facing the rail reaches it from a leaf
    with nothing in the way, and the direction toward the layout leaves it
    for the leaf that touches the rail's edge.
11. **The TUI is unaffected.** Its rail, drawer and editor line is fixed and
    it does not use the layout tree. It reads and writes `config.toml` as
    today and ignores both fields. The shared action list gains
    `ToggleRail`, which the TUI leaves unbound.

## Considered options

- **Left and right only.** Cheaper, because the rail stays a vertical strip.
  Rejected by the user: top and bottom are wanted.
- **Edit the position only in a preset.** Rejected: a user must know the
  presets file to find the feature.
- **Drag the rail to a window edge.** Deferred. It conflicts with the
  "source only" rule and adds four window-edge drop zones that share space
  with the slot drop zones.
- **Sides that rotate with the rail** (the "left side" toggle meaning "the
  side nearest the rail"). Rejected: the tree splits mostly along the
  horizontal axis, and a side that moves with the rail changes the
  meaning of two saved chords.
- **A hide button on the rail.** Rejected: it vanishes with the rail. One
  footer button covers both directions.
- **Session-only hidden state.** Rejected: the rail returns at every start.
