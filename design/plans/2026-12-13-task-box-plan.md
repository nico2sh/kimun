# Task box rule: implementation plan

> For agentic workers: use superpowers:executing-plans to carry out this plan. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: one editor method, `task_box(row)`, finds the task box of a row. The overlay and the click use it, and it agrees with core's `toggle_task`.

Source of the decisions: `design/adr/0087-one-editor-rule-finds-a-task-box.md`.

## Global constraints

- The editor parse keeps its parser options (ADR 0087, decision 4).
- Visible changes are allowed only as ADR 0087 lists them. Each one has a test.
- The owner commits. Do not commit.
- Test commands: TUI `cargo test -p kimun-notes --lib`, GUI `cargo test -p kimun-gui --bin kimun-gui`.

### Task 1: The agreement test

Files:
- Modify: `tui/src/logic/editor/markdown/container_prefix_agreement.rs` or the display tests in `tui/src/logic/editor/display.rs`

- [ ] Step 1: Write the test. Build a display for each note below. For each row, compare three answers: the `TaskBox` overlay columns, the columns of `task_marker_at_screen` (or of `task_box`), and the box that `toggle_task` flips. All three give the same box, or all three give none. Notes:
  - `* [ ] a`, `+ [x] a`, `1. [ ] a`, `1) [x] a`, `> - [ ] a`, `-\t[ ] a`, `> - > 1. [x] a`
  - `- parent` over `    - [ ] child`
  - `    - [ ] code` at the top level
  - a fence that holds `- [x] in fence`
  - `para` over `2. [ ] lazy`
  - `- [ ]` at the end of a line
- [ ] Step 2: Add a check for the done strike: each row with a `[x]` box has a `TaskDone` overlay from the box end to the line end, and no other row has one.
- [ ] Step 3: Run the test. Expected: it fails on the rows that ADR 0087 lists as visible changes.

### Task 2: `task_box` and its two callers

Files:
- Modify: `tui/src/logic/editor/display.rs` (`task_box`, `derive_content_overlays`)
- Modify: `tui/src/logic/editor/editor.rs` (`task_marker_at_screen`)

- [ ] Step 1: Add `task_box(row)` to the editor display. If the parse gives the row no list sigil, it returns `None`. Else it returns `task_marker_cols` of the row text.
- [ ] Step 2: The overlay loop calls `task_box`. It pushes `TaskBox` for the box. For a box that holds `x` or `X`, it also pushes `TaskDone` from the box end to the line end.
- [ ] Step 3: `task_marker_at_screen` calls `task_box`. Remove its `is_in_code_block` check.
- [ ] Step 4: Run the TUI and GUI test commands, the fuzz test with `KIMUN_FUZZ_SEEDS=200`, clippy and fmt.
- [ ] Step 5: Ask for one review of the whole change. Report each visible change with its test.

### Task 3: Core finds tasks as the editor does

Added after the hand check of 2026-12-13 (ADR 0087, decision 6).

Files:
- Modify: `core/src/note/tasks.rs` (`toggle_task`)

- [ ] Step 1: Add a test first. Under an empty task, `- [ ]`, a blank line and `    - [ ] nested`, line 2 toggles. Add a test for lines that are no task: indented code under a paragraph, a fenced line, a lazy `2. [ ] x` line, a box in the middle of the text, `- [ ]x` and a box in code inside an item.
- [ ] Step 2: `toggle_task` parses without `ENABLE_TASKLISTS`. For each item, it takes the marker with `item_list_marker` and reads the box right after the gap.
- [ ] Step 3: Add the nested note to the editor agreement test. Run the core, TUI and GUI test commands, clippy and fmt.
