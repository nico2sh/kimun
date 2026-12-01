# 0050. The GUI layout is a shared tree and the keymap is per frontend

Date: 2026-11-03

## Status

Accepted

Amends ADR-0049 §7 (shortcuts are literal) and §9 (M5 scope).

Amended by ADR-0052: the layout becomes a recursive tree (§2, §3 and §5 changed; the keymap and directional focus stand).

Amended by ADR-0064 for the Preferences edit path.

## Context

M5 adds the editor shell to the GUI: rail, drawers, footer, saving. Three things
about the TUI's shape no longer fit a graphical frontend:

- The TUI's `PanelOrder` is a fixed left→right line (rail → drawer → editor) with
  one drawer, sized in terminal columns.
- The TUI's keys are `KeyCombo` strings shaped by what a terminal can report
  (kitty protocol or not). ADR-0049 §7 kept them literal and deferred a GUI
  override layer. A window has no such limit: Cmd on macOS, Alt+Arrow, and so on.
- Wanted: resizable and re-sideable drawers, two views stacked in one drawer
  (files above, backlinks below), views placeable on either side (as in
  Obsidian), and later two notes side by side.

Retrofitting a tree layout onto a finished GUI is the expensive path, so the
model is decided now and the UI for it arrives in stages.

## Decision

1. **Vocabulary.** An **editor group** is a leaf of the editor Panel's layout; the
   editor stays one Panel and splitting happens inside it. The **active group**
   owns save, the footer and `{note}`. A **drawer** may be split into **drawer
   slots**, each holding one **drawer view**. "Pane" stays unused (it names the
   editor viewport and the Preview pane). See CONTEXT.md.
2. **The layout state is toolkit-free logic**, in the Logic layer
   (`tui/src/logic`), generalising `PanelOrder`. One recursive node type (leaf, or
   split with an axis and ratios) serves both regions: drawer slots and editor
   groups. Panel order is rail → left drawer → editor → right drawer. The right
   drawer is hidden and empty by default, so the default layout is today's. Sizes
   are ratios or clamped units; the TUI maps them to columns, the GUI to pixels.
   The TUI runs on it with one drawer, one slot, one group, behaviour unchanged.
3. **Two drawers, views placed per side.** Each drawer is a vertical stack of up to
   two slots (the type allows more). A drawer view is placed in one slot of one
   drawer (several views may share a slot, one shown; see Follow-ups); placing a
   view elsewhere moves it. The rail stays on the
   far left and only launches views, opening each in the drawer where it lives
   (default left). Moving the whole sidebar to the right is "move all views".
   Drawer views are identified by an id in the layout state, not a closed enum,
   so a later view registry needs no layout change. Custom views are not planned.
4. **Directional focus** is geometric over the visible regions: Alt+Arrow on
   Linux and Windows, Cmd+Option+Arrow on macOS. No wrap at edges (the existing
   cycle chord keeps wrapping). Up/Down act only between stacked slots or groups
   and are not swallowed otherwise. Hidden panels are skipped. It works at Panel,
   slot and group level, not inside a drawer view (list focus keeps its own
   rules). Ctrl+Arrow stays word motion in the editor and fields; the GUI drops
   Alt+Left/Right word motion (duplicates of Ctrl/Option).
5. **Persistence** in the `[gui]` table of the shared `config.toml` (the TUI
   ignores and preserves the keys): one entry per placed view,
   `[gui.views.<view-id>]` with `side` (`"left"`/`"right"`), `slot` (an integer
   index, 0 the top, so a third slot only raises the cap) and `shown`; and each
   drawer's width, visibility and split ratio in the flat keys
   `drawer_<side>_width`, `drawer_<side>_visible`, `drawer_<side>_split`. Saved
   when a drag ends or a toggle happens. Entries for ids the GUI does not place
   (unknown, a newer build's) are kept as written. Earlier per-drawer lists are
   read as legacy input and migrated on the next save (see Follow-ups). The editor group tree is **not**
   persisted: M5 has one group and reopens the last note as the TUI does. A split
   tree's settings shape is decided when splitting arrives.
6. **The GUI has its own keymap**, amending ADR-0049 §7. Action names stay shared
   in the Logic layer (`FocusRegion(Dir)`, `OpenFind`, `ToggleDrawer`, ...); only
   the chords differ. The GUI table lives in `gui/` with `[gui.keys]` overrides and
   does not read the TUI's `[keys]`. Defaults use a `primary` modifier (Cmd on
   macOS, Ctrl elsewhere); overrides may also name `cmd`, `ctrl`, `alt`, `shift`.
   Vim rule: while the editor has focus in vim mode, vim keys win for
   Ctrl+letter on Linux and Windows, and app commands go through the palette,
   leader, or non-colliding chords (Ctrl+Shift+letter, Alt+letter). On macOS Cmd is
   free, so primary chords just work. In plain mode, or with another region
   focused, app chords win. The loader rejects an override that binds one chord to
   two actions in the same context, and reports it in Preferences > Keyboard.
7. **Delivery.** M5a decouples (layout model, shared action vocabulary; TUI green,
   GUI untouched). M5b is the GUI shell: keymap, rail, both drawers with resize,
   toggle, move-view and persisted settings, drawer slot splitting (files above,
   find below), the single-group editor panel, footer, saving through core, link
   following, directional focus. Deferred: editor group splitting UI,
   drag-between-drawers, custom views.

