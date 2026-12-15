# The Workspace registry is a core value: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: core owns the list of workspaces and the current-workspace pointer as a plain value with one set of rules. Kimün writes each change to that list at once. Then the TUI and the GUI stop losing each other's workspace changes.

Architecture: core gets `WorkspaceRegistry` in `kimun_core::workspace`. It holds the entries and the pointer, enforces the name and pointer rules, and does no input or output. Kimün's `WorkspaceConfig` wraps it and keeps the `config.toml` layout. One helper in `tui/src/settings/mod.rs` reads the file again, applies one registry change and writes the file. The CLI, the TUI, the GUI and onboarding make every registry change through that helper.

Tech stack: Rust 2021 workspace (`core`, `tui`, `gui`), serde, toml, uuid.

Spec: `design/adr/0090-the-workspace-registry-is-a-core-value.md`. Read it with this plan. The terms Workspace, Workspace registry, Index file, History file and Session file are in `CONTEXT.md`.

## Global constraints

- Core does no file or format work for the registry. `core/src/workspace/registry.rs` has no `std::fs`, `tokio::fs`, `toml` or `serde_json` call.
- The layout of `config.toml` does not change. A file written by 0.26 loads, keeps every workspace and its file key, and opens the same Index file with no reindex.
- Core gets no new dependency. The new file key uses `uuid`, which core already has.
- Every name rule is in core. After Task 2, no frontend trims a workspace name, makes it lowercase or tests it against a rule.
- The CLI keeps its message text. The existing tests in `tui/tests/workspace_commands_test.rs` and `tui/tests/cli_phase2_integration_test.rs` pass with no change to their asserted strings.
- The owner commits. Each task ends at a commit point: stop there, report the result, and give the suggested message.
- Run tests as `rtk proxy cargo test …` and clippy as `rtk proxy cargo clippy …`, and read the summary line. TUI tests run with `-p kimun-notes --lib` and `--tests`. GUI tests run with `-p kimun-gui --bin kimun-gui`.

## Review focus

1. Two copies of the settings change the registry one after the other: the second change keeps the first. Task 2 pins this with `two_copies_keep_each_others_workspaces`.
2. A whole-settings save from a copy that loaded before a registry change keeps that change on disk. Task 3 pins this with `save_keeps_the_registry_on_disk`.
3. A `config.toml` with a current pointer that names a missing workspace loads with the pointer repaired, as before. Task 1 pins the rule with `repair_moves_a_dangling_pointer_to_the_first_name`. Task 2 keeps the existing migration test green.
4. In TUI Preferences, the user removes a workspace and then presses Discard: the workspace stays removed and its Index file stays deleted. Task 3 pins this with `discard_keeps_a_removed_workspace_removed`.
5. A rename to a name that is in use is refused on every path, including `WorkspaceRegistry::rename` called directly. Task 1 pins this with `rename_refuses_a_name_in_use`.

---

### Task 1: `WorkspaceRegistry` in core

Files:
- Move: `core/src/workspace.rs` to `core/src/workspace/mod.rs` (no content change except the new `mod registry; pub use registry::{WorkspaceRegistry, RegistryError};`)
- Create: `core/src/workspace/registry.rs`
- Test: `core/src/tests/workspace_registry.rs` (new, add to `core/src/tests/mod.rs`)
- Modify: `core/README.md` (one short section after "Opening a Workspace")

Interfaces:
- Produces, in `kimun_core::workspace`:

```rust
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceRegistry {
    #[serde(default)] current: String,                          // "" = none
    #[serde(default)] workspaces: BTreeMap<String, WorkspaceEntry>,
}
impl WorkspaceRegistry {
    /// `const`, so kimün can keep a `static` empty registry.
    pub const fn new() -> Self;
    /// For an app that stores the two parts in its own layout. No rule runs:
    /// call `repair_current` after it.
    pub fn from_parts(current: String, workspaces: BTreeMap<String, WorkspaceEntry>) -> Self;
    /// The stored pointer as written, "" when unset. For writing it back.
    pub fn current_name_raw(&self) -> &str;
    /// The current name, `None` when unset or when it names no entry.
    pub fn current_name(&self) -> Option<&str>;
    pub fn current(&self) -> Option<(&str, &WorkspaceEntry)>;
    pub fn get(&self, name: &str) -> Option<&WorkspaceEntry>;
    pub fn contains(&self, name: &str) -> bool;
    /// In name order.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &WorkspaceEntry)>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    /// Trim, lowercase, refuse empty, `validate_filename`. Does not check use.
    pub fn normalize_name(raw: &str) -> Result<String, RegistryError>;
    /// Normalize and refuse a name in use. For a form that checks a name
    /// before its folder is chosen.
    pub fn check_new_name(&self, raw: &str) -> Result<String, RegistryError>;
    /// Returns the stored name. The first entry becomes current. A dangling
    /// or empty pointer also moves to the new entry, as today.
    pub fn add(&mut self, raw_name: &str, path: PathBuf) -> Result<String, RegistryError>;
    /// Returns the stored new name. A new name equal to `old` after
    /// normalizing is `Ok(old)` and changes nothing. Pins the file key.
    /// Moves the pointer when `old` is current.
    pub fn rename(&mut self, old: &str, raw_new: &str) -> Result<String, RegistryError>;
    /// Refuses the current workspace. Returns the removed entry.
    pub fn remove(&mut self, name: &str) -> Result<WorkspaceEntry, RegistryError>;
    pub fn switch(&mut self, name: &str) -> Result<(), RegistryError>;
    /// `Ok(true)` when the effective path changed. Clears `resolved_path`.
    pub fn set_path(&mut self, name: &str, path: PathBuf) -> Result<bool, RegistryError>;
    /// A dangling pointer moves to the first name, or to "" with no
    /// entries. An empty pointer stays empty. `true` when it changed.
    pub fn repair_current(&mut self) -> bool;
    /// `WorkspaceEntry::resolve_against` on every entry.
    pub fn resolve_against(&mut self, base: &SystemPath);
    /// The current entry resolved. `None` without a current workspace.
    pub fn current_workspace(&self) -> Option<Result<Workspace, VaultError>>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistryError {
    #[error("Workspace name is empty.")]
    EmptyName,
    #[error("Workspace {error}")]
    InvalidName { name: String, error: InvalidFilenameError },
    #[error("Workspace '{name}' already exists.")]
    Duplicate { name: String },
    #[error("Workspace '{name}' does not exist.")]
    NotFound { name: String },
    #[error("Workspace '{name}' is the current workspace.")]
    IsCurrent { name: String },
}
```

