# 0060. GUI motion is presentation, built on the kit's primitives

Date: 2026-11-14

## Status

Accepted

Builds on ADR-0052 (the layout tree), ADR-0055 (the rail) and ADR-0058 (tabs).
It changes none of their rules. It adds how a change between two layouts is
drawn.

## Context

Every layout change in the GUI is instant. A slot opens, a tab appears, the
rail hides, a view moves, and the next frame shows the end state. We want
these changes to be smooth. We also want a new view or a new layout change to
get the same behavior without its own animation code.

The layout is not left to flexbox. Each frame, `refit` and `render_node` in
`gui/src/workspace/tree_view.rs` give every leaf a pixel size from the tree
weights. A leaf that is hidden, collapsed or closed is not drawn at all.
So an animation cannot wrap one element. It must know the old and the new
rectangle of every leaf. It must also keep a leaving leaf on screen after the
model dropped it.

The kit (`gpui-kit` 0.9.1, `gpui_kit::base::motion`) provides keyed
transitions. A transition retargets from the current value. It asks for a
frame only while a value moves. It draws the end state under
`cx.reduce_motion()`. Tests step it with the executor clock.

## Decision

1. **Motion is presentation only.** The layout tree, the focus, the saved
   session and the `{note}` variable change at once. The renderer draws the
   screen catching up. Nothing in the logic layer knows about time, so the TUI
   is untouched and no existing rule or test depends on a duration. A command
   is never refused or delayed because a motion is running.
2. **Geometry is tweened at the layout level, keyed by identity.** Each
   slot has a presence that follows whether the layout model shows it. The
   presence is two values from 0 to 1, one for the frame and one for the
   content. The layout pass scales the slot's weight and minimum by the
   frame value. Neighbors move because sizes come from the weights on every
   frame, so no store of old rectangles is needed for a slot that appears or
   leaves. A slot, the rail, the tab strip and each tab label have a
   key (`MotionKey`), and the store keeps a frame value and a content value
   for each. A key that appears for the first time can start from zero (a new
   tab label). One that was there before anyone looked adopts its target. A new view or a new layout change gets motion by using these
   keys, not by wrapping itself. A cell that changes size without opening or closing is a weight
   key (`CellKey`: the child's last leaf, its depth, and whether
   the cell is one leaf), tweened
   like the rest. A column added beside a slot, and a keyboard resize, move
   over time. A slot that appears after the first frame enters from nothing.
   A cell that gets wrapped changes its last leaf, so its key: a new weight
   key starts from the key of a leaf inside its cell. A weight moves over
   the frame stage of its speed, the clock of a slot's frame, so a column
   that opens and the cell it takes room from do not overshoot together. A
   cell's minimum counts each leaf by the share its frame has, so a column that opens does
   not force its cell wide at once. A slot removed from the
   tree leaves a ghost: a spacer that holds the px its cell last had and
   gives them back as its weight decays, so the cells next to it grow into
   its room over time. Only a leaf cell leaves one, and it is drawn only
   where it stood: in a split along the same axis, between the two
   neighbours it had. A cell that was not drawn leaves none, and a snapping
   frame drops the ghosts that exist. A leaf that only changed its key (its split collapsed around it) is no ghost. When a split of two collapses into the cell that stays, `render_node` draws that cell in a one-child split of its own with the ghost beside it, until the ghost is gone, so a column or a stack of two closes with motion too. One limit stays: a keyboard resize step reads the
   cells as last painted, so a second step inside one motion starts from the
   position on screen, and two quick steps move less than two slow ones.
   Fixing it needs the model's pair share, which the layout tree does not
   expose.
3. **Three primitives.** The frame tween moves and resizes things by key.
   Presence handles something entering or leaving a row or column. It serves
   a panel that grows along one axis (a slot, the rail, the tab strip). It
   also serves a repeated item (a tab label). Content reveal stages a leaf's
   content.
4. **A slot's content is pinned while its frame moves.** It is laid out once
   at its final size and the moving frame clips it. Editor groups do not
   move, so no leaf declares a policy. Content is pinned only while its own element
   moves. At rest it fills its cell, box or frame to the pixel. A fixed size
   from the layout math at rest was off the real size by a pixel or more and
   cut the right border of a slot.
