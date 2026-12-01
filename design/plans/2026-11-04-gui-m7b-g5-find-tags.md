# M7b — G5: FIND and TAGS drawer views (GUI) — MEDIUM-HIGH risk (largest view; full-text-per-row load)

Spec: plans/m7/inventory.md §G5 (authoritative; also §0-§5, search sections, "User rulings", decisions 4/10/13) +
plans/m7/task-d3-report.md (exact search-logic API; the TUI rules to duplicate: `set_note`, `apply_query`,
`RunTagQuery` quoting, no debounce in the TUI) + plans/m7/task-g4-report.md and task-g4-followup-report.md
(search browser: source, debounce, preview model, WRAPPED preview with off-thread wrap, column measuring, taller
layout — reuse, do not copy-paste). Reuse: `drawer_list.rs` (the one drawer-list component: virtualised, selection,
keys, stable ids) used by LINKS/OUTLINE; `links.rs`/`outline.rs` as the view pattern; shared FILES `entry_row`;
`picker.rs`/`search.rs` (query source, `Create:` rule not needed here, error row via `error_reason`, preview
loading + wrapping + `logic::preview` model); modal host for the F1 syntax help (the same "Query syntax" dialog
G4 built); route performer (`route.rs`: lift `FindWithQuery`, `RunTagQuery`, FIND/TAGS placeholders in
workspace.rs), shell_layout rail (FIND and TAGS entries stop showing "Coming soon"); note lifecycle (`note.rs`
open = save-before-switch; emphasis on open as G4 does); theme.rs (kit theme mapped; map any new kit widget roles
and extend its test); ChordLabels/chord_label.

Build what the inventory G5 section says. Rulings/clarifications:
1. FIND view (single instance, ADR-0050): query Input at the top (no autocomplete, no syntax highlighting),
   title "Backlinks" for the default query else the query/breadcrumb (`logic::query` breadcrumb helpers), a sort chip
   READ-ONLY showing the current order directive (G7 makes it open the sort dialog: render it as a disabled/ghost
   chip with the directive text), a `[F1] Syntax` button opening G4's syntax dialog, result rows (title, filename,
   context paragraph) with the Preview pane expand cycle Collapsed -> Context -> Full from `logic::preview`
   (`PreviewModel`; the TUI keys `l`/`h`; GUI-native: keyboard Right/Left or a toggle button plus mouse click on the
   row's expand control; single-letter verbs `o` open, `y` yank only when the list has focus and no text input is
   focused — decision 13 says desktop keys, single letters only in vim mode: choose and report). Enter / double-click
   opens through `open_note` WITH emphasis (same mechanism as G4). `{note}` queries re-run on note switch (the TUI
   `set_note` rule, query_panel.rs ~410-417); revealing the view keeps an in-progress query; the default query is
   backlinks of the open note.
2. Query execution: through the D3 logic (`load_query`/`BacklinkSource`/search provider), OFF the UI thread, newest
   query wins (abort previous), invalid query -> `error_reason` error row. Debounce typing ~150 ms (constant + test
   with the test clock) — the TUI has none but the GUI types into a live view; Enter runs immediately.
3. PERFORMANCE (explicit user concern, finding 10): each load currently reads the full text of every hit to build
   context paragraphs. Do not do that on the UI thread; cap per-row context size and the rows materialised
   (virtualised list; if a broad query returns thousands, build rows lazily or in the background task with a cap and
   an "N more results — refine the query" footer; pick the least invasive option that keeps the TUI's behaviour
   byte-identical and say what you did). Measure with a 5k-note temp vault (an #[ignore] timing test is fine) and
   report; memory must stay bounded.
4. TAGS view: `label_counts` list (most-used first), local fuzzy filter input (`logic::list::fuzzy_rank`), count
   shown as meta on each row, Enter / double-click -> FIND with `#label` (quoted exactly as `RunTagQuery`; a label
   with spaces) and shows FIND. Refresh on reveal and after indexing finishes / file ops that change tags (reuse the
   LINKS refresh events); load off-thread, newest wins.
5. Routes: `FindWithQuery("<{note}")` (leader `f b`), `RunTagQuery` (palette/leader/`#tag` follow chooses: G4's
   `FollowLabel` opens the BROWSER prefilled — keep that; RunTagQuery from a TAGS row goes to FIND), leader `f t`
   shows TAGS. Both views live in either drawer and split under FILES like LINKS/OUTLINE (placement model unchanged).
6. Data safety: GUI only reads; opening saves first (flush failure refuses and keeps the view as is with the error);
   no `.md`/`/` hardcoding; one modal at a time (F1 help is the only modal here).

Tests (GPUI + real temp vault, current-thread runtime like views_tests.rs / search_tests.rs): per inventory G5
"Tests": FIND runs a query and lists rows with context; `<{note}` follows the open note on a note switch; sort chip
shows the directive; preview Collapsed/Context/Full + scroll (wrapped text as G4); Enter opens with emphasis; invalid
query shows the reason; debounce (typing fast runs once; latest wins; no stale rows); reveal keeps the query;
TAGS lists counts most-used first, fuzzy filter, Enter fills FIND quoted and shows it; leader `f b` / `f t`;
both views in either drawer; hidden views do no work; large result cap + footer; placeholders gone for FIND/TAGS.

Report plans/m7/task-g5-report.md: decisions (key bindings chosen, performance mitigation + measurements),
caveats, ~16 step manual checklist (backlinks, a tag, a property query, preview cycle by keyboard and mouse,
FIND + FILES split, broad query scroll/memory, light/dark).
