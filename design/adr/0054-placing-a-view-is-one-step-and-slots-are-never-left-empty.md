# 0054. Placing a view is one step, and moving or splitting never leaves a slot empty

Date: 2026-11-08

## Status

Accepted

Amends ADR-0052 §2 (the split and move commands), its "Empty slots"
clarification and its side toggles.

## Context

ADR-0052 gave the GUI split, close and move-to-neighbour as the tree
operations. Used by hand they are too many steps: to stack two views in the
left side, the user opened a view, split (an **empty** slot appears below),
moved the view down (the slot above, now without a shown view, takes no space,
so the side shows one view), focused the rail, and moved a second view right.
Three problems:

1. Split makes a slot with nothing in it, and an empty slot is fragile: once
   its neighbour's view moves, the layout changes under the user.
2. Moving works by direction toward an existing neighbour, so the target must
   be built first.
3. The rail cannot say where a view goes: a rail entry opens in its home slot.

VS Code (Move View picker), Zed and JetBrains (drop zones on an edge, a header
menu) and tmux (a split is a pane that already runs something) have no
empty-slot state, and one gesture names the destination.

## Decision

1. **A slot is never left empty by a command.**
   - Split asks which view the new slot holds, with a chooser over the views
     not shown now. The slot arrives filled, and the keyboard goes to it.
     Cancelling the chooser splits nothing. With every view shown, the command
     says so and does nothing.
   - A move that takes the last view out of a slot closes that slot (never the
     only one), except the last slot on its side of the editor, which stays
     (undrawn, empty) so the side can be filled again. A slot with views none of which is shown is not vacated: its
     views stay placed, as ADR-0052 §3 has it.
   - **Close slot** stays the explicit way to remove a slot that holds views,
     except the last slot on its side of the editor: it does not close
     either, so the side's toggle always has a slot to show (amended
     2026-11-13). The slot menu greys the item out, the chord flashes.
2. **Moving toward nothing makes a slot.** A move in a direction with a
   neighbour there behaves as before (join, trading places). With no neighbour
   there, and the view's slot holding other views, it places the view in a new
   slot on that side of its slot. If the view is alone in its slot there is
   nothing to leave behind, and nothing happens. Every placement that makes
   a slot (this move, the move chooser's new-slot rows, the split chooser,
   the rail's Up and Down, an edge or window-edge drop) leaves it visible:
   the window makes room for it, or nothing changes and a flash says
   `No room for <view> here` (§8, *Built as*).
3. **The rail can place.** With the rail focused, Up and Down on the cursor's
   view place it in a new slot above or below the slot last focused (else the
   one beside the rail). Right keeps ADR-0052's meaning (show it in the slot
   beside the rail); Left is not handled.
4. **One destination chooser.** "Move view to…" (palette row, and a button in
   each slot header) lists the destinations for the focused view: each drawn
   slot, named by the view it shows, and a new slot above, below, left and
   right of the focused one. Every row names the chord that does it directly.
   The split chooser is the same component over views.
5. **A side toggle with nothing to show asks.** The toggle of a side
   with no remembered view and no placed view opens the same chooser as
   split, over the views not shown now, and the pick is shown in the
   side's first slot, taking the keyboard. Cancelling opens nothing; with
   every view shown the toggle says so. Toggling a side that shows views
   hides them, and toggling it again brings them back, as before. There is
   no "opened empty" slot: a slot is drawn only while it shows a view.
6. **The toggles have buttons.** The rail carries a left-side and a
   right-side button above its pinned cell, lit while a slot on that side
   is drawn, each running the toggle of that side (tooltip names the
   chord). The title bar is not used: the window has none under the
   system's chrome.
7. **A view's click never changes the layout.** A tag clicked in TAGS (or
   a `RunTagQuery` on the channel) opens the search browser, a modal, on
   the tag's query, as a `#tag` followed in the editor does; before, it
   showed FIND in its placed slot, hiding whatever shared it (TAGS
   included). The browser's `Open in sidebar` button closes it and shows
   the query in FIND, the explicit way to put results in a view. The same
   is the `OpenQueryInSidebar` action (GUI default Ctrl+Shift+Enter, Cmd on
   macOS; unbound in the TUI), in the keymap's `Query` scope and handled by
   the browser. Ctrl+Enter is taken by `FollowLink`.
   Saved searches and the leader's find-with-query still show FIND.