5. **The reveal order is fixed.** On enter the frame moves first and the
   content appears second. On exit the content fades first and the frame
   collapses second. The content timing is a fixed fraction of the frame
   timing, not a number of its own.
6. **Two named speeds and one curve.** Quick (about 120 ms) is for small
   things such as a tab appearing. Standard (about 200 ms) is for a pane
   opening or closing. A third, for a large rearrangement, is not built: a
   preset draws in place. A call site names the kind of change. It never passes
   a raw duration or curve. The one curve (ease-out) eases each of
   the two values on its own, in either direction. One value with a curve
   that depends on the direction jumps when a motion reverses, and one eased
   value made the frame full after a quarter of the duration. Reduced motion (`[gui] reduce_motion`) is handled
   only inside the framework: every motion ends at once.
7. **A change during a motion starts a new motion from what is on screen.**
   It never queues and never waits. The kit shortens a reversed motion by the
   distance already covered, so a close reversed late reopens quickly.
   Several changes in one frame give one tween per leaf, all starting
   together. We rejected blocking changes during a motion. It needs time in
   the model. It cannot refuse events that already happened (a restore, a
   server losing a capability, a note deleted on disk). It also drops a quick
   second keypress.
8. **Some changes are drawn at once.** The window size changed since the last
   frame (resize, fullscreen, first frame). A divider is being dragged, so it follows the pointer exactly. The
   workspace was just opened or switched, which includes a session restore
   (its landing snaps the next frame, so restored tabs are drawn in place)
   and onboarding. Zoom starts or ends. Reduced motion is on. Small-window
   collapse follows from the window size, so it snaps too. The framework
   decides this where it compares rectangles, so no call site checks it. A call
   site can still force a snap for its own case. A rail position change
   (left, right, top, bottom) is also instant: it is rare and animating the
   direction of the whole window has little value.
9. **Moving a view is an exit plus an enter.** The old frame runs its exit
   and the new frame runs its enter. One view is one element with one id,
   and drawing it twice breaks hover and accessibility state. So the old
   frame closes blank, with ids of its own, and the view is drawn once, in
   its new slot. This holds for a slot that stays in the tree, which is the
   last slot on its side. A slot that is removed from the tree leaves a
   ghost spacer instead, as decision 2 says. A view that flies from one
   slot to another as a shared element is left for later. Each tweened thing already has a stable key,
   so a view key will be one more key kind.
10. **We build on the kit's motion primitives and write no tween engine.** Our
    code is the language on top: the speeds mapped to kit transitions, the key
    scheme, the reveal fractions and the snap list. The
    tokens and decisions are toolkit-free and are tested without a window.
    Only one module names the kit's motion types, so a change in the kit
    reaches one place. There are two stores. The presence store, keyed by
    `MotionKey` (a slot, the rail, the strip, a tab), is generic over a
    leaving snapshot: a widget supplies a spec and a snapshot type of its
    own, and the store gets no field for it. The weights store, keyed by
    `CellKey`, moves the size of a layout cell and keeps what a ghost needs.
    The two never share a key. A split child carries its own motion data
    (`SplitChild`, `CellMotion`) in the layout pass. The three shared pieces,
    the content fade, the frame (`framed`, with the `Clip` rule it follows)
    and the cover over a leaving element, live in `MotionBox`. Time in tests
    is the executor clock. We add no clock of our own.
11. **Every focus signal fades, by one rule.** One list names everything
    that can look focused (`FocusTarget`: a surface, the title and the target
    marker of an editor group, the cursor over a rail cell), and one table
    (`is_focused`) says when the model counts each as focused. Each has a
    focus amount from 0 to 1 in the presence store. It is a key that is not
    staged: it moves at the quick speed with no delay, in both directions,
    because a color has no frame to open before its content. Every signal
    draws its color through one helper, `focus_color`, which mixes its
    resting color and its lit color by that amount. A thing that appears
    after the first frame starts from zero, so it fades in. The groups of
    every tab have a target, and a hidden tab's active group stays lit while
    the editor has the keyboard, so a switch of the shown tab fades nothing.
    The model focuses at once, and element ids and roles that follow the
    focus stay instant. A slot removed from the tree has no focus amount and
    no border: it is drawn as a spacer, and the slot that takes the focus
    fades in. A slot that is hidden while it has focus keeps its key, so its
    border fades out while it closes.

