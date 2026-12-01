# M5b-2 G3 — GUI FILES drawer view

Spec: design/adr/0049, design/adr/0050, CONTEXT.md, CLAUDE.md. Inventory: plans/m5b2/inventory.md §2 (2a–2c), §5, §6, §7, §8 G3. D3 landed (logic `FilesModel`, `ListCore`): read plans/m5b2/task-d3b-report.md "Public FilesModel API". Slice context: G1/G2 done (Workspace hosts NoteSession, owns the AppTx receiver; see plans/m5b2/task-g1-report.md, task-g2-report.md).

## Global constraints
- NEVER run git write commands. No subagents. The user commits.
- Read first: .agents/skills/gpui-kit/SKILL.md + references/coding-guides.md, .agents/skills/gpui-kit-design-guides (+ references/design-guides.md). Never invent a GPUI API: grep ~/.cargo/registry/src/*/gpui-pre-0.3.11/ and gpui-kit-0.9.0/ . Check gpui-kit list/tree/breadcrumb/input components before hand-rolling.
- CLAUDE.md: GUI only reads files; all mutation via core; never hardcode `.md` or `/`; check-host-fs.py and check-logic-layer.sh (logic must not name gpui). Colors via theme tokens in gui/src/theme.rs.
- Gates (all 7): cargo fmt --all -- --check; cargo clippy --workspace --all-targets -- -D warnings; cargo nextest run --workspace --no-fail-fast; RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace; cargo check --profile bench --workspace --all-targets; python3 .github/scripts/check-host-fs.py; bash .github/scripts/check-logic-layer.sh.
- GPUI test runtime caveat (inventory §6, ui_tests.rs): real-vault tests need a current-thread tokio runtime driven by the test.
- Report: plans/m5b2/task-g3-report.md incl. a manual-gate checklist.

## Task G3
Replace the FILES placeholder in the left drawer with a GPUI view over `FilesModel` (default `ListCore` holder):
- Construct from the vault the Workspace holds; `navigate` to the open note's parent (or root) on first show / after first note open when listing empty; `Workspace` drains AppTx: on `Redraw` → `poll()` + notify; on `FileOp::{Created,Deleted,Renamed,Moved}` → `refresh_if_showing` / `rename_note_row` (mirror TUI `handle_file_op`/`on_entry_op`/`on_note_renamed` row effects only; dialogs are M6); on note open/save → `set_open_note`, `update_note_row` (retitle on save).
- View: breadcrumb (build from `get_slices()` + `append`, never `/`), rows with dir/note/attachment Lucide icons, title + filename, journal subtitle, open-note marker, selection highlight, virtualised list (read the real API), journal/sort default per FilesModel.
- Filter input (gpui-kit input) with `Create: <q>` row via `set_query`; Up row filter-exempt.
- Keys when drawer focused: Up/Down, Enter activate, Backspace/Left = up one dir, typing goes to filter, Escape clears filter then returns focus to editor. Click selects; double-click (match the TUI rule in sidebar.rs) or Enter activates. Perform `Activation`: Navigate → `navigate`; Open → Workspace opens note via the session (save-before-switch, existing G2 path) and focuses editor; OpenAttachment → open externally (`open::that_detached` at the edge; record as deviation, attachment view is M7); Create → `spawn_create_and_open`.
- Wire `OpenFileBrowser` (primary+e, add Ctrl+Shift twin per keymap rules; update keymap tests and the "every shared action bound or marked unbound" test): show FILES in the left drawer, reveal the note's dir only if elsewhere (keeps filter/selection), focus the drawer.
- Tests: GPUI UI tests (navigate dir, filter + create row, activate note opens it, selection keys, marker follows open note, refresh on Created) + keymap tests. Existing tests keep assertions.