8. **A view can be dragged to where it goes.** (Accepted; built. What the
   build settled is under *Built as* below.)
   - *Grab:* a slot's header or a rail entry starts a drag after a small
     movement; the header's `⋯` button and the rail entry's click keep
     working as clicks. The rail is a source only. It stays outside the
     tree, fixed at the window's left edge, and is not a drop target.
   - *Zones:* while a drag is live, each drawn slot shows a centre zone
     and four edge zones, and the editor area adds a left and a right
     window-edge strip (these also reach a side with no drawn slot). The
     zone under the pointer is highlighted.
   - *Drop:* the centre is `MoveTarget::Into(slot)`, an edge is
     `MoveTarget::New(dir)`, a window-edge strip fills that side's kept
     slot (else makes one). A drop runs the same step as the chooser
     (`move_picked`), so a vacated slot closes, the keyboard follows the
     view, and the layout is saved exactly as for "Move view to…". A view
     with no slot yet (from the rail) is placed by the drop.
   - *Nothing happens:* while zoomed, on the centre of the view's own slot,
     on an edge when the view is alone in its slot (§2), and on release
     outside a zone or on Esc.
   - The chooser and the chords stay the keyboard path. A modifier-click
     on the rail stays deferred.
   - *Built as:* a drag starts after GPUI's 2 px movement threshold, from a
     stable-id wrapper around the slot header (the header's own id flips
     with the focus and loses the press). Zones cover a slot's body, not its
     header, so a header drag released where it started changes nothing; a
     zone the view may not use is not drawn, so a release there does
     nothing. A zone the view may use but that has no room is drawn, and
     its release flashes instead of placing (see *making room*). The editor is not a slot: it gets only the two 24 px
     window-edge strips, at the edges of the editor area. The "alone in its
     slot" rule is the view's own slot's edges; a lone view dropped on
     another slot's edge moves, and the slot it left closes (§1) or, as the
     last on its side, stays undrawn. A window-edge strip fills that side's
     first slot, drawn or kept (on a drawn side it does what that slot's
     centre does, hiding the view shown there); only a side with no slot
     gets a new one. A view placed in a slot but hidden there cannot be
     dropped on that slot's centre or strip (a rail click shows it). Esc,
     the palette and the leader end a
     live drag. A window-edge drop on a side with no slot splits the active
     editor group's edge (`LayoutTree::place_beside_group`; with the GUI's
     single editor group it is the window edge). Not tried in a real
     window: the highlight in light and dark, aiming at the strips, a drag
     leaving the window.
   - *Built as (making room):* a placement that makes a slot must leave it
     visible, where ADR-0052 §6 alone would collapse it every frame (FILES
     with FIND below it in a 0.2 column, ASK dropped right of FILES: the
     column cannot hold both side by side). After placing, and closing or
     refilling the slot the view left, the window fits the layout; while
     the new slot, or a leaf visible before, collapses (a slot joining a
     split between two others can push out the later one), the cell
     holding the split that collapses it grows along that split's axis,
     in the nearest split above it on that axis, to the split's full
     minimum. It takes from that cell's siblings only what each has above
     its own minimum, so none of them collapses and the editor never goes
     under its minimum; then the next collapse is checked, a bounded
     number of times (`LayoutTree::make_room`, the other addition outside
     the GUI crate). The result is kept only when the new slot is
     visible and no leaf visible before the placement collapsed; otherwise
     nothing changes (layout, keyboard, saved file) and a flash says
     `No room for <view> here`. All slot-making paths share one helper
     (`Workspace::place_new_slot`). A drop zone that would not fit is still
     drawn (whether it fits is worked out on release, not each frame), so
     the release is where the flash explains it.
9. **Deferred (the movable rail is decided in ADR-0055; the modifier-click
   stays deferred):** a movable rail (a window-level `rail` position: left,
   right, top, bottom, in a preset or the layout file; not a leaf in the
   tree), and a modifier-click on the rail.

## Considered options

- **Keep the empty slot and only fix moves.** Rejected: the empty slot is the
  state users do not understand; every rule that hides or closes it (ADR-0052
  Ruling 12) is a surprise of its own.
- **Split always takes the next unplaced view silently.** Rejected: which view
  appears would depend on history.
- **Drop zones first.** Rejected as a first step: most work, mouse only, and it
  needs these commands for the keyboard.
- **A rail Shift+click.** Deferred: the side to open on needs a second
  decision, which the chooser already answers.

## Consequences

- The session-only "opened empty" state is gone: no command produces a
  slot that is drawn without a view. The last slot of a side kept by §1
  after a move is undrawn, and takes no space until a view is shown in it.
- The split action no longer produces a slot without a view, so the
  "split slots are not saved until a view lands" rule goes away.
- The TUI is unaffected (ADR-0052 §8).
