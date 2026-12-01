# M5b-2 D3 — FILES listing into logic (TUI only)

Spec: design/adr/0049, design/adr/0050, CONTEXT.md, CLAUDE.md. Inventory (authoritative design): plans/m5b2/inventory.md — read §2 (2a–2c) and §8 D3 in full.
Slice context: D1, D2, G1, G2 done (M5b-2 slice 1, manual gate passed). This is D3 (TUI only, TUI behaviour unchanged). G3 (GUI FILES drawer) follows after.

## Global constraints
- NEVER run git write commands. No subagents. The user commits.
- TUI behaviour unchanged. Every existing test passes with unchanged assertions (tests may move with their code). GUI code untouched except what must compile.
- tui/src/logic names no UI crate and no `crate::{components,app,app_screen}` (check-logic-layer.sh). CLAUDE.md rules: file mutation only via kimun_core; never hardcode `.md` or `/`.
- Gates (all 7): cargo fmt --all -- --check; cargo clippy --workspace --all-targets -- -D warnings; cargo nextest run --workspace --no-fail-fast; RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace; cargo check --profile bench --workspace --all-targets; python3 .github/scripts/check-host-fs.py; bash .github/scripts/check-logic-layer.sh.
- Reports: plans/m5b2/task-d3a-report.md, task-d3b-report.md.

## Task D3a — split the SearchList engine
Inventory §8 D3 step a: `logic/list/{seams,load,core}.rs`: `ListRow` (match_text, yank_target), `RowSource`, `Emit`, `Loaded`, `Filter`, `OrderFn`, `LoadEngine`, `ListCore<R: ListRow>` (rows/display/leading/selection/order/filter/query/poll/update_rows/select*, fuzzy filter). TUI `SearchRow: ListRow` adds `to_list_item` + `visual_height`; `SearchList` composes `ListCore` + input/autocomplete/rects. Mechanical over all row types. All 53 engine tests keep their assertions (they may move to the logic half where they test only core).
Scope guard: if the full split proves infeasible, STOP and report with a concrete reason (do not half-land).

## Task D3b — FilesModel in logic
Inventory §8 D3 step b: `logic/files.rs`: `FileListEntry` (data) + `entry_order` + `PropertyValues`, `DirListingSource`, `FilesModel` (current_dir, open_note, sort, group_dirs, property sort, navigate / refresh_if_showing / set_open_note / update_note_row / rename_note_row / apply_sort / activate → `Activation::{Navigate(dir), Open(note), OpenAttachment(path), Create(path)}`) owning a `ListCore<FileListEntry>`. `SidebarComponent` wraps `FilesModel` + its `SearchList` UI half. `PropertySort` (sortable.rs, pure part) moves too. Tests: the 8 order tests and the sidebar's 29 keep assertions; new FilesModel tests for activation, open-note marker, Up row filter-exempt, Create row.
