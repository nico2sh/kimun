# Folder Chooser Location Field Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The shared GUI folder chooser gets one Location field. The field takes a path or a fuzzy filter. The list grows with the window. The keys fit a text field.

**Architecture:** The pure rules go in the toolkit-free logic layer, in `tui/src/logic/onboarding.rs`. The rules sort text into a path or a filter. They resolve a path. They rank names. The chooser, in `gui/src/workspace/folder_chooser.rs`, owns the field and the ranking state. It handles Enter, Esc and the arrow keys through kit field actions, as the move dialog does. The three hosts change in one place only: where they treat a chooser field as focused. The hosts are the setup assistant, Preferences > Workspaces and Preferences > Keyboard.

**Tech Stack:** Rust, GPUI through `gpui-kit`, `nucleo` through `fuzzy_rank`, `kimun-core` (`system`).

**Spec:** `design/plans/folder-chooser-path-field.md` holds the decisions of the design interview of 2026-11-24. The terms Folder chooser and Location field are in `CONTEXT.md`.

## Global Constraints

- There is one field, the Location field. An empty value means no filter. Its placeholder shows the folder being browsed.
- A path starts with `~`, is a full path, or holds a path separator. A relative path is read from the current folder. Any other text is a filter.
- Core decides what a separator and a full path are. Core expands `~`. Never hardcode `/` or `.md`.
- Enter on a path opens a folder in the list. It does not choose the folder. In files mode, a path to a file with the right extension picks that file (`FolderChooserEvent::ChosenFile`).
- In folder mode, a path to a file shows the message "That is a file, not a folder". A missing path shows "That folder does not exist". The chooser stays where it was. The message sits under the field and goes at the next key. There is no Tab completion.
- The filter is fuzzy and ranked through `fuzzy_rank`, the code behind `file_ops::filter_directories`. The best match is first and selected. An empty field keeps the alphabetical order. In files mode the filter covers folders and files.
- On open, the field has the keyboard. Up and Down move the selection from the field. Enter opens the selected row, or goes to the typed path.
- Ctrl+Enter and Cmd+Enter choose the current folder, as today.
- Esc clears the text first. From an empty field, Esc closes the chooser.
- Left and Right belong to the caret. Alt+Up goes up one folder, and Cmd+Up does the same on macOS. Backspace in an empty field also goes up. The `Up` button stays.
- The plain N shortcut goes. Ctrl+N and the `New folder…` button make a new folder. Files mode has neither. The hint lines match the keys.
- Browsing to another folder empties the field. This covers a click, `Up`, a path and Enter on a row.
- The list height is about 45 percent of the window height. The floor is 14 rem and the ceiling is 36 rem. The numbers are named constants. One rule serves all three hosts. There is no setting.
- The Keyboard section keeps its scroll to the chooser. If the whole chooser does not fit in the pane, the pane shows the chooser's top.
- Out of scope: last-folder memory, a home folder shortcut, Tab completion.
- The chooser reaches the disk only through core (`logic::onboarding::list_subdirs`, `list_files`, `create_subdir`) and `kimun_core::system`. Reads in the GUI can use `std::fs`. The CI script `.github/scripts/check-host-fs.py` stays green.
- Colors and sizes come from the theme and shared constants. Ids keep the host prefix. Every control works from the keyboard.
- The GUI has no users yet, so changing the chooser keys is free.
- Docs for people go in `docs/content/` in plain English. Plans stay in `plans/`.
- Each task ends green on its own tests, on `cargo test -p kimun-gui` and on `cargo test -p kimun-notes`. A random GUI test can fail under load. Run it again before you debug it.

## Commits

The user asked the controller to commit. The controller commits after each task review, on branch `folder-chooser-location-field`, with the attribution lines. Implementers do not commit.

## Review Focus

- Backspace in a field with text edits the text. Only an empty field goes up. (Task 4)
- Esc with text clears it. Esc from an empty field closes the chooser. Esc never closes Preferences or the assistant as a side effect. (Task 4)
- Typing `n` in the field types an `n`. It never opens New folder. (Task 4)
- These paths end in a message or a move, never in a panic or a stuck listing: a trailing space, `~user`, `.`, `..`, a file in folder mode, a missing folder and a very long path. (Task 3)
- The filter keeps the selection on the best match. A listing that lands late does not reset the filter. (Task 2)
- A tall window caps the list at 36 rem. A very short window keeps 14 rem, and the pane scroll still reaches the buttons. (Task 5)
- The setup assistant and Workspaces still pick a folder with the mouse alone, with the keyboard alone and with Ctrl+Enter. (Task 4)

---

