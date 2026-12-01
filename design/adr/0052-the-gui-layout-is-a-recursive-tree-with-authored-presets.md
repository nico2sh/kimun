# 0052. The GUI layout is a recursive tree with authored presets

Date: 2026-11-08

## Status

Accepted

Amends ADR-0050 §2, §3 and §5 (the drawer model and its persistence). ADR-0050's
keymap, directional focus and vocabulary for **editor group** stand.

## Context

ADR-0050 gave the GUI two drawers (left, right) with at most two slots each, and
persisted one entry per placed view. A review against an external layout
reference (VS Code regions, Emacs side windows, Zellij and herdr layout trees)
asked for the GUI to be more flexible, customisable and extensible: relocate Ask,
place panels anywhere, and author layouts by hand.

The code was already half a tree. `Node<L>` (`logic/layout/node.rs`) is a
recursive leaf-or-split with split, remove and layout, and drives editor groups
and each drawer's slots; `regions()` and `focus_dir()` are geometric. Only the
top level was fixed (`PanelLayout { left, right, editor }`). The GUI is not
released, so no saved layout needs migrating.

## Decision

1. **The layout is one recursive tree.** Everything to the right of the
   **Activity rail** is a tree whose leaves are **slots** (hold **drawer views**)
   and **editor groups**, and whose inner nodes split along an axis by relative
   weight. The rail sits outside it. The tree always holds at least one editor
   group, so `{note}`, save and the footer keep following the **active group**.
   The built-in default reproduces today's arrangement (left slot, editor, empty
   right slot) and is the fallback for any invalid preset.
2. **No drawers, no cap in the GUI.** "Drawer" stays the TUI's single column.
   In the GUI a slot is just a node; the cap of two slots, the Split/Unsplit
   pair, the single empty-slot marker and the one-ratio-per-drawer rule are
   replaced by ordinary split-leaf and close-leaf operations, the same ones
   editor groups use. A split carries its own ratio.
3. **Closing a slot never loses a view.** Its views join the nearest slot of the
   sibling subtree that takes over the freed area, arriving hidden. A hidden
   view keeps its placement, so no remembered home can dangle.
4. **A view registry replaces the closed view enum.** A view is registered by id
   with its capabilities and a minimum size. Unknown ids give a clear error and
   fall back to the default layout; a view with no renderer in the running
   frontend is skipped with a warning. External plugin views are not supported.
5. **Presets are authored, separate and never written by the app.** Named
   presets live in their own file as nested TOML (`{ split, children, weight }`
   nodes; leaves are `{ views, shown }` or `{ editor = true }`). `config.toml`
   keeps only the active preset name and the live interaction state (the tree as
   dragged and toggled). Applying a preset copies it into the live state; editing
   the file changes nothing until re-applied, and "Reload presets", "Reset to
   preset" and "Apply preset" are one command. The legacy `[gui.views]`, flat
   `drawer_<side>_*` keys and their migration code are deleted.
6. **Small windows collapse, they do not squeeze the editor.** A slot's minimum
   is the largest minimum of its shown views. When minimums cannot be met, the
   layout pass finds the first overflowing split and collapses its children from
   the last toward the first, skipping any subtree that contains an editor group.
   Collapse is session-only and never rewrites the saved layout; a view below its
   own minimum in a still-visible slot shows a placeholder. An optional per-leaf
   `priority` in presets may override the order later.
   Placement may grow weights, see ADR-0054 §8.
7. **Overlays stay modal and single-slot.** There is no floating placement.
   Configuration may choose the chord and size of the note browser and other
   overlays, nothing more.
8. **The TUI is unaffected.** It keeps its fixed rail, one drawer and one group,
   ignores the preset file as it ignores `[gui]`, and its tests do not change.
9. **Search needs no new decomposition.** `RowSource`, the core query language
   and the Preview pane already are the source, matcher and presenter split.
10. **Everything stays modules of `kimun-notes`.** No `kimun-ui-core` crate
    (ADR-0042, ADR-0049); the Logic layer's CI grep already guarantees "no UI
    crates".

## Considered options

- **A new `kimun-ui-core` crate** — rejected: only the TUI and GUI use it, and
  ADR-0042 forbids new published crates.
- **Fixed regions plus a bottom drawer, flat placement presets** — considered
  first and chosen, then reversed once migration was ruled out as a cost. It
  would have kept the two-slot cap and its special cases, and could not express
  Ask beside the editor.
- **Floating placement for views** — rejected: a second, non-modal focus model
  (z-order, click-through, which Esc closes what) for a need that chord and size
  config cover.
- **Flat or DSL preset formats** — rejected: a parent-reference list is hard to
  read, and a compact string needs a hand-rolled grammar and error messages.
