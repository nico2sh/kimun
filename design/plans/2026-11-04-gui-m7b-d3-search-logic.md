# M7b — D3: search logic into logic (TUI only, mechanical; behaviour byte-identical)

Spec: plans/m7/inventory.md §D3 (authoritative; read §0-§5, the search-browser sections, "User rulings" and the
decisions: decision 12 keeps the term "Query panel" and fixes its stale CONTEXT.md definition during D3).
Move the toolkit-free search pieces out of tui/src/components into tui/src/logic (re-exports at the old paths so
every TUI call site and test compiles unchanged):
- `query_vars.rs` -> `logic::query` (vars + context); `saved_search_breadcrumb.rs` -> `logic::query`;
  `emphasis_needles` / `error_reason` -> `logic::query`; `is_default_query`, `BacklinkSource` + `load_query` +
  `split_paragraphs` + `extract_context_multi` -> `logic::query` (FIND rows: `QueryRow`, its `ListRow` impl moves,
  the ratatui `SearchRow` impl stays).
- `resolving.rs` -> `logic::list`; `search_provider.rs` -> `logic::pickers::search`.
- `sortable.rs` directive fns -> `logic::sort` (the `SortableList` trait stays unless a GUI need is clear).
- `PreviewPane` state (minus the header `Rect`, which becomes the TUI's own field) + `preview_highlight` ->
  `logic::preview`.
- query-syntax tables -> `logic::query::SYNTAX`.
- saved-searches list source (virtual Backlinks entry + `list_saved_searches`, delete) and the save-search hint
  enum -> `logic::saved_search`.
- CONTEXT.md: **Query panel** currently says "right-hand panel" (stale since the rail): redefine it (glossary only,
  no implementation detail) as the FIND view per inventory decision 12.
Constraints: `tui/src/logic` names no UI crates nor crate::{components,app,app_screen} (check-logic-layer.sh must
stay green); FS only through core; no `.md`/`/` hardcoding. Existing tests of the moved modules move WITH them
(query_vars 11, breadcrumb 9, preview_highlight 7, search_provider 9, sortable 3, query_highlight pure ones,
preview_pane state ones) and every TUI component test stays unchanged and green. The preview split is the only
non-move: say exactly how you split it.
Note: core link forms just changed (NoteTarget, `<`/`>`/`lk:`/`fwd:` semantics, `resolve_note_target`); do not
touch that, but do not break it.
Report plans/m7/task-d3-report.md: the exact API the GUI search browser (G4) / FIND+TAGS views (G5) / saved
searches (G6) / sort dialog (G7) should call (how rows load, how the query is parsed/executed, cancellation/
async, the preview loading and highlight, debounce points the TUI has), plus anything in the TUI that is
coupled and must be duplicated or split in the GUI slices.