### Task 1: The location rules in the logic layer

**Files:**
- Modify: `tui/src/logic/onboarding.rs`, beside `list_subdirs` (line 551) and `list_files` (line 579)
- Test: the onboarding test module (find it with `rtk grep -rn "list_files" tui/src/logic`)

**Interfaces:**
- Produces `pub enum LocationInput { Empty, Filter(String), Path(String) }`.
- Produces `pub fn classify_location(text: &str) -> LocationInput`. It trims the text. Text that is empty after the trim is `Empty`. If the trimmed text starts with `~`, is absolute, or holds a separator, it is `Path`. Otherwise it is `Filter`. Use `std::path` or a core helper to decide.
- Produces `pub enum LocationError { NotFound, NotAFolder, Unreadable(String) }`. Its `Display` gives "That folder does not exist", "That is a file, not a folder", and the system text.
- Produces `pub enum Resolved { Folder(SystemPath), File(SystemPath) }`.
- Produces `pub fn resolve_location(text: &str, current: &SystemPath, files: Option<&str>) -> Result<Resolved, LocationError>`.
  - It expands `~` through core (`SystemPath::resolve` or `system::home()`).
  - It reads a relative path from `current`.
  - It normalizes `.` and `..` through core.
  - A file with the extension `files` gives `File`. Any other file gives `NotAFolder`.
  - If core lacks a function that is needed, add it to `kimun_core::system`, never to the GUI.
- Produces `pub fn rank_names(names: &[String], query: &str) -> Vec<usize>`. It returns indexes, best first, through `fuzzy_rank`. For an empty query it returns all indexes in order. Place it next to `filter_directories` in `tui/src/logic/file_ops.rs` and re-export it, or in onboarding.rs. Keep one `DirRow`-style row type.

- [ ] **Step 1: Write the failing tests.**
  - `classify_location_reads_path_or_filter`, with these cases: "", "  ", "docs", "~", "~/notes", "/tmp", "sub/dir", "a b".
  - `resolve_location_expands_home_and_reads_relative_paths`, in a temp dir.
  - `resolve_location_reports_a_missing_folder_and_a_file_in_folder_mode`.
  - `resolve_location_picks_a_file_with_the_extension_in_files_mode`.
  - `resolve_location_handles_dot_and_dotdot`.
  - `rank_names_puts_the_best_match_first_and_keeps_order_when_empty`.
- [ ] **Step 2: Run them and see them fail.** Run `cargo test -p kimun-notes classify_location resolve_location rank_names`. Expected: FAIL, because the items do not exist.
- [ ] **Step 3: Implement the items above.**
- [ ] **Step 4: Run them and see them pass.** Use the same command. Expected: PASS. Then run `cargo test -p kimun-notes`.

### Task 2: The Location field and the ranked list in the chooser

**Files:**
- Modify: `gui/src/workspace/folder_chooser.rs`
- Test: the chooser tests (find them with `rtk grep -rn "FolderChooser" gui/src --include=*tests.rs`)

**Interfaces:**
- Consumes from Task 1: `classify_location`, `LocationInput`, `rank_names`.
- Produces on `FolderChooser` the field `location: Entity<InputState>`. Its placeholder is the current folder path, updated on every browse.
- Produces `pub(crate) fn location_focused(&self, window: &Window, cx: &App) -> bool`.
- Produces `pub(crate) fn field_focused(&self, window: &Window, cx: &App) -> bool`. When the Location field or the new-folder field has the keyboard, it is true. Replace the uses of `new_folder_focused` with `field_focused`. If a host still needs `new_folder_focused`, keep it.
- Produces the id `{prefix}-chooser-location`, built with `id(prefix, "location")`.

Behavior:
- The field replaces the plain path line in the header. It sits between the `Up` button and the list.
- A `Filter` value ranks the loaded rows by folder name. The ranked rows show, best first, and the first row is selected.
- An `Empty` value shows the alphabetical listing.
- A `Path` value does not filter. The list stays as it was until Enter.
- A listing that lands after the user typed keeps the filter text and ranks again.
- Browsing to another folder empties the field.
- Rows keep their icons, ids and labels.

- [ ] **Step 1: Write the failing tests.**
  - `typing_a_name_ranks_the_listing_and_selects_the_best`.
  - `an_empty_field_shows_the_listing_in_order`.
  - `a_path_in_the_field_does_not_filter`.
  - `browsing_to_another_folder_empties_the_field`.
  - `a_late_listing_keeps_the_filter`.
  - `the_placeholder_shows_the_current_folder`.
  - `files_mode_filters_folders_and_files`.
