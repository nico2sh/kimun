# The Wiki section of the desktop app: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A desktop user sets up and changes a wiki in Preferences, Wiki. The same user sets up a default wiki from the command palette.

**Architecture:** Core gets `wiki_configure`, which replaces the declaration and creates what is missing. A pure logic model holds the draft, the rules, and the effect note. The GUI draws the model in a new Preferences section that acts at once, outside the Save draft, as Indexing does. One GUI-only palette row runs `wiki_init`.

**Tech Stack:** Rust, `kimun_core` (`NoteVault`, `WikiDeclaration`), the `kimun_notes::logic` layer, GPUI with `gpui_kit`.

**Spec:** `design/specs/2026-11-28-gui-wiki-section-design.md`. Read it first. It says which calls are the author's.

**No commits:** The owner commits the work. Each task ends with green tests and a report, not a commit.

## Global Constraints

- Core owns all filesystem work. The logic layer and the GUI never write a file or make a folder.
- Paths use `VaultPath`. The folder fields follow the same normalization as `wiki init --sources/--wiki` (`./raw` becomes `/raw`).
- `.github/scripts/check-logic-layer.sh` stays green: nothing under `tui/src/logic` names `ratatui`, `crossterm`, `egui`, `eframe`, or `gpui`.
- Never hardcode the `.md` extension or the `/` separator in new code. Use the existing `VaultPath` functions.
- The app never prompts the user to set up a wiki. Nothing outside the Wiki section and the palette mentions the wiki.
- `wiki_configure` never moves, renames, or deletes a note or a folder.
- User-visible text follows the simple-english rules: short sentences, no contractions, and no modal verbs other than can, will, and must.
- All seven CI gates and `python3 .github/scripts/check-agent-guidance.py` pass at the end: `cargo fmt --all -- --check`, the boundary grep in `.github/workflows/check.yml`, `python3 .github/scripts/check-host-fs.py`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --workspace --profile bench`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, `cargo test --workspace`.

## Review Focus

Each line below gets a test in the task that owns the code.

1. The vault changes, or the window closes, while an apply runs. The result must not land on another vault. Task 5.
2. The user presses Apply twice. The second press does nothing while the first runs. Task 5.
3. A folder field holds `..`, a trailing slash, capital letters, or spaces. The result matches what the CLI writes, or the field shows the rule message. Task 3.
4. The required-properties text holds duplicates, extra commas, or nothing. The list is cleaned, and an empty list is allowed. Tasks 2 and 3.
5. The new sources folder is a path where a note exists. The apply fails, and the old declaration file is byte for byte unchanged. Task 2.

---

## File structure

- `core/src/wiki.rs`: `schema_template` builds its property block from the declaration.
- `core/src/vault_wiki.rs`: `wiki_configure`, and the private shared function that creates the layout.
- `core/src/vault_properties.rs`: the property-key rule becomes `pub(crate)`.
- `core/src/tests/wiki_configure.rs` (new, registered in `core/src/tests/mod.rs`): the core tests.
- `tui/src/logic/wiki_settings.rs` (new, registered in `tui/src/logic/mod.rs`): the model and the async operations.
- `gui/src/workspace/preferences/wiki.rs` (new): the section view and its actions.
- `gui/src/workspace/preferences.rs`: `Section::Wiki`.
- `gui/src/workspace/palette.rs`: the palette row.
- `gui/src/workspace/preferences_wiki_tests.rs` (new) and additions to `gui/src/workspace/palette_tests.rs`: the GUI tests.
- `docs/content/using-kimun/wiki.md`, `docs/content/using-kimun/desktop-app.md`, `adr/0069-...md`, `CONTEXT.md`: the documents.

---

### Task 1: The schema template reads the required properties

**Files:**
- Modify: `core/src/wiki.rs` (`schema_template`)
- Test: `core/src/tests/wiki_init.rs`

**Interfaces:**
- Consumes: `WikiDeclaration { required_properties: Vec<String>, .. }`.
- Produces: `pub fn schema_template(d: &WikiDeclaration) -> String`. The signature does not change.

- [ ] **Step 1: Write the failing tests** in `core/src/tests/wiki_init.rs`.
  - `schema_template_for_the_default_declaration_is_unchanged`: store the text that `schema_template(&WikiDeclaration::defaults())` gives now as a `const` in the test, then assert equality. Make the constant by running the current code first (before Step 3), so the test pins today's output byte for byte.
  - `schema_template_lists_a_custom_property_list`: a declaration with `required_properties = ["summary", "owner"]`. Assert four things. The "Page format" block has `owner:` in the example. It has a bullet for `` `owner` ``. It still has `summary`. It does not have `` `updated` `` as a required property. It still mentions `type` as optional.
  - `schema_template_lists_type_once_when_it_is_required`: `required_properties = ["type"]`. Assert that `` `type` `` has one bullet.
- [ ] **Step 2: Run** `cargo test -p kimun_core schema_template` and make sure that the two new tests fail and the pinned one passes.
- [ ] **Step 3: Implement.** Build the "Page format" frontmatter example and the bullet list from `d.required_properties` in order. The three default names keep their existing example line and bullet text. Any other name gets an example line, `name: <value>`. It also gets one bullet: "`name` is required on every page." After the required names, add `type` as a bullet that says it is optional, unless `type` is in the list. For the default list the output must stay byte for byte the same, so keep `type` last with its existing wording in that case.
- [ ] **Step 4: Run** `cargo test -p kimun_core wiki_init` and make sure that all tests pass.

### Task 2: `wiki_configure`

**Files:**
- Modify: `core/src/vault_wiki.rs`, `core/src/vault_properties.rs`
- Create: `core/src/tests/wiki_configure.rs`, and add `mod wiki_configure;` to `core/src/tests/mod.rs`

**Interfaces:**
- Consumes: `WikiDeclaration::validate`, `schema_template`, `log_template`, `NoteVault::create_directory`, `create_note`, `wiki_declaration::write_wiki_declaration`, `invalid(detail)`.
- Produces: `pub async fn wiki_configure(&self, declaration: WikiDeclaration) -> Result<WikiInitReport, VaultError>` on `NoteVault`. The private `async fn ensure_wiki_layout(&self, d: &WikiDeclaration, report: &mut WikiInitReport) -> Result<(), VaultError>` creates the two folders and the two notes. It pushes one entry for each, with the same labels as `wiki_init` (`folder /x`, `note /x`). `wiki_init` calls it too, so its behavior and its report stay the same.

- [ ] **Step 1: Write the failing tests** in `core/src/tests/wiki_configure.rs`. Use the helpers of `wiki_init.rs` as the pattern (`empty_vault`, `declaration_text`).
  - `configure_on_a_vault_with_no_declaration_writes_it_and_the_layout`.
  - `configure_a_new_sources_folder_keeps_the_old_folder_and_its_notes`: init, add a source note, configure with `/raw` as sources. Assert that the old note is still there and unchanged, `/raw` exists, the file names `/raw`, and `save_source` now writes into `/raw`.
  - `configure_moves_the_protection_to_the_new_sources_folder`: a note in the old folder can now be overwritten, and a note in the new folder is refused.
  - `configure_replaces_a_broken_declaration_file`: write garbage into `.kimun/wiki.toml`, then configure with defaults. Assert success.
  - `configure_rejects_an_invalid_declaration_and_keeps_the_file`: overlapping folders. Assert `InvalidWikiDeclaration` and the file text unchanged.
  - `configure_rejects_a_new_sources_path_that_holds_a_note`: create a note `/raw`, configure with sources `/raw`. Assert an error and the old file byte for byte unchanged. This is Review Focus 5.
  - `configure_makes_the_parent_of_a_log_outside_the_wiki_folder`: log `/meta/log.md`. Assert success, the note exists, and the report has exactly four entries.
  - `configure_cleans_the_property_list`: `["summary", " summary", "", "owner"]` gives `["summary", "owner"]` in the file. This is Review Focus 4.
  - `configure_accepts_an_empty_property_list`.
  - `configure_rejects_an_invalid_property_key`: pick a key that `set_property` rejects. Assert the error and the file unchanged.
  - `configure_reports_created_and_kept`: run it twice. The second report has only `kept`.
  - `configure_never_changes_an_existing_schema_note`.
- [ ] **Step 2: Run** `cargo test -p kimun_core wiki_configure` and make sure that the tests fail to compile or fail.
- [ ] **Step 3: Implement** as the spec says: run `validate()`, clean the property list, create the layout first, write `.kimun/wiki.toml` last, and never read the old file. Make the property-key rule that `set_property` uses (`Self::property_key`) `pub(crate)` and call it for each name. If `create_note` does not make a missing parent folder, make the parent in `ensure_wiki_layout` with `create_directory`, and add no report entry for it.
- [ ] **Step 4: Run** `cargo test -p kimun_core wiki` and make sure that every wiki test passes, including the old `wiki_init` tests.

### Task 3: The logic model

**Files:**
- Create: `tui/src/logic/wiki_settings.rs`, and add `pub mod wiki_settings;` to `tui/src/logic/mod.rs`

**Interfaces:**
- Consumes: `kimun_core::WikiDeclaration` (`defaults`, `with_folders`, `validate`, `sources_path`, `wiki_path`, `log_path`, `schema_path`).
- Produces, all pure and synchronous:
  - `pub enum WikiState { NoVault, NotAWiki, Wiki(WikiDeclaration), Broken(String) }`
  - `pub struct WikiDraft`. It has five `String` fields: `sources`, `wiki`, `log`, `schema`, and `properties`. It also has a flag. The flag records that the user edited `log` or `schema`.
  - `pub struct WikiSettings { state: WikiState, draft: WikiDraft }` with:
    - `pub fn new(state: WikiState) -> Self`: the draft starts from the saved declaration, or from `WikiDeclaration::defaults()` for `NotAWiki` and `Broken`.
    - `pub fn set_sources(&mut self, text: &str)`, `set_wiki`, `set_log`, `set_schema`, and `set_properties`. The call `set_wiki` moves `log` and `schema` to `<wiki>/log.md` and `<wiki>/schema.md`, unless the user edited them.
    - `pub fn declaration(&self) -> Result<WikiDeclaration, String>`: the draft as a declaration, or the first message from `validate()`.
    - `pub fn error(&self) -> Option<String>`
    - `pub fn can_apply(&self) -> bool`: true if the vault is open and there is no error. A draft equal to the saved declaration is allowed. This is the repair apply.
    - `pub fn button_label(&self) -> &'static str`: `"Set up wiki"` for `NotAWiki` and `Broken`, `"Apply"` for `Wiki`.
    - `pub fn effect_note(&self, schema_exists: bool) -> Vec<String>`: the lines from the spec, in order.
    - `pub fn state_line(&self) -> String`: `"This vault is not a wiki."`, `"This vault is a wiki."`, or the broken message.