- If `InvalidFilenameError` does not implement `PartialEq` and `Eq`, derive them on it. If core does not use `thiserror`, write `Display` by hand with the same text.
- Lookups (`get`, `rename`'s `old`, `remove`, `switch`, `set_path`) match the stored name exactly. Only new names are normalized.
- The file key: the first twelve characters of `Uuid::new_v4().simple()`. Draw again while another entry's `file_key_or(name)` equals it. Move the doc comment of the TUI's `fresh_file_key` to this function, rewritten for a random key: it keeps the part about why the key is not the name.

- [ ] Step 1: Write the failing tests in `core/src/tests/workspace_registry.rs`. Each test builds a registry with `add` on absolute temp paths.

```rust
#[test] fn add_normalizes_the_name()            // add("  Work ") -> Ok("work"); get("work").is_some()
#[test] fn add_refuses_an_empty_name()          // add("   ") -> Err(EmptyName)
#[test] fn add_refuses_an_invalid_name()        // add("bad/name"), add("con") -> Err(InvalidName{..})
#[test] fn add_refuses_a_name_in_use()          // add("work") twice; second add("WORK") -> Err(Duplicate{name:"work"})
#[test] fn the_first_workspace_becomes_current()// add("a"); add("b"); current_name() == Some("a")
#[test] fn a_new_workspace_gets_a_twelve_hex_key() // key.len()==12, all ascii hexdigit, != name
#[test] fn workspaces_never_share_a_file_key()  // 50 adds; all file_key_or distinct
#[test] fn rename_keeps_the_file_key()          // key before == key after rename
#[test] fn rename_pins_a_legacy_name_key()      // from_parts with file_key None under "old"; rename -> file_key == Some("old")
#[test] fn rename_moves_the_current_pointer()
#[test] fn rename_refuses_a_name_in_use()       // add a, b; rename("a","B") -> Err(Duplicate{name:"b"}); both entries unchanged
#[test] fn rename_to_the_same_name_changes_nothing() // rename("a"," A ") -> Ok("a"); registry == before
#[test] fn rename_of_a_missing_name_is_not_found()
#[test] fn remove_refuses_the_current_workspace()// Err(IsCurrent{name:"a"}); still present
#[test] fn remove_returns_the_entry()           // remove("b") -> Ok(entry) with entry.file_key == key of b; !contains("b")
#[test] fn switch_refuses_a_missing_name()      // Err(NotFound); pointer unchanged
#[test] fn set_path_reports_a_move()            // same path -> Ok(false); new path -> Ok(true), resolved_path None
#[test] fn repair_moves_a_dangling_pointer_to_the_first_name() // from_parts("gone", {b, a}) -> repair true, current "a"
#[test] fn repair_clears_a_pointer_with_no_entries()          // from_parts("gone", {}) -> current_name_raw() == ""
#[test] fn repair_keeps_an_empty_pointer_empty()
#[test] fn current_is_none_when_empty()
```

- [ ] Step 2: Run `rtk proxy cargo test -p kimun_core workspace_registry`. Expected: the build fails because `WorkspaceRegistry` does not exist.
- [ ] Step 3: Implement `core/src/workspace/registry.rs` with the interface above. Document the type with the first three sentences of the CONTEXT.md entry for Workspace registry.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun_core workspace_registry`. Expected: every test passes.
- [ ] Step 5: Add a README section of at most eight lines: an app keeps the registry in its own store, uses the operations, and opens `registry.current_workspace()`. The example must compile as a doctest or be marked `ignore` with a reason.
- [ ] Step 6: Run `rtk proxy cargo test -p kimun_core`, `rtk proxy cargo clippy -p kimun_core --all-targets -- -D warnings` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p kimun_core`. Expected: all pass, no warnings.
- [ ] Step 7: Commit point. Suggested message:

```
feat(core): WorkspaceRegistry holds the workspaces and the current one

A plain value with one set of rules for names, file keys and the current
pointer. Core never stores it: each app keeps it where it wants.
```

### Task 2: kimün stores the registry and changes it through one helper

Files:
- Modify: `tui/src/settings/workspace_config.rs` (whole file)
- Modify: `tui/src/settings/mod.rs`. The changed items are `update_check`, `mouse`, `set_workspace_path`, `clear_workspace` and `current_workspace`. Also `resolve_workspace_path`, `workspace_artifacts`, `resolve_paths`, and the test helper `add_workspace` near line 1270. The new helper goes next to `save_to_disk`.
- Modify: `tui/src/settings/config_migration.rs:28-41`
- Modify: `tui/src/logic/preferences.rs:1121-1395` (`WorkspaceError`, name helpers, the four operations, `WorkspaceEdit`, `EditOutcome`, `workspace_exists`)
- Modify: `tui/src/cli/commands/workspace.rs` (init, use, rename, remove)
- Modify: `tui/src/app/mod.rs:722-731` (`WorkspaceSwitched`)
- Modify: `tui/src/logic/onboarding.rs:500-520` and `:745-760`, `tui/src/app_screen/onboarding.rs:1060-1070`
- Modify: `gui/src/workspace/reopen.rs` (`apply_switch`, new `write_registry`), `gui/src/workspace/preferences/workspaces.rs` (`commit_edit`, `edit_written`, the move job's write), `gui/src/workspace/onboarding.rs`
- Modify: every read site the compiler names (about 25 files, listed by `rg '\.workspaces\b|global\.current_workspace|\.workspace_config\b'`), tests included
- Test: `tui/src/settings/mod.rs` test module, `tui/src/settings/workspace_config.rs` test module

Interfaces:
- Consumes: `WorkspaceRegistry` and `RegistryError` from Task 1.
- Produces, in `kimun_notes::settings::workspace_config`:

```rust
/// Kimün's `[global]` and `[workspaces.*]` tables. Same layout as before:
/// (de)serialized through a private on-disk struct with `global` and
/// `workspaces`, via `#[serde(from = "...", into = "...")]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceConfig {
    pub registry: WorkspaceRegistry,
    pub update_check: bool,  // [global].update_check, default true
    pub mouse: bool,         // [global].mouse, default true
}
impl WorkspaceConfig { pub fn new_empty() -> Self; }
```

- Removed from `workspace_config.rs`: `GlobalConfig` as a public type, `WorkspaceConfigError`, `add_workspace`, `rename_workspace`, `fresh_file_key`, `file_keys_in_use`, `get_current_workspace`, `get_workspace`. Their tests move to Task 1 or go, except the TOML tests (`server_key_tests` and any layout test), which stay.
- Produces, in `kimun_notes::settings`:

```rust
#[derive(Debug)]
pub enum RegistryUpdateError { Registry(RegistryError), Settings(SettingsError) }
// Display: Registry passes its text through; Settings says
// "Couldn't save the workspaces: {e}".

/// Reads the configuration at `path` again (as `update_gui_at` does: migrated, a
/// parse error returned, never renamed to `.corrupt`; a missing file starts
/// from the defaults), applies `change` to its registry, and writes it with
/// `write_to_disk`. A `change` that fails writes nothing. Returns the
/// change's value and the registry as written, with paths resolved.
pub fn update_registry_at<T>(
    path: PathBuf,
    change: impl FnOnce(&mut WorkspaceRegistry) -> Result<T, RegistryError>,
) -> Result<(T, WorkspaceRegistry), RegistryUpdateError>;

impl AppSettings {
    /// `update_registry_at` on this copy's config file, then `take_registry`.
    /// Sets `needs_indexing` when the current workspace has the same name
    /// before and after, and its effective path changed.
    pub fn update_registry<T>(&mut self, change: impl FnOnce(&mut WorkspaceRegistry)
        -> Result<T, RegistryError>) -> Result<T, RegistryUpdateError>;
    /// Replaces this copy's registry. Creates the workspace configuration (with
    /// `config_version = CURRENT_CONFIG_VERSION`) when there is none.
    pub fn take_registry(&mut self, registry: WorkspaceRegistry);
    /// The registry, or an empty one without a workspace configuration.
    pub fn registry(&self) -> &WorkspaceRegistry;   // a `static` empty one without a config
    /// Index and History files of a removed entry, from its file key.
    pub fn artifacts_of(&self, name: &str, entry: &WorkspaceEntry) -> (IndexFile, HistoryFile);
}
```

- Removed from `AppSettings`: `clear_workspace` and `set_workspace_path`. `current_workspace`, `current_workspace_name` and `resolve_workspace_path` keep their signatures and read the registry.
- Produces, in `kimun_notes::logic::preferences`:

```rust
pub enum WorkspaceError { Registry(RegistryError), Write(String) }  // Display passes through
impl From<RegistryUpdateError> for WorkspaceError;
pub enum WorkspaceEdit { Add{name,path}, Rename{old,new}, Delete{name}, SetPath{name,path} } // unchanged
pub struct EditOutcome {
    pub changed: bool, pub current: bool, pub moved: bool,
    pub name: Option<String>,
    pub removed: Option<(String, WorkspaceEntry)>,   // replaces `artifacts`
}
impl WorkspaceEdit {
    /// The edit on a registry: pure, the rules are core's.
    pub fn apply(&self, r: &mut WorkspaceRegistry) -> Result<EditOutcome, RegistryError>;
}
```

- `check_new_workspace_name(s, raw)` stays as a thin call to `registry().check_new_name(raw)`.
- In `logic/preferences.rs`, four free functions become thin calls to `WorkspaceEdit::apply` on the in-memory registry of `&mut AppSettings`. They are `add_workspace`, `rename_workspace`, `take_workspace_for_delete` and `set_workspace_path`. This keeps the staged behavior of TUI Preferences until Task 3. `remove_workspace_artifacts` stays.
- Produces, in `gui/src/workspace/reopen.rs`: `pub(super) fn write_registry<T: Send + 'static>(settings: SharedSettings, change: impl FnOnce(&mut WorkspaceRegistry) -> Result<T, RegistryError> + Send + 'static) -> impl Future<Output = Result<Result<T, RegistryError>, String>>`. It holds `SETTINGS_WRITE` and calls `update_registry_at` on the path of the configuration file. On success, it calls `take_registry` on the shared settings.

The callers that write go through the helper in this task:
- CLI `init`, `use`, `rename`, `remove`: `settings.update_registry(...)`. Each command maps `RegistryError` to its present message text. `remove` deletes the files with `delete_artifacts(&settings.artifacts_of(&name, &entry))` only after the update returned `Ok`.
- `AppMessage::WorkspaceSwitched` and the GUI `apply_switch`: `switch(name)` through the helper. A failure is logged with `tracing::warn!`, and the app opens the vault that is current on disk.
- Onboarding, TUI and GUI: the first `add` through the helper.
- GUI Preferences `commit_edit`: `write_registry(settings, move |r| edit.apply(r))`. `edit_written` takes the outcome, computes artifacts from `removed` with `artifacts_of`, and removes them as before. The move job writes its `SetPath` the same way after its index pass.

- [ ] Step 1: Write the failing tests in `tui/src/settings/mod.rs`'s test module.

```rust
#[test]
fn a_026_config_keeps_its_workspaces_and_keys() {
    // write a 0.26 TOML: [global] current_workspace="work", update_check=false,
    // mouse=false; [workspaces.work] path, created, file_key="a1b2c3d4e5f6";
    // [workspaces.legacy] path, created, no file_key; plus [gui] and [key_bindings]
    let s = AppSettings::load_from_file(path).unwrap();
    assert_eq!(s.registry().current_name(), Some("work"));
    assert_eq!(s.registry().get("work").unwrap().file_key.as_deref(), Some("a1b2c3d4e5f6"));
    assert_eq!(s.registry().get("legacy").unwrap().file_key, None);
    assert!(!s.update_check() && !s.mouse());
    // save and re-read: the [global] and [workspaces.*] tables are equal as toml::Value
}