- [ ] **Step 2: Run them and see them fail.** Run `cargo test -p kimun-gui folder_chooser`. Expected: FAIL.
- [ ] **Step 3: Implement the field, the ranking state and the render change.** Keep the ranked order in a `shown: Vec<usize>` over the loaded rows. The selection and the row accessors (`rows()`, `is_file()`) read through the ranked order.
- [ ] **Step 4: Run them and see them pass.** Use the same command. Expected: PASS. Then run the sibling host tests: `cargo test -p kimun-gui preferences_workspaces onboarding preferences_keyboard`.

### Task 3: Enter on a path, and the messages

**Files:**
- Modify: `gui/src/workspace/folder_chooser.rs`
- Test: the chooser tests

**Interfaces:**
- Consumes from Task 1: `resolve_location`, `Resolved`, `LocationError`.
- Consumes from Task 2: the field.
- Produces `pub(crate) fn go_to_location(&mut self, window: &mut Window, cx: &mut Context<Self>)`. It reads the field.
  - For a `Path`, it resolves off the UI thread, on the blocking pool like the listing, with a stale-result guard by revision.
  - A `Folder` result browses there and empties the field.
  - A `File` result emits `FolderChooserEvent::ChosenFile`.
  - An error shows its message under the field, with the id `{prefix}-chooser-location-error`, in `text_xs`, error color, role status. The message stays until the next key.
  - For a `Filter` or empty text, it opens the selected row. This is the old Enter behavior.

- [ ] **Step 1: Write the failing tests.**
  - `enter_on_a_folder_path_opens_it_without_choosing`.
  - `enter_on_a_relative_path_reads_from_the_current_folder`.
  - `enter_on_a_tilde_path_goes_home`, with a test home.
  - `enter_on_a_file_path_picks_it_in_files_mode`.
  - `enter_on_a_file_path_in_folder_mode_shows_the_message`.
  - `enter_on_a_missing_path_shows_the_message_and_stays`.
  - `the_message_goes_at_the_next_key`.
  - `enter_on_a_filter_opens_the_selected_row`.
- [ ] **Step 2: Run them and see them fail.** Run `cargo test -p kimun-gui folder_chooser`. Expected: FAIL.
- [ ] **Step 3: Implement `go_to_location` and the message line.**
- [ ] **Step 4: Run them and see them pass.** Use the same command. Expected: PASS.

### Task 4: The keys, the hints and the hosts

**Files:**
- Modify: `gui/src/workspace/folder_chooser.rs` (`key`, `HINTS`, `FILE_HINTS`, `actions`, the field actions)
- Modify: `gui/src/workspace/onboarding.rs`, near lines 468-475 and 775-789
- Modify: `gui/src/workspace/preferences/workspaces.rs`, near lines 427-430 and 900-915
- Modify: `gui/src/workspace/preferences/keyboard/file.rs`, near lines 238-270
- Modify: `gui/src/workspace/preferences.rs`, only where the field-escape routing needs it
- Test: the chooser tests and the three hosts' tests

**Interfaces:**
- Consumes from Tasks 2 and 3: the field and `go_to_location`.

Behavior:
- When a chooser opens, `window.focus` goes to the Location field.
- The chooser handles the kit field actions.
  - `MoveUp` and `MoveDown` move the selection.
  - `Enter` calls `go_to_location`.
  - `Escape` clears the text. From an empty field, it emits `Cancelled`.
- Backspace in an empty field goes up. Alt+Up goes up from anywhere in the chooser (Cmd+Up on macOS).
- Ctrl+Enter and Cmd+Enter choose the current folder in folder mode.
- Ctrl+N and the `New folder…` button open the new-folder field in folder mode only.
- The plain N key, Left, Right and Backspace with text belong to the field.
- The hosts use `field_focused` for the check "a field has the keyboard". A host never takes Enter, Esc or the arrows from the Location field.
- The host's own Esc fallback (close Preferences, ask to discard) does not run while a chooser is open.
- `HINTS` reads "Up and Down: select · Enter: open or go to the path · Alt+Up: up · Ctrl+Enter: choose · Ctrl+N: new folder · Esc: clear or back". Add a macOS variant with Cmd where the key differs. `FILE_HINTS` drops the folder-only parts.

