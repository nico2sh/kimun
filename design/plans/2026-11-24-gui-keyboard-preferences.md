# GUI Keyboard Preferences Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a Keyboard section to the GUI Preferences. The section changes one chord per action. It warns about a moved chord. It exports and imports the changes as TOML.

**Architecture:** The edit logic is pure data in a new `gui/src/keymap/draft.rs`. It builds on the existing `Keymap`, `Scope` and `parse_chord`. The raw overrides travel in `PreferencesModel` (shared Logic layer), so dirty state and Save use the existing draft and write path. The section is a new `Section::Keyboard` in `gui/src/workspace/preferences.rs`. Save replaces the active keymap with `keymap::init`. The function `keymap::observe` already refreshes the chord hints.

**Tech Stack:** Rust, GPUI through `gpui-kit`, `toml`, `kimun-core` (`system::replace_atomically`).

**Spec:** the design session of 2026-11-24. It is recorded in `design/adr/0064-an-interactive-shortcut-edit-takes-the-chord-the-loader-never-does.md`, in `CONTEXT.md` (terms Chord, Shortcut override, Keymap file) and in `design/adr/0050-the-gui-layout-is-a-shared-tree-and-the-keymap-is-per-frontend.md` §6.

## Global Constraints

- An action has one chord in the section. The `[gui.keys]` file format keeps its lists, so older overrides load.
- If two scopes overlap (`Scope::overlaps`), an interactive edit takes a chord from the other action. The loader and an imported file keep "first claim wins".
- A chord lost to a steal is saved as an override with an empty list (`Action = []`).
- Draft model: nothing is kept until Save. Cancel discards. Import fills the draft. Reset all clears every change in the draft.
- The keymap file is a top-level `[keys]` table with overrides only. It writes `primary` for Cmd or Ctrl.
- Capture refuses a character key with no modifier. It also refuses Enter, Tab and Backspace with no modifier. Esc cancels the capture and is never assigned. A chord that the vim rule takes is allowed, with a note on the row.
- The leader chord is the `Leader` action row. Leader sequences are out of scope.
- Never hardcode the `.md` extension or `/`. Host file writes go through `kimun_core::system`. Reads can use `std::fs`.
- Element ids start with `preferences-keyboard-`.
- Docs for people go in `docs/content/` in plain English. Plans stay in `plans/`.
- The user makes the commits, so no task commits.
- Each task ends green on its own tests and on `cargo test -p kimun-gui`. A random GUI test can fail under load, so run it again before you debug it.

## Review Focus

The most likely cases come first. Each line names the task that owns its test.

- You pick the chord that the same action already holds. Nothing changes and no warning shows. (Task 2)
- You take a chord from an action that has two chords, a default and its vim twin. The holder keeps the other chord. (Task 2)
- You clear both the leader chord and the Preferences chord. The window stays reachable. The CFG view button opens Preferences, and Reset all restores the defaults. (Task 4)
- You import an empty file, or a file with an unknown action or a bad chord. An empty file resets every change. The bad lines are dropped and listed, and the rest loads. (Task 3)
- You export with no changes. The file holds an empty `[keys]` table, and importing it resets the draft. (Task 3)
- You import a macOS `cmd+...` chord on Linux. The loader does not report it: `cmd` parses as the Super key on every platform, so the chord loads. (Task 3)

---

### Task 1: Carry the raw key overrides in settings and the Preferences model

**Files:**
- Modify: `tui/src/settings/gui.rs` (add `set_key_overrides` beside `key_overrides`, line 379)
- Modify: `tui/src/logic/preferences.rs` (struct at line 332, constructor near line 387, `dirty` at line 585, write path near `apply_display` at line 633)
- Test: the test module of `tui/src/settings/gui.rs` (near line 520) and `tui/src/logic/preferences/tests.rs`