#[test]
fn two_copies_keep_each_others_workspaces() {
    // load a and b from the same file
    a.update_registry(|r| r.add("one", dir1)).unwrap();
    b.update_registry(|r| r.add("two", dir2)).unwrap();
    let disk = AppSettings::load_from_file(path).unwrap();
    assert!(disk.registry().contains("one") && disk.registry().contains("two"));
    assert!(b.registry().contains("one"));       // b took the written registry
}

#[test]
fn a_refused_change_writes_nothing() {
    // file bytes before == after s.update_registry(|r| r.switch("nope")) -> Err(Registry(NotFound))
}

#[test]
fn an_unparsable_config_is_not_replaced() {
    // garbage file; update_registry -> Err(Settings(_)); bytes unchanged; no .corrupt file
}
```

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib settings::`. Expected: the build fails because `update_registry` does not exist.
- [ ] Step 3: Rewrite `WorkspaceConfig` on the registry, with the private on-disk struct. Replace the migration's repair with `registry.repair_current()`, keeping its `tracing::warn!` text. Add `update_registry_at`, `update_registry`, `take_registry`, `registry` and `artifacts_of`. Delete `clear_workspace` and its two tests.
- [ ] Step 4: Run the Step 1 tests. Expected: they pass.
- [ ] Step 5: Move `logic/preferences.rs` onto the registry as the Interfaces block says. Move each writing caller listed above onto the helper. Fix every read site the compiler names. In tests, a direct `wc.global.current_workspace = …` becomes `switch`, and a dangling pointer is built with `WorkspaceRegistry::from_parts`.
- [ ] Step 6: Make sure that no name rule is left in a frontend: `rtk proxy rg -n 'to_lowercase|validate_filename' tui/src/cli/commands/workspace.rs tui/src/logic/preferences.rs tui/src/logic/onboarding.rs gui/src/workspace` finds no workspace-name use.
- [ ] Step 7: Run `rtk proxy cargo test --workspace`. Expected: every suite passes, and the CLI tests pass with their strings unchanged.
- [ ] Step 8: Run `rtk proxy cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, and `python3 .github/scripts/check-host-fs.py`. Expected: no warnings and no findings.
- [ ] Step 9: Commit point. Suggested message:

```
refactor(tui): keep the core WorkspaceRegistry and change it in one place