- [ ] **Step 1: Write the failing tests.**
  - In the chooser tests: `the_location_field_has_the_keyboard_on_open`, `up_and_down_move_the_selection_from_the_field`, `esc_clears_the_text_then_closes_the_chooser`, `backspace_edits_text_and_goes_up_only_when_empty`, `alt_up_goes_up_one_folder`, `typing_n_types_an_n`, `ctrl_n_opens_new_folder_in_folder_mode_only`, `ctrl_enter_chooses_the_folder`, `the_hints_match_the_keys`.
  - In the host tests: `the_setup_assistant_chooser_picks_a_folder_with_the_keyboard_alone`, `workspaces_chooser_esc_closes_only_the_chooser`, `the_keyboard_section_chooser_esc_closes_only_the_chooser`. The existing mouse tests stay green.
- [ ] **Step 2: Run them and see them fail.** Run `cargo test -p kimun-gui folder_chooser onboarding preferences_workspaces preferences_keyboard`. Expected: FAIL.
- [ ] **Step 3: Implement the focus on open, the field actions, the new `key` table, the hints and the host changes.**
- [ ] **Step 4: Run them and see them pass.** Use the same command. Expected: PASS. Then run `cargo test -p kimun-gui`.

### Task 5: Height that follows the window, and the Keyboard scroll rule

**Files:**
- Modify: `gui/src/workspace/folder_chooser.rs`, the list container height and the constants
- Modify: `gui/src/workspace/preferences/keyboard/file.rs` and `gui/src/workspace/preferences.rs`, the scroll to the chooser (`content_scroll`)
- Test: the chooser tests and `preferences_keyboard_tests.rs`

**Interfaces:**
- Produces `pub(crate) fn list_height(viewport_height: Pixels) -> Pixels`, with the constants `LIST_MIN_REMS = 14.0`, `LIST_MAX_REMS = 36.0` and `LIST_FRACTION = 0.45`. Use the rem size of the window for the conversion. The render reads `window.viewport_size()`.

Behavior:
- The list container height is `list_height(viewport)` and no longer a fixed `rems(14.)`. This holds in every host.
- The Keyboard section scrolls its pane on open, so that the whole chooser shows.
- If the chooser is taller than the pane, the pane scrolls so that the chooser's top is at the pane's top.

- [ ] **Step 1: Write the failing tests.**
  - Pure: `list_height_clamps_to_the_floor_and_the_ceiling` and `list_height_is_a_fraction_of_the_window_between`.
  - Window: `a_tall_window_gives_a_taller_list` and `a_short_window_keeps_the_floor`. Resize the test window and measure the list bounds.
  - Keyboard section: `the_keyboard_chooser_is_fully_in_view_when_it_fits` and `a_chooser_taller_than_the_pane_shows_its_top`.
- [ ] **Step 2: Run them and see them fail.** Run `cargo test -p kimun-gui list_height folder_chooser preferences_keyboard`. Expected: FAIL.
- [ ] **Step 3: Implement the height rule and the scroll rule.** Read the real `ScrollHandle` API in the gpui source. The earlier waves used `scroll_to_bottom`.
- [ ] **Step 4: Run them and see them pass.** Use the same command. Expected: PASS. Then run `cargo test -p kimun-gui`.

### Task 6: Docs

**Files:**
- Modify: the page of `docs/content/using-kimun/` that describes `Choose folder…` and `Choose file…`. Find it with `rtk grep -rn "Choose folder" docs/content`. It is usually `desktop-app.md`.

- [ ] **Step 1: Write the docs.** Explain the Location field. Cover typing a name to narrow the list, and typing or pasting a path then pressing Enter. List the keys: Up and Down, Enter, Esc, Alt+Up or Cmd+Up, Backspace in an empty field, Ctrl+Enter and Ctrl+N. Say that the list grows with the window. Make sure that every key and message matches the code, with a grep. Use plain English. Keep each step to one instruction and 20 words. Use no semicolons, no em-dashes, no other modal verbs than can, will and must, and no bold lead-ins.
- [ ] **Step 2: Run the docs build.** Run `cd docs && zola build`. Expected: PASS.
- [ ] **Step 3: Run the full gate set** from the memory note on the CI gates. The set is fmt, module boundary, host-fs, clippy cold, bench profile, docs with `-D warnings` cold, `cargo test --workspace` and fmt again. Report each exit code.

## Self-Review

- Spec coverage: one field (Tasks 1 and 2). Path or filter by content (Task 1). Enter on a path and the messages (Task 3). A fuzzy ranked filter (Tasks 1 and 2). The keys, hints and hosts (Task 4). Height and the Keyboard scroll rule (Task 5). Docs (Task 6). The out-of-scope items stay out.
- Types: each type and function is named once. Later tasks use the same names.
- Open risk: Task 4 changes the keys of three hosts at once. The host tests for mouse-only and keyboard-only paths are the net. The platform key for "up" is the one detail the design left open: it follows the platform convention, Alt+Up or Cmd+Up.