- [ ] **Step 1: Write the failing tests** in the same file (`#[cfg(test)] mod tests`, the project's pattern for logic).
  - `a_vault_that_is_not_a_wiki_starts_from_the_defaults`.
  - `a_wiki_starts_from_its_declaration`.
  - `a_broken_declaration_starts_from_the_defaults_and_shows_its_message`.
  - `the_log_and_schema_follow_the_wiki_folder_until_edited`: set the wiki folder to `notes/wiki`, assert `/notes/wiki/log.md`. Then edit the log, set the wiki folder again, assert the log stays.
  - `folder_fields_are_normalized_like_the_cli`: `./raw`, `raw/`, and `/Raw/` give the same declaration that `WikiDeclaration::with_folders` gives. This is Review Focus 3.
  - `overlapping_folders_give_the_validate_message`: the `error()` text equals the `validate()` text.
  - `the_property_text_is_split_on_commas_and_spaces_and_cleaned`: `"summary, owner  owner,,"` gives `["summary", "owner"]`. This is Review Focus 4.
  - `an_empty_property_text_is_an_empty_list`.
  - `apply_is_not_possible_without_a_vault_or_with_an_error`.
  - `apply_is_possible_when_the_draft_equals_the_saved_declaration`.
  - `the_button_label_follows_the_state`.
  - `the_effect_note_names_the_protection_change_when_sources_move`: assert the exact sentence from the spec with the real folder names.
  - `the_effect_note_says_old_notes_stay_when_the_wiki_folder_changes`.
  - `the_effect_note_adds_the_schema_line_only_when_the_schema_exists_and_something_changed`.
  - `the_effect_note_is_empty_when_nothing_changed`.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib wiki_settings` and make sure that the tests fail.
- [ ] **Step 3: Implement** the types above. Reuse `WikiDeclaration::with_folders` for the normalization. Do not add any new path code.
- [ ] **Step 4: Run** the same command and `bash .github/scripts/check-logic-layer.sh`. Both must pass.

### Task 4: The async operations

**Files:**
- Modify: `tui/src/logic/wiki_settings.rs`, and make `vault_config` in `tui/src/logic/preferences.rs` `pub(crate)` so that the operations open a vault the way `fast_reindex` does.

**Interfaces:**
- Consumes: `preferences::reindex_target(&AppSettings) -> Option<(SystemPath, Option<IndexFile>)>`, `NoteVault::{wiki_declaration, wiki_configure, wiki_init}`, `WikiInitReport`.
- Produces:
  - `pub async fn load(workspace: SystemPath, cache: Option<IndexFile>) -> WikiState`: opens a vault, reads the declaration, and maps `Ok(None)`, `Ok(Some)`, and `Err` to `NotAWiki`, `Wiki`, and `Broken(user message)`.
  - `pub async fn apply(workspace: SystemPath, cache: Option<IndexFile>, declaration: WikiDeclaration) -> Result<WikiInitReport, String>`: runs `wiki_configure`.
  - `pub async fn setup_defaults(workspace: SystemPath, cache: Option<IndexFile>) -> Result<PaletteOutcome, String>` and `pub enum PaletteOutcome { Created(Vec<String>), AlreadyAWiki, BrokenDeclaration(String) }`: runs `wiki_init` with the default options, and maps the report: any entry with `created = true` gives `Created` with those labels, an all-kept report gives `AlreadyAWiki`, and an `InvalidWikiDeclaration` error gives `BrokenDeclaration`.
  - `pub fn report_lines(report: &WikiInitReport) -> Vec<String>`: `Created folder /raw.` and `Kept note /wiki/log.md.`

- [ ] **Step 1: Write the failing tests** with a real vault in a temp folder (pattern: the tests of `fast_reindex` in `tui/src/logic/preferences/tests.rs`).
  - `load_maps_the_three_states`, `apply_creates_the_layout_and_reports_it`, `apply_with_a_note_in_the_way_fails_and_keeps_the_file`, `setup_defaults_creates_a_wiki`, `setup_defaults_on_a_wiki_is_already_a_wiki`, `setup_defaults_on_a_broken_declaration_reports_it_and_changes_nothing`, `setup_defaults_after_the_wiki_folder_was_deleted_reports_created`, `report_lines_use_created_and_kept`.
- [ ] **Step 2: Run** and make sure that the tests fail.
- [ ] **Step 3: Implement** the four items. Open the vault with `vault_config(workspace, cache)`, call the core method, and close the vault as `fast_reindex` does.
- [ ] **Step 4: Run** `cargo test -p kimun-notes --lib wiki_settings` and the logic-layer check.

### Task 5: The Wiki section

**Files:**
- Create: `gui/src/workspace/preferences/wiki.rs`, `gui/src/workspace/preferences_wiki_tests.rs`
- Modify: `gui/src/workspace/preferences.rs`. Add `Section::Wiki` after `Section::Indexing`. Make `Section::ALL` an array of ten. Give it the title `"Wiki"` and the slug `"wiki"`. Add it to the match in the render function. Add a `wiki: WikiPane` field to `PreferencesView`, as `ws` and `index` hold the state of the other sections.
- Modify: every test that counts or indexes the sections.
- Modify: `gui/src/workspace.rs` (`mod preferences_wiki_tests;` next to `mod preferences_workspaces_tests;`).

**Interfaces:**
- Consumes: Task 3 and Task 4 items, `prefs::reindex_target`, the `blocking` and `cx.spawn_in` pattern of `run_reindex` in `gui/src/workspace/preferences/workspaces.rs`, `Notice`, `button_row`, `note`, `para`, `Input`.
- Produces: `impl PreferencesView { pub(crate) fn render_wiki(&self, cx: &mut Context<Self>) -> AnyElement; pub(crate) fn wiki_apply(&mut self, window: &mut Window, cx: &mut Context<Self>) }`, and `pub(crate) struct WikiPane` with the `WikiSettings`, the running marker, and the last result lines. It also produces the element ids `WIKI_APPLY_ID`, `WIKI_SOURCES_ID`, `WIKI_WIKI_ID`, `WIKI_LOG_ID`, `WIKI_SCHEMA_ID`, `WIKI_PROPERTIES_ID`.

- [ ] **Step 1: Write the failing tests** in `preferences_wiki_tests.rs`. Follow `preferences_workspaces_tests.rs` for the harness.
  - `the_section_list_has_ten_sections_and_wiki_follows_indexing`.
  - `a_vault_that_is_not_a_wiki_shows_the_state_line_the_defaults_and_set_up_wiki`.
  - `a_wiki_shows_its_declaration_and_apply`.
  - `a_broken_declaration_shows_its_message_and_the_defaults`.
  - `apply_creates_the_folders_and_shows_the_result_lines`.
  - `a_failed_apply_shows_the_error_and_changes_nothing`.
  - `without_a_vault_the_fields_and_the_button_are_disabled`.
  - `a_second_press_while_an_apply_runs_does_nothing`. This is Review Focus 2.
  - `a_result_that_arrives_after_the_vault_changed_is_dropped`. This is Review Focus 1.
  - `the_section_reads_again_after_an_apply`.
  - `changing_the_sources_folder_shows_the_protection_note_before_the_apply`.
  - `tab_visits_the_five_fields_then_the_button_and_enter_applies`: follow `preferences_keyboard_tests.rs`.
- [ ] **Step 2: Run** `cargo test -p kimun-gui wiki` and make sure that the tests fail.
- [ ] **Step 3: Implement.** On open, vault change, and after each apply, spawn `wiki_settings::load` and put the state into the view. The `WikiPane` holds them. A result carries the workspace path it ran on, and the view drops it when the current workspace differs. The layout is the one in the spec: state line, five labeled fields, effect note, button, result lines. Use the labels "Sources folder", "Wiki folder", "Log note", "Schema note", and "Required properties".
- [ ] **Step 4: Run** `cargo test -p kimun-gui` and make sure that the whole GUI suite passes, including the changed section counts.

### Task 6: The palette row

**Files:**
- Modify: `gui/src/workspace/palette.rs`, `gui/src/workspace/palette_tests.rs`

**Interfaces:**
- Consumes: `wiki_settings::setup_defaults`, `PaletteOutcome`, `Workspace::flash`, `NO_WORKSPACE`.
- Produces: `PaletteRun::WikiSetup`, and the row label `"Set up wiki"`.

- [ ] **Step 1: Write the failing tests** in `palette_tests.rs`.
  - `the_palette_has_a_set_up_wiki_row`, `the_row_is_blocked_without_a_vault_with_the_no_workspace_reason`, `the_row_creates_a_wiki_and_flashes_what_it_created`, `the_row_on_a_wiki_flashes_already_a_wiki`, `the_row_on_a_broken_declaration_flashes_the_fix_message_and_changes_nothing`.
- [ ] **Step 2: Run** `cargo test -p kimun-gui palette` and make sure that the new tests fail.
- [ ] **Step 3: Implement.** Add the row to the GUI-only rows, add its block rule (`NO_WORKSPACE` when no vault is open), and run it in the `PaletteRun` match: spawn `setup_defaults` off the UI thread, then flash. The three messages are the ones in the spec.
- [ ] **Step 4: Run** `cargo test -p kimun-gui` and make sure that everything passes.

### Task 7: Documents and the full gates

**Files:**
- Modify: `docs/content/using-kimun/wiki.md`, `docs/content/using-kimun/desktop-app.md`, `CONTEXT.md`
- Create: `design/adr/0069-wiki-configure-replaces-the-declaration-and-moves-nothing.md`

- [ ] **Step 1:** Add the section "In the desktop app" to `wiki.md`. It names Preferences, Wiki, the five fields, the button, the effect note, and the palette row "Set up wiki". Add one line to `desktop-app.md`.
- [ ] **Step 2:** Write ADR 0069 in the format of ADR 0068. It records that `wiki_configure` replaces the declaration, creates what is missing, and moves nothing, that item 15 of ADR 0068 is built, and that new folder roles are open.
- [ ] **Step 3:** If the glossary has a place for GUI screens, add one line for the Wiki section.
- [ ] **Step 4:** Build the docs with `cd docs && zola build --force --output-dir <scratch>`. Make sure that it succeeds.
- [ ] **Step 5:** Run all seven CI gates and the agent guidance check from Global Constraints. Make sure that every one passes.
- [ ] **Step 6:** Report the files changed and the gates. State that the section was tested headless only and that a hand check in a real window is open.