config.toml keeps its layout. Every registry change reads the file
again, applies one change and writes it, so the TUI, the GUI and the CLI
no longer lose each other's workspaces.
```

### Task 3: TUI Preferences applies workspace changes at once

Files:
- Modify: `tui/src/app_screen/preferences.rs` (`confirm_file_browser`, the `Creating`, `Renaming` and `ConfirmDelete` branches near lines 870-945, the Save flow near 250-278, Discard near 700-715)
- Modify: `tui/src/logic/preferences.rs` (delete `save_plan`, `SavePlan`, and the four staged free functions)
- Modify: `tui/src/settings/mod.rs` (`save_to_disk`, `save_to_disk_if_parsable_with_gui`)
- Modify: `gui/src/workspace/preferences.rs:1055-1080` (the Save branch that reindexes)
- Test: `tui/src/app_screen/preferences.rs` test module, `tui/src/settings/mod.rs` test module

Interfaces:
- Consumes: `AppSettings::update_registry`, `artifacts_of`, `WorkspaceEdit::apply` and `EditOutcome` from Task 2.
- Produces: no new public names. `save_to_disk` and `save_to_disk_if_parsable_with_gui` take the registry from the file on disk, as they take `[gui]`: when the file exists and parses, its registry replaces this copy's in what is written, and the in-memory copy also takes it. A missing or unparsable file keeps this copy's registry. The load path that writes a migration right after it read the file calls `write_to_disk`, so the pointer repair is saved.

Behavior in TUI Preferences after this task:
- Add, rename and delete call `settings.update_registry(|r| edit.apply(r))` at once. On `Ok`, the section refreshes, and `initial_settings` takes the same registry (`take_registry`), so Save and Discard see no workspace change. On `Err`, the section shows the message and nothing changes.
- Delete removes the Index, History and Session files after the update returned `Ok`, with `remove_workspace_artifacts`.
- Set path on a workspace that is not current: the same as add.
- Set path on the current workspace follows the GUI's `run_move`. Apply the edit to a copy, and take `reindex_target` from the copy. Run `spawn_recreate_index` on that target. If the outcome is `Done`, write the edit with `update_registry`. On `Failed`, nothing is written and the section shows the error. After the write, the app reopens the vault, the same way as after a Save today.
- Save writes only the non-registry preferences. `pending_save_after_index` serves only the move flow. If the move flow does not need it, remove it.

- [ ] Step 1: Write the failing tests.

```rust
// tui/src/app_screen/preferences.rs tests
#[tokio::test] async fn a_new_workspace_is_on_disk_before_save()
    // add through the section; AppSettings::load_from_file(config).registry().contains("new")