12. **A widget whose height follows its content tweens one measured value.**
    The facet view's top bar is the first case. It eases between measured
    heights at the quick speed, and its first-use hint collapses with it, so
    the column below makes one motion. The widget draws no extra element at
    rest. It snaps, with no motion, on its first frame, when its width
    changed, when its content is taller than its cap, when a stop inside it
    takes the keyboard, and under reduced motion. A new change during a
    motion retargets from the value on screen and never queues. The kit has
    no height-to-height transition, so a measuring frame comes first and the
    motion starts on the next frame.

## Consequences

- The renderer holds a displayed rectangle apart from the real one, and a
  leaving leaf is drawn from a snapshot after the model dropped it.
- A rapid toggle looks slightly rubbery in the middle, because each reversal
  restarts the ease.
- Lists that stream and re-sort (FILES, FIND) get no row motion in the first
  version. A naive row animation runs on every keystroke in a query. A
  later list-row presence tool must reuse the same speeds and reveal order.
- The kit's motion API is at 0.9.x. Pinning one module to it limits the cost
  of a change, and the cost remains.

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

### As built, 2026-12-06

The rectangle uses a presence key, `MotionKey::Zoom`, and not the value
tween (`ValueSpec`). The value tween is keyed by layout cells only, and the
function that the spec named for it does not exist. A presence key is the
recipe in the module doc of `gui/src/workspace/motion.rs`. It gives the
reveal order, the reverse from the value on screen and reduced motion with
no change to the presence store. The frame value moves the rectangle, and
the content value fades the wide content.

The zoom snaps alone through `Motion::forget` on its key, in two cases:
another tab shows, or the zoomed leaf is no longer drawn in the
arrangement. The other snaps (first frame, window size, divider drag, rail
move, reduced motion) still apply to every key. A zoom fits the arrangement
behind it on every frame, so a slot that collapsed during a zoom is known
at the exit.

The fallback was not taken: the exit draws the arrangement with the current
layout pass.

### As built, 2026-12-06: one zoom module

`gui/src/workspace/zoom_frame.rs` owns the life of the zoom key. It
builds the key's spec, decides when the key snaps alone, and keeps the
leaf that an exit moves. The presence store keeps no zoom policy: the zoom
snapshot and the shown tab left it. `Workspace::motion_frame` asks the
module once before the store samples and once after, and stores one
`ZoomDraw` for the frame. The drawing code reads that value.

A leaf change in the middle of a zoom motion now starts from the
rectangle on screen, as item 4 asks. Before, the rectangle jumped for one
frame to the new leaf's cell rule. The view in the rectangle changes to
the new leaf at once, because a crossfade draws two views (decision 9).

### As built, 2026-12-06: one builder and a draw plan

One builder, `render_zoomed_view` in `gui/src/workspace/zoom_motion.rs`,
draws the zoomed view at rest and in motion. The view always sits under
one wrapper id, `ZOOM_VIEW_ID`, so its element path does not change at the
end of a motion. Rest is the builder's end case: the whole area, the wide
layout, opacity 1, and no arrangement under it. At rest the wrapper fills
the area in the layout flow, and it has no rectangle of its own. Only the
zoomed view's footer in its wide layout carries the zoom segment. Before,
a moving slot zoom drew a second zoom button in the arrangement's footer.

`gui/src/workspace/draw_plan.rs` says how each leaf is drawn in one frame:
absent, in the frame, leaving, the zoom's blank cell, or zoomed.
`Workspace::motion_frame` builds it once per frame, after the zoom frame,
and only the render code reads it. The plan also holds the frame's
`ZoomDraw`, which `ZoomFrame::after_sample` returns. `ZoomFrame` no longer
stores a copy of it. Commands, focus and fit read the layout model. The keyboard resize step is a command, so it reads the
model and not the plan.