- **Live state as a delta over the preset** — rejected: every conflict (a moved
  view the preset also moves) needs its own merge rule.
- **External plugin views** — rejected: an API-stability and security
  commitment nobody asked for.

## Consequences

- The `PanelLayout` slot and drawer code and its 1,300 lines of tests are
  reworked; `Node` gains per-split ratios and a constraint pass for nested
  minimums.
- Without drag-to-split UI, first-release editing is keyboard commands (split,
  close, move a view to a neighbour in a direction) and hand-edited presets.
  Mouse dragging of views and splits stays a wanted follow-up.
- The GUI and TUI no longer share a layout shape, only the `Node` type and the
  registry's view ids.
- Editor-group tabs, and any Ask-in-a-tab, depend on editor-group splitting and
  stay deferred; see ADR-0053.

## Deviations and clarifications (as built, 2026-11-08)

- **Registry (§4).** The registry is a static table (`logic::view_registry`,
  not `logic::views`, which already held the views' row data) over the
  existing `DrawerView` enum; the enum was not replaced. External plugin views
  stay unsupported. A spec's `needs` is one of `Nothing`, `Semantic`, `Ask`,
  matching the server capabilities.
- **Empty slots (§1).** A slot with no shown view takes no space (left out
  like a collapsed leaf, its weight shared by its siblings, no divider). The
  default's empty right slot is therefore not visible by default, as the old
  right drawer was not. *Amended by ADR-0054:* the "opened empty" state (a
  slot drawn with a hint and no view, from a side toggle with nothing to
  restore or from a split) no longer exists; both ask which view to show.
- **Side toggles.** The left and right toggles act geometrically: the left
  side is every slot whose rectangle lies entirely left of the active group,
  the right side entirely right. Toggling off hides the side's shown views
  and remembers them for the session; toggling on restores them, or, with
  nothing remembered or placed on that side, asks which view to show
  (ADR-0054 §6). No visible flag is persisted.
- **Collapse (§6).** Collapse is recomputed every frame from the fit and is
  session-only. Focus is not restored to a slot when it comes back from a
  collapse.
- **Drawing.** Each slot has a header naming its view; drawn neighbours are
  separated by a 1px gap. Between two drawn children of one split that gap
  is a divider, also when hidden or collapsed siblings sit between them in
  the tree (ordinary splits flatten into one split, so this is common): the
  divider and the leader's grow/shrink steps resize between the two nearest
  drawn siblings, and the hidden ones keep their weights. Dragging or
  stepping a divider stops at either cell's drawn minimum.
- **Presets (§5).** The presets file is `layouts.toml` beside `config.toml`.
  Applying or resetting a preset builds with the same capability policy as the
  startup restore (`RESTORE_CAPS`: semantic and ask both assumed), so a view
  that is merely unavailable right now (the server has not reported yet) is
  kept, not dropped; only a view no frontend can host is skipped with a
  warning.
- **Closing (§3).** When the area a closing slot frees goes to an editor
  group, its views go hidden to the nearest remaining slot in reading order on
  that side, then the other side; closing the last slot is refused.
- **TUI (§8).** The TUI keeps `PanelLayout` untouched, so two layout models
  exist for now; deleting the GUI-only parts of `PanelLayout` is a later
  cleanup.
- **Retired actions.** `MoveViewToLeftDrawer`, `MoveViewToRightDrawer`,
  `SplitDrawerSlot`, `UnsplitDrawerSlot`, `MoveViewUp` and `MoveViewDown` were
  deleted without aliases: the GUI is unreleased and the TUI never bound them.
  Their replacements are split, close slot and move-to-neighbour in a
  direction.
- **Presets file errors.** A `layouts.toml` that does not parse keeps the
  current layout on screen and flashes once (on open and on "Reload layout
  presets"), leaving no presets to apply; a missing file gives no flash and
  no presets. This is the as-built meaning of "fall back to the default
  layout with one flash": the layout on screen is never replaced by a load.
  A preset that does not build changes nothing and flashes its errors once.
- **One editor group.** Validation refuses a layout with more than one
  `editor = true` leaf (naming the second one's path) until editor-group
  splitting exists; the model itself still supports several groups.
  Weights whose sum overflows are refused too.
- **Reset layout to default.** An always-present palette row installs the
  built-in default layout (through the same path as applying a preset:
  session-only state dropped, the editor focused, saved) and clears the
  recorded preset. It is the way back from any arrangement the commands
  cannot undo, such as a closed left slot, without a presets file.
- **Closing while zoomed.** Closing the zoomed slot ends zoom; its views go
  hidden to the absorbing slot as for any close (see ADR-0053).
- **Placement commands.** Split asks for a view, moving toward nothing makes a slot, and vacated slots close; see ADR-0054.