**Interfaces:**
- Produces: `GuiSettings::set_key_overrides(&mut self, keys: &BTreeMap<String, Vec<String>>)`. An empty map removes the `keys` table. Any other map writes one array of strings per action, sorted by name.
- Produces: `PreferencesModel.gui_key_overrides: BTreeMap<String, Vec<String>>` (pub). The constructor reads it from `s.gui.key_overrides()`.
- Produces: `PreferencesModel::apply_keys(&self, s: &mut AppSettings)`. If the map differs from `s.gui.key_overrides()`, it calls `set_key_overrides`. Call it where `apply_display` is called.
- Changes: if `gui_key_overrides` differs from `initial.gui.key_overrides()`, `dirty` also returns true.

- [ ] **Step 1: Write the failing tests.**
  - In `tui/src/settings/gui.rs`: `key_overrides_round_trip` sets `{"ToggleRail": []}` and `{"OpenNote": ["primary+o"]}` and reads them back equal.
  - In `tui/src/settings/gui.rs`: `empty_key_overrides_remove_the_table` asserts `is_empty()` after an empty map is set on a table that held only keys.
  - In `tui/src/logic/preferences/tests.rs`: `changing_key_overrides_makes_the_draft_dirty`.
  - In `tui/src/logic/preferences/tests.rs`: `apply_keys_leaves_other_gui_keys_alone`, where a `[gui] rail` value survives.
- [ ] **Step 2: Run them and see them fail.** Run `cargo test -p kimun-notes key_overrides` and `cargo test -p kimun-notes apply_keys`. Expected: FAIL, because the items do not exist.
- [ ] **Step 3: Implement the items above.** Keep the `keys` table order stable, so a file diff stays small.
- [ ] **Step 4: Run them and see them pass.** Use the same commands. Expected: PASS. Then run `cargo test -p kimun-notes`.

### Task 2: The key draft, the bindable list and the capture rules

