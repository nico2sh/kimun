# 0023. DrawerHost stays separate from PanelSet

Date: 2026-07-14
Status: Accepted

## Context

An architecture review proposed merging `DrawerHost` into `PanelSet`: two
layers appeared to publish the same interface (PanelSet re-exposes nine
one-line accessors that forward into DrawerHost), the rail-cursor ↔
active-drawer-view coupling looked split across the two modules, and the
drawer's 7-way view routing had zero tests.

A closer look weakened the case. DrawerHost owns real, cohesive state and
behaviour: the active **drawer view**, `ConfigInfo`, and the per-view
dispatch for input, mouse, hints, and render. Applying the deletion test to
today's code, a merge would move those matches into PanelSet verbatim —
relocation, not concentration — while PanelSet (columns, focus order,
divider drag, mouse hit-testing, the editor⊕attachment sum type of
ADR-0017) took on a second responsibility. The rail-cursor sync concern was
stale: it already lives in exactly one method (`PanelSet::open_drawer_view`).

The defects that were real: the CFG view was implemented as inline special
cases inside DrawerHost's dispatch (every sibling view is a component), and
the routing was untested.

## Decision

`DrawerHost` remains the drawer column's view owner; `PanelSet` owns
columns, focus, and visibility. The nine typed forwarders are the screen's
API surface, not a smell — they keep `EditorScreen` ignorant of which layer
owns a panel.

Instead of merging, the drawer was deepened in place: CFG extracted into a
`ConfigPanel` component so the dispatch is uniform across all seven views,
and the routing rules (FIND's key-only delivery, the FIND mouse split, CFG
keys) pinned by tests on DrawerHost itself.

Revisit only if PanelSet ever needs to make per-view decisions (today it
asks DrawerHost via `active_drawer_view`/`is_text_input` and never matches
on the view itself), or if a second drawer-column instance appears.

## Consequences

- Future architecture reviews should not re-propose the merge unless a
  revisit condition holds; the deletion test on DrawerHost now clearly
  reads "concentrates".
- New drawer views follow one recipe: a component plus one arm in each of
  DrawerHost's four dispatch methods — never inline view logic in the host.