#[tokio::test] async fn discard_keeps_a_removed_workspace_removed()
    // remove "other" (its Index file exists), press Discard;
    // in-memory and on-disk registries lack "other"; Index file absent
#[tokio::test] async fn a_rename_refused_for_a_name_in_use_shows_the_error()
    // section error == "Workspace 'b' already exists."
#[tokio::test] async fn moving_the_current_workspace_writes_only_after_indexing()
    // set path on current; before the VaultIndexed(Done) message the disk path is the old one;
    // after it, the disk path is the new one
#[tokio::test] async fn a_failed_index_pass_leaves_the_path_unchanged()

// tui/src/settings/mod.rs tests
#[test] fn save_keeps_the_registry_on_disk()
    // load a and b; a.update_registry(add "one"); b.theme = …; b.save_to_disk();
    // disk has "one" and b's theme; b.registry().contains("one")
#[test] fn a_migration_write_keeps_the_repaired_pointer()
    // file with current_workspace = "gone" and one entry "a"; load_from_disk path;
    // re-read file: current_workspace == "a"
```

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib preferences` and `settings::`. Expected: the new tests fail.
- [ ] Step 3: Change `save_to_disk` and `save_to_disk_if_parsable_with_gui` as the Interfaces block says. Make the load path's migration write call `write_to_disk`.
- [ ] Step 4: Change TUI Preferences as the behavior list says. Delete `save_plan`, `SavePlan` and the staged free functions. Remove the GUI Save branch that reindexed for a moved vault: the GUI's own move job already does this.
- [ ] Step 5: Run `rtk proxy cargo test --workspace`. Expected: every suite passes. A GUI test that fails once is a known flake: run it again before you debug it.
- [ ] Step 6: Run the lint gates: `cargo fmt --check`, `rtk proxy cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, and the scripts in `.github/scripts/` that `check.yml` runs (module boundary, host fs, logic layer, design records, agent guidance). Expected: all pass.
- [ ] Step 7: Commit point. Suggested message:

```
feat(tui): Preferences applies workspace changes at once

Add, rename, delete and a new folder are written as they are made, as in
the desktop app. Discard no longer brings back a removed workspace whose
index is already deleted. A save of the other preferences keeps the
workspaces on disk.
```

## Hand checks for the owner

1. Run the TUI and the GUI side by side. Add a workspace in each. Close both, then open either: both workspaces are there.
2. In TUI Preferences, delete a workspace and press Discard. The workspace stays deleted.
3. In TUI Preferences, point the current workspace at another folder. The index pass runs at once, and the editor then shows the new folder's notes.
4. Add workspaces `a` and `b`. Then run `kimun workspace rename a b`. The CLI refuses with the same text as before.