**Files:**
- Modify: `gui/src/keymap.rs` (make `Scope`, `Scope::of`, `Scope::overlaps` and `default_chords` `pub(super)`, and add `mod draft;`)
- Create: `gui/src/keymap/draft.rs`
- Test: `gui/src/keymap/tests.rs` (a new section that uses the loader tests' helpers)

**Interfaces:**
- Produces `pub(crate) struct KeyDraft` in `draft.rs`, with these methods:
  - `new(platform: Platform, overrides: &BTreeMap<String, Vec<String>>) -> Self`. It drops unknown action names, because the loader reports them.
  - `chords(&self, action: &ActionShortcuts) -> Vec<KeyInput>`. These are the chords in effect with the draft applied. Use `Keymap::load` on the draft's overrides, then `chords_for`.
  - `holders(&self, action: &ActionShortcuts, chord: KeyInput) -> Vec<ActionShortcuts>`. These are the other actions that hold `chord` in a scope that overlaps the scope of `action`.
  - `assign(&mut self, action: &ActionShortcuts, chord: KeyInput) -> Vec<ActionShortcuts>`. It sets the one chord and removes `chord` from each holder. A holder keeps its other chords, and a holder with none left is saved as `[]`. It returns the holders. If `action` already holds `chord`, it returns an empty list and changes nothing.
  - `clear(&mut self, action: &ActionShortcuts)`.
  - `reset(&mut self, action: &ActionShortcuts) -> Vec<ActionShortcuts>`. It restores the default and takes it from a holder, as `assign` does.
  - `reset_all(&mut self)`.
  - `is_changed(&self, action: &ActionShortcuts) -> bool`.
  - `overrides(&self) -> BTreeMap<String, Vec<String>>`. It holds only actions that differ from their default. Clearing an action whose default is no chord leaves no entry.
- Produces `pub(crate) fn check_capture(chord: KeyInput) -> Result<(), CaptureError>`. `CaptureError` has the variants `NeedsModifier` and `Reserved`, and a `Display` that gives the row message.
- Produces `pub(crate) fn write_chord(chord: KeyInput, platform: Platform) -> String`. It is the inverse of `parse_chord` and writes `primary` for Cmd or Ctrl.
- Produces `pub(crate) struct Row { action: ActionShortcuts, label: &'static str, scope_tag: Option<&'static str> }`, `pub(crate) struct Group { title: &'static str, rows: Vec<Row> }` and `pub(crate) fn bindable_groups() -> Vec<Group>`.
  - The groups are Notes, Editor, Layout and views, Tabs, Search, and Help and system.
  - `scope_tag` comes from `Scope::of`. The values are "editor only", "sidebar and rail only", "where a query is typed" and "search browser only".

- [ ] **Step 1: Write the failing tests.**
  - `assign_takes_the_chord_and_names_the_holder`: OpenNote gets `primary+e` and returns `[OpenFileBrowser]`. OpenFileBrowser then shows as `OpenFileBrowser = []` in `overrides()`.
  - `assign_the_chord_the_action_already_holds_changes_nothing`.
  - `a_holder_with_two_chords_keeps_the_other`, with SearchNotes (`primary+k` and `primary+shift+f`).
  - `scopes_that_do_not_overlap_share_a_chord`: QuerySyntax and KeyboardHelp both keep `f1`, and `holders` is empty.
  - `clear_then_reset_returns_to_default_and_leaves_no_override`.
  - `reset_takes_the_default_from_a_holder`.
  - `overrides_drop_entries_equal_to_default`.
  - `check_capture_refuses_a_bare_character_and_a_bare_enter_tab_backspace`.
  - `write_chord_round_trips_with_parse_chord`, for every default chord on both platforms.
  - `every_action_is_listed_or_marked_not_bindable`. It uses an exhaustive `match` with no wildcard, as `default_chords` does, so a new action does not compile until it is placed.
- [ ] **Step 2: Run them and see them fail.** Run `cargo test -p kimun-gui keymap::`. Expected: FAIL, because `draft` does not exist.
- [ ] **Step 3: Audit what the GUI acts on.** Take every `ActionShortcuts` variant that `default_chords` returns `None` for. Find where the GUI routes it (start in `gui/src/workspace/route.rs`).
  - Mark as not bindable the ones that nothing acts on: `ToggleQueryPanel` (the code says "Nothing acts on it") and `NewEntry` (the desktop has the two chords).
  - Keep `ToggleFacetView`, `OpenQueryAsCollection` and `RefreshCollection`. Their comments say "no chord until the user binds one".
  - For `Text(_)`, check whether the GUI routes a resolved `Text` action. If it does, make it bindable. If it does not, mark it not bindable and add a line to the consequences of ADR-0064.
- [ ] **Step 4: Implement the items above.** `assign` and `reset` share one private `take(&mut self, action, chord)`.
- [ ] **Step 5: Run them and see them pass.** Use the same command. Expected: PASS.

### Task 3: The keymap file

**Files:**
- Create: `gui/src/keymap/file.rs` (add `mod file;` in `gui/src/keymap.rs`)
- Test: `gui/src/keymap/tests.rs`

**Interfaces:**
- Consumes: `KeyDraft::overrides` and `KeyDraft::new` (Task 2), `Keymap::load` and `KeymapError`.
- Produces: `pub(crate) fn export(overrides: &BTreeMap<String, Vec<String>>) -> String`. The result is a sorted `[keys]` table. With no overrides, it is an empty table.
- Produces: `pub(crate) fn import(text: &str, platform: Platform) -> Result<Imported, FileError>`.
  - `Imported` is `{ overrides: BTreeMap<String, Vec<String>>, dropped: Vec<KeymapError> }`.
  - The function parses the TOML, then runs `Keymap::load` on the table. Unknown actions, bad chords and clashes inside the file land in `dropped`, and the first claim wins.
  - Only text that is not valid TOML, or has no `[keys]` table, is a `FileError`.
- Produces: `pub(crate) fn write_file(path: &Path, overrides: &BTreeMap<String, Vec<String>>) -> Result<(), String>`. It uses `kimun_core::system::replace_atomically`.
- Produces: `pub(crate) fn read_file(path: &Path, platform: Platform) -> Result<Imported, FileError>`. It uses `std::fs::read_to_string`.

- [ ] **Step 1: Write the failing tests.**
  - `export_lists_cleared_actions_as_empty_arrays`.
  - `export_with_no_changes_is_an_empty_keys_table`.
  - `import_round_trips_export`.
  - `import_an_empty_keys_table_has_no_overrides`.
  - `import_drops_an_unknown_action_and_a_bad_chord_and_keeps_the_rest`.
  - `import_keeps_the_first_claim_on_a_clash_inside_the_file`.
  - `import_rejects_text_that_is_not_toml`.
  - `import_rejects_a_file_without_a_keys_table`.
  - `import_accepts_a_cmd_chord_on_linux`, which asserts the loader accepts the chord as Super and drops nothing.
  - `write_file_then_read_file_round_trips`, in a temp dir.
- [ ] **Step 2: Run them and see them fail.** Run `cargo test -p kimun-gui keymap::file`. Expected: FAIL.
- [ ] **Step 3: Implement the four functions.** Parse with `toml::Table`. Read each value as a string or an array of strings, as `GuiSettings::key_overrides` does.
- [ ] **Step 4: Run them and see them pass.** Use the same command. Expected: PASS.

### Task 4: The Keyboard section

**Files:**
- Modify: `gui/src/workspace/preferences.rs` (the `Section` enum at line 186, `ALL`, `title`, `slug`, the key handler near line 1155, the render of the right pane)
- Create: `gui/src/workspace/preferences/keyboard.rs` (the state and the rendering of the section, as `workspaces.rs` does for Workspaces)
- Create: `gui/src/workspace/preferences_keyboard_tests.rs`
- Modify: `gui/src/workspace.rs` (register the test module beside the other `preferences_*_tests`)

**Interfaces:**
- Consumes from Task 2: `KeyDraft`, `bindable_groups`, `check_capture` and `write_chord`.
- Consumes from Task 1: `PreferencesModel.gui_key_overrides`.
- Consumes from the editor: the key-down conversion in `gui/src/input.rs` (line 62) and `keymap::format_chord`.
- Produces: `Section::Keyboard` with title "Keyboard" and slug `keyboard`. It comes after Remote images in `ALL`.
- Produces: the ids `KEYBOARD_ID`, `RESET_ALL_ID` and `NOTICE_ID`.
- Produces: the id functions `row_id`, `change_id`, `reset_id` and `warning_id`. Each takes `&ActionShortcuts`.

Behavior of a row:
- It shows the label, the chord from `format_chord` or "none", and the scope tag. Group titles head the rows.
- It always shows Change. If `is_changed` is true, it also shows Reset.
- Change puts the row in the listening state, and the listening state lives on the view, not in `KeyDraft`.
- The next key goes through `check_capture`. If it passes, call `assign` and write `draft.overrides()` into the model.
- Then both rows show "{chord} was {holder label}. Saving clears it there." The row of the holder shows "none".
- If `check_capture` refuses, the row shows the `CaptureError` text.
- Esc in the listening state cancels and does not close Preferences.
- If `Keymap::vim_shadows` is true for the new chord, the row shows "In the editor with vim mode, vim reads this key first."
- Reset calls `reset`. If it takes a chord, the same warning shows. Reset all calls `reset_all`.
- Cancel and Save follow the existing draft flow, because the model is dirty.

- [ ] **Step 1: Write the failing tests.** Use the helpers of `preferences_tests.rs` (`open`, `drive` and the click helpers).
  - `keyboard_section_lists_every_bindable_action_in_groups`.
  - `change_then_a_key_assigns_it_and_marks_the_draft_dirty`.
  - `a_chord_held_by_another_action_shows_the_warning_on_both_rows`, with the exact text.
  - `esc_while_listening_cancels_and_keeps_preferences_open`.
  - `a_bare_letter_is_refused_with_a_message`.
  - `a_vim_shadowed_chord_shows_the_note`.
  - `reset_restores_the_default_and_clears_the_row_warning`.
  - `reset_all_clears_every_change`.
  - `cancel_discards_key_changes`, where the saved keymap stays as it was.
  - `clearing_the_leader_and_preferences_chords_still_leaves_the_cfg_button`, where the `Preferences…` button of `config.rs` still opens Preferences.
- [ ] **Step 2: Run them and see them fail.** Run `cargo test -p kimun-gui preferences_keyboard`. Expected: FAIL.
- [ ] **Step 3: Implement the section.** Use a plain scroll column first. If the list is slow in the tests, change to `uniform_list`.
- [ ] **Step 4: Run them and see them pass.** Use the same command. Expected: PASS. Then run `cargo test -p kimun-gui preferences` for the sibling Preferences tests.

### Task 5: Save replaces the keymap in the running window

**Files:**
- Modify: `gui/src/workspace/preferences.rs` (`apply_saved_preferences`, line 2631) and the place where the model's apply path runs `apply_keys` (Task 1)
- Test: `gui/src/workspace/preferences_keyboard_tests.rs`

**Interfaces:**
- Consumes: `Keymap::load(Platform::current(), &snapshot.gui.key_overrides())`, `keymap::init` and `keymap::observe`. The function `keymap::observe` already refreshes `chord_labels` and the CFG view.
- Behavior: after a saved write, `apply_saved_preferences` loads the new keymap. It logs each `KeymapError` with `tracing::warn!` and calls `keymap::init(cx, keymap)`. The new chord works at once and the old one stops. The F1 reference, the CFG rows and the palette hints show the new chords.

- [ ] **Step 1: Write the failing tests.**
  - `save_applies_the_new_chord_without_a_restart`. After Save, the key resolves to the new action through `keymap::active(cx).resolve`.
  - `save_stops_the_old_chord`. The stolen chord resolves to nothing.
  - `save_writes_gui_keys_and_keeps_other_gui_keys`. It reads `config.toml`.
  - `the_cfg_row_shows_the_new_leader_chord_after_save`.
- [ ] **Step 2: Run them and see them fail.** Run `cargo test -p kimun-gui preferences_keyboard::save`. Expected: FAIL.
- [ ] **Step 3: Implement the call.** Before you finish, run `rtk grep -n "keymap::active(" gui/src`. Look for a view that stores a chord in a field and does not use `keymap::observe`. Fix each one the way `workspace.rs` line 826 does.
- [ ] **Step 4: Run them and see them pass.** Use the same command. Expected: PASS. Then run `cargo test -p kimun-gui`.

### Task 6: Export and import in the section

**Files:**
- Modify: `gui/src/workspace/preferences/keyboard.rs` (Export and Import buttons, two path fields, notices)
- Modify: `gui/src/workspace/folder_chooser.rs` (a files mode that is off by default)
- Modify: `tui/src/logic/onboarding.rs` (a listing of files by extension, through `kimun_core::system::read_dir`)
- Test: `gui/src/workspace/preferences_keyboard_tests.rs`, the chooser tests (find them with `rtk grep -rn "FolderChooser" gui/src --include=*tests.rs`) and the tests of `tui/src/logic/onboarding.rs`

**Interfaces:**
- Consumes: `keymap::file::{export, import, write_file, read_file}` (Task 3), the draft (Task 2), and the chooser host pattern of `preferences/workspaces.rs` (`open_chooser`, `on_chooser_event`).
- Produces: `onboarding::list_files(dir: &SystemPath, extension: &str) -> Result<Vec<SystemPath>, String>`. The result is sorted and has no hidden entries.
- Produces: `FolderChooser::files(self, extension: &'static str) -> Self`, a builder. In files mode the list also shows the files with that extension. A click or Enter on a file raises `FolderChooserEvent::ChosenFile(SystemPath)`. A folder works as before.

Behavior:
- Export has a path field that starts as `kimun-keys.toml` in the home folder. `Choose folder…` opens the chooser in folder mode and puts the folder before the file name.
- The Export button writes `export(draft.overrides())` and shows "Saved to {path}." or the error.
- Import has a path field and `Choose file…`, which opens the chooser in files mode.
- The Import button reads the file and replaces the draft with `Imported.overrides`. It writes the model and shows "Loaded {n} changes." with one line for each dropped item.
- A file error changes nothing and shows the error. Nothing is saved until Save.

- [ ] **Step 1: Write the failing tests.**
  - `list_files_lists_only_the_extension_and_folders_sorted`.
  - `chooser_in_files_mode_chooses_a_file_on_enter`.
  - `chooser_in_folder_mode_is_unchanged`. The existing chooser tests stay green.
  - `export_writes_the_keymap_file_for_the_draft`, in a temp dir.
  - `import_replaces_the_draft_and_does_not_save`. The model is dirty and `config.toml` is untouched.
  - `import_lists_what_it_dropped`.
  - `import_of_a_missing_file_shows_an_error_and_changes_nothing`.
  - `import_of_an_empty_keys_table_resets_the_draft`.
- [ ] **Step 2: Run them and see them fail.** Run `cargo test -p kimun-notes list_files` and `cargo test -p kimun-gui preferences_keyboard::file`. Expected: FAIL.
- [ ] **Step 3: Implement the listing, the chooser mode and the file area of the section.** The chooser stays unchanged for the setup assistant and for Workspaces. Its own review is a separate task in `design/plans/folder-chooser-path-field.md`.
- [ ] **Step 4: Run them and see them pass.** Use the same commands. Expected: PASS. Then run `cargo test -p kimun-gui` and `cargo test -p kimun-notes`.

### Task 7: Docs and the ADR note

**Files:**
- Modify: the page of `docs/content/` that describes the desktop app's Preferences. Find it with `rtk grep -rn "Remote images" docs/content`.
- Modify: `design/adr/0050-the-gui-layout-is-a-shared-tree-and-the-keymap-is-per-frontend.md`. Add one line under §6: "Amended by ADR-0064 for the Preferences edit path."

- [ ] **Step 1: Write the docs section "Keyboard shortcuts".** Explain how to change a shortcut. Explain how to clear and reset one. Explain the warning. Explain how to export and import the file. Add an example `[keys]` file. Keep each step to 20 words.
- [ ] **Step 2: Run the docs gate that CI runs for `docs/`.** See the memory note on the CI gate set and the workflows in `.github/workflows`. Expected: PASS.
- [ ] **Step 3: Run the full gate set.** Run all seven gates from the memory note, including the docs check and the bench-profile check. Report the result to the user.

## Self-Review

- Spec coverage: one chord per action (Tasks 2 and 4). Steal rule and warning (Tasks 2 and 4). Loader rule kept for files (Task 3). `[]` for losses (Task 2). Reuse of the scope overlap test (Task 2). List with groups and scope tags (Tasks 2 and 4). Capture rules (Tasks 2 and 4). Draft with Save and Cancel (Tasks 1, 4 and 5). Per-row Reset and Reset all (Tasks 2 and 4). Export and import with path field and chooser (Tasks 3 and 6). Leader chord as a row (Task 4). Live replace on Save (Task 5). Docs and ADR note (Task 7). The chooser review stays out of scope on purpose.
- Types: each type and each id is named once. Later tasks use the same names.
- Open risk: the audit in Task 2 step 3 decides whether `Text(_)` rows exist. The plan covers both results.
