# M6 slice E — D4: note-picker providers into logic (TUI only, mechanical)

Spec: plans/m6/inventory.md §6 "D4" (+ "G4" for the consumer, NOT in this task).
Move the toolkit-free picker logic out of the TUI components into `tui/src/logic/pickers/` so the GUI picker
(G4) can share it: `components/note_browser/file_finder_provider.rs`, `link_results_provider.rs`,
`format_journal_date`, and the `open_selected` rule (note_browser/mod.rs ~352-381: what Enter does on a note row /
`Create: <q>` row / directory etc.). Keep re-exports at the old paths so TUI code and tests compile unchanged.
`search_provider.rs` stays (M7).
- logic must not name UI crates nor crate::{components,app,app_screen} (check-logic-layer.sh). If a provider
  depends on a component trait (e.g. a SelectorProvider/RowSource trait that lives in components), split: the
  trait-free data/ordering/filter part moves to logic (`ListRow`/`RowSource`/`ListCore` from `logic::list` if they
  fit — check `logic::files` for the pattern), the thin adapter stays in components. Do not invent a new
  abstraction if `logic::list` already covers it; say so in the report.
- Add small provider tests (order: recency/ranking, fuzzy filter, `Create: <q>` row present only when the query is
  non-empty and no exact match, link results listing every match). note_browser's 19 existing tests stay UNCHANGED
  and green. TUI behaviour unchanged.
- The report (plans/m6/task-d4-report.md) must give the exact API G4 should call: how to build the finder rows for a
  vault (async/blocking?), how recency order is obtained, the `Create:` row rule, the link-results list, and what
  `open_selected` returns for each row kind (an enum the GUI can match).
