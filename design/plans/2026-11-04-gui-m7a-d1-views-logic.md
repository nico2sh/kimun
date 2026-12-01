# M7a — D1: drawer-view data into logic (TUI only, mechanical)

Spec: plans/m7/inventory.md §D1 (authoritative; read the whole inventory §0-§5 for context and the "User rulings"
section). Move the toolkit-free parts of tui/src/components/drawer_views.rs (TAGS, LINKS, OUTLINE data) into
`tui/src/logic/views/` (module name per inventory decision 12): `tags` (TagEntry, TagSource), `links` (LinkEntry,
LinksSource, unlinked rule incl. the `is_like` self-exclusion), `outline` (OutlineEntry + OutlineModel
{ note, revision, entries } with `sync(note, revision, text_fn) -> Changed` and `resolve(target)`). `ListRow` impls
move with their types; `SearchRow` impls (ratatui-coupled) stay in drawer_views.rs; re-exports at the old paths so
every TUI call site/test compiles unchanged. Optionally (only if trivial): the pinned dialog's load job
(`list_pinned_notes` + `exists` -> `PinnedRow`s) for the later pinned slice.
- logic must not name UI crates nor crate::{components,app,app_screen} (check-logic-layer.sh); no `.md`/`/` hardcoding;
  FS reads only; TUI behaviour and all existing TUI tests unchanged and green.
- Tests: move the pure drawer_views tests that cover these types; add `OutlineModel::sync` unchanged-revision and
  moved-heading cases; links tabs on a temp vault; tag order.
- Report plans/m7/task-d1-report.md with the exact API G1 (GUI LINKS/OUTLINE views) should call, how sources are
  built/refreshed (async? blocking?), and what the GUI must supply (note path, revision, text).