## Considered options

- **Layout state in `gui/` only** — simpler now, but focus and group routing
  become untested logic inside GPUI views.
- **One dock with a left/right setting** — covers the first wish only; two
  drawers with per-view placement is the same model plus one more node.
- **Ctrl+Arrow or Ctrl+Alt+Arrow for focus** — the first costs word motion in
  the editor, the second collides with GNOME's workspace switching.
- **Extract a shared logic crate** — rejected again, see ADR-0042: a published
  crate's dependency must be published forever. The Logic layer is already free
  of UI crates and CI keeps it so, which makes a later extraction mechanical.
  Feature-gating the terminal parts of `kimun-notes` is the cheaper first step.
- **Reuse the TUI keymap with a GUI override layer** — keeps chords shaped by
  terminal limits as the default.

## Consequences

- M5a touches `PanelOrder`/`PanelSet` (and tests); behaviour in the TUI is unchanged.
- The keymap is the GUI's own; a TUI action added later needs a GUI default too,
  checked by a test that every shared action has a GUI binding or is marked unbound.
- The Query panel and other drawer views keep single-instance state, hence no
  duplicates. Two stacked FIND views would need per-slot state first.
- A shared glossary and the `[gui]` keys grow: `[gui.views.<id>]` entries,
  widths, visibility, split ratios.

## Follow-ups to review later

- **Named, user-defined layouts (2026-11-03, user idea, not scheduled).** A subset
  inspired by herdr's layout files (herdrdev/herdr-layout-examples, `call/layouts/call.json`:
  a tree of `column`/`block` nodes, each with an `id`, a `size` of `px` or `weight`,
  and a content reference). Sketch: named presets in `config.toml`, each a tree of
  rows and columns with weights or px sizes whose leaves are a drawer view, the editor
  or an editor group; switched from the command palette (M6). Out of scope: themes,
  fonts, scripted mods, per-pane styling. The current `[gui]` keys would be the
  default layout. Fits the "settings shape of a split tree is decided when splitting
  arrives" point of §5, so review it together with the editor-group splitting UI,
  after M6/M7. Until then keep the layout tree serialisable.
- **Mouse path for move / split / unsplit / swap** (slot header menu), asked for by the
  design guides; keyboard only after M5b-3.
- ~~A view's home side is not persisted on its own~~. Superseded (2026-11-03) by
  **placements**: every placed view keeps a side and a drawer slot (top or bottom)
  while hidden, with a separate shown flag (at most one shown per slot). The
  special-case memories (`drawer_<side>_hidden`, `drawer_right_home`, home sides)
  are gone. First persisted as per-drawer lists (`drawer_<side>`,
  `drawer_<side>_bottom`, `drawer_<side>_shown`); superseded the same day by
  per-view entries (§5). Every older shape — the lists, `drawer_<side>_hidden`,
  `drawer_right_home` — is read only when `[gui.views]` is absent, migrated on
  the next save (unknown ids in the lists become entries) and its keys dropped.
  The flat drawer keys stay flat: a `[gui.drawer_left]` table would clash with
  the legacy `drawer_left` list key in files not yet migrated.
- **Unsplit merges (2026-11-03).** Unsplit moves every view of the closed slot
  into the other one, so the drawer stays unsplit until Split (or Move Up/Down
  in a split drawer); Split first brings back the view the last unsplit merged
  away (session-only, not persisted). Move Up/Down does nothing in an unsplit
  drawer, and moving a view to the other drawer joins an unsplit or empty
  drawer's single slot instead of splitting it. A plain hide still keeps the
  slot, so showing that view again can re-split the drawer; review whether
  that stays wanted once the mouse path exists.
- **Order within a slot is not persisted.** `[gui.views]` entries carry no
  order: on restore the shown view comes first in its slot, then the others in
  id order. Since empty slots (below) only toggling open a drawer that
  shows nothing depends on it (it shows the top hidden view).
- **Empty slots instead of auto-filled ones (2026-11-04).** Toggling a drawer
  with no placed view opens it empty with a hint (the right drawer by default);
  Split opens an *empty slot* (session-only marker, cleared when a view lands
  in it, on Unsplit, or when the drawer hides) instead of picking a view, so
  the "last merged away / next hidden / first nowhere" pick order and its
  session memory go away. Hiding a view still leaves the other one filling the
  drawer (derived split). Views reach an empty slot by move only: Alt+Shift+
  Up/Down on the shown view (the marker follows the vacated slot), a move from
  the other drawer (takes the empty slot first), or Alt+Shift+Up/Down with the
  rail cursor on a hidden/unplaced view (a rail click never fills it).
  Alt+Shift+Left/Right from the rail are spatial: the rail is at the left
  edge, so Right moves and shows the cursor's view in the left drawer (the
  nearest one) and Left is not handled; the rail keeps the keyboard. The
  rail's side is one constant (`shell_layout::RAIL_SIDE`), so a rail on the
  right would mirror it. **Mouse dragging of views** into
  slots/drawers is a wanted follow-up (with the slot header menu).
- **Inline attachments in the note (2026-11-04, wanted).** M7a ships an in-window read-only attachment view (with "Open externally"); rendering attachments (images first) inline in the editor frame is a later feature that needs its own design (row heights, layout, caching).
