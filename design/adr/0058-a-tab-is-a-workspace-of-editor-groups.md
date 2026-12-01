# 0058. A tab is a workspace of editor groups

Date: 2026-11-13

## Status

Accepted

Amends ADR-0052 where it makes editor groups leaves of the layout tree and
lets presets nest slots between them.

## Context

The GUI editor shows one note. We want several open notes (tabs) and several
notes side by side (splits). Both change the same region, so we decided them
together. The layout tree already allows several editor groups, but
`Workspace` holds one editor and one attachment view behind them.

## Decision

A tab is a workspace, as in Vim tab pages. It owns an arrangement of editor
groups split side by side, so one tab can show several notes.

- The layout tree has exactly one leaf for the editing area, the editor
  region. The region draws the tab strip and the shown tab's groups. If the shown tab
  changes, slots, the rail and their placements stay as they are, because
  they belong to the window.
- A note is open in at most one editor group across the whole window.
  Opening a note that is already open shows its tab and focuses its group.
- A plain open replaces the note in the active group. A new tab and a split
  are explicit actions and start with an empty group. While the keyboard is
  in a slot or on the rail, the active group wears a target marker.
- The tab strip is hidden with one tab. If a tab has two or more groups,
  each group shows a header (title, unsaved marker, close, drag handle).
- A group header drag does not open the strip: with one tab it stays
  hidden, as there is no other tab to aim at (the plus button needs a
  strip, so a lone tab's group cannot be dragged to a new tab). This
  reverses the first rule, which showed the strip for the drag.
  Dropping on a tab label moves the note into that tab, as a new split on the
  right of its active group; the source tab stays shown unless the move
  closed it. Dropping on the plus button moves the note into a new tab.
  Dropping on a group edge still splits that group, and dropping on a
  group's centre or header swaps the two groups' notes.
- Tabs, their arrangements, the note in each group and the active tab and
  group are restored per workspace. A missing note is dropped from its
  group. A rename or move updates every group that holds the note, and a
  move of a single open note follows it to its new path. A delete turns its
  group into an empty group in place.
- A command-line launch with a note keeps the stored arrangement until a
  structural change (a tab or group added, removed, moved or swapped);
  opening another note in its one group does not replace it. A note opened
  while a stored record restores is queued and opens in the active group
  once the restore lands. A stored file that cannot be read (another
  build's version, a failed read) is never overwritten until a real
  change.
- The keyboard moves a group like a view. With the editor focused, Alt+Shift
  and an arrow (Cmd+Option+Shift on macOS) move the active group toward that
  side: it swaps places with the neighbor that directional focus would reach,
  and with none there it goes to that outer edge of its tab as a split across
  the whole tab. A group that already fills the edge stays; a lone group does
  not move. The moved group stays active. While zoomed the move refuses with a
  flash; while a stored record restores, or while a close writes its notes, it
  does nothing, because it would rearrange a layout the user has not seen and
  be written over the stored record. The chords are the ones that move views in
  slots, so one family acts on whatever has the keyboard. The editor gives up
  Alt+Shift+Left and Alt+Shift+Right as select-word (Ctrl+Shift+Left and Right
  keep it, and on macOS Option+Shift is untouched); the GUI has no users, so
  the rebind is free.
- Layout presets cover only slots and the place of the editor region. They
  never describe splits, and applying one leaves tabs untouched.
- One set of chords moves focus across groups and slots. Tabs use the
  browser chords. The GUI has no users yet, so this rebinds Ctrl+Tab,
  Ctrl+Shift+Tab, Ctrl+T and Ctrl+W (close tab; in vim Insert mode, and
  while vim holds a pending sequence, Ctrl+W stays the editor's), Alt+L and
  Alt+R (toggle the sides), and Alt+E and Alt+F (focus cycle). On macOS
  the last four are Cmd+Option+L/R and Cmd+Option+E/S.

## Considered options

Per-group tab strips (VS Code). A tab is a note and each split has its own
list. It suits "jump back to one note", but it does not give a saved
multi-note workspace and it conflicts with the glossary's plan for tabs. The
user chose the Vim model.

Tabs that own the whole layout tree. It needs fewer tree changes, but the
file list and the other slots change with every tab.

Shared buffers, so one note can appear in two groups. It supports two parts
of one long note side by side. But the engine's rope has value semantics.
Each editor owns its undo history, so sharing needs a new ownership design.
Left for later. The one-open-copy rule removes the diverging-save risk.

## Consequences

A toolkit-free `EditorRegion` model sits beside `LayoutTree` in the logic
crate. It holds the tabs, and each tab holds its own tree of groups. The outer
tree keeps one editor leaf in place of `Leaf::Group`. The group operations
(`groups`, `active_group`, `split_group`, `close_group`) move into the tab;
`edge_group` is removed (outer-edge placement goes through
`place_beside_editor`). The spec error `MultipleEditorGroups` becomes an error about a
second editor region. Directional focus tries the shown tab's groups first and
then the neighboring slot. The drop zones get an inner layer (split a group at
its edge, swap at its centre) and an outer layer (a slot beside the whole
region). Zoom on the editor shows
the active group only and follows it: directional focus moves between the
tab's groups while zoomed, and showing another tab ends the zoom. The first milestone moves the editor, find bar, open note and
attachment out of `Workspace` into per-group state, with no visible change. The drop zones treat the editor region as one
target. Session state lives in a `SessionFile`, one per workspace, beside the
`HistoryFile` in the app directory. It is frontend code, not core, and not in
the vault, because an arrangement belongs to one machine. It stores vault
paths as plain values and does no path work on them. A note renamed while the
GUI is closed drops out of the restore. Manual tab names are a
later addition on top of the automatic label.
