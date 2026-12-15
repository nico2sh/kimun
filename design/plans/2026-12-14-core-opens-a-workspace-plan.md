# Core opens a workspace: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: any app opens a kimün Workspace, or a bare directory, through `kimun_core` alone, with the edit origin stated at the call site.

Architecture: core gets a `workspace` module that owns the Workspace entry as written in `config.toml` and the resolved Workspace that opens into a `NoteVault`. `VaultConfig` requires an Index file and an `EditOrigin`, and it carries the inbox. The seven production call sites in `kimun-notes` and the GUI callers go through the new module.

Tech stack: Rust 2021 workspace (`core`, `tui`, `gui`), tokio, sqlx, serde, toml.

Spec: `design/adr/0089-core-opens-a-workspace.md`. Read it with this plan. The terms Workspace, Vault, Index file, Edit origin and Automated edit are in `CONTEXT.md`.

## Global constraints

- Core's public interface uses `VaultPath` for vault-internal paths and `SystemPath` for OS paths. Raw, as-written values from `config.toml` can stay `PathBuf`.
- Every filesystem call in core stays in `nfs` or `system` (ADR-0044). The new `workspace` module does no filesystem work itself.
- `EditOrigin` has two values, `Person` and `Automated`, and no default. Do not add `impl Default`.
- The format of `config.toml` does not change. A file written by 0.26 must load and open the same Index file with no reindex.
- The legacy default (`kimun.sqlite` inside the notes folder) is not reachable from production code after Task 3.
- The owner commits. Each task ends at a commit point: stop there, report the result, and give the suggested message.
- Run tests as `rtk proxy cargo test …` and clippy as `rtk proxy cargo clippy …`, and read the summary line. TUI tests run with `-p kimun-notes --lib` and `--tests`. GUI tests run with `-p kimun-gui --bin kimun-gui`.

## Review focus

1. A `config.toml` from 0.26 with `last_paths` in an entry, or with no `file_key`, loads and opens the same Index file as before. Task 2 pins this with `entry_from_026_config_keeps_its_index_file`.
2. A Workspace entry whose path is still relative after resolution must not open relative to the process's current directory. Task 2 pins this with `relative_entry_is_not_a_workspace`.
3. A workspace folder that was deleted outside kimün fails to open with a message that names the path. Task 3 pins this with `try_open_vault_reports_a_missing_folder`.
4. A custom inbox in `config.toml` still reaches the TUI's and the GUI's vault. Before this change, startup set it after opening. Task 3 pins this with `try_open_vault_uses_the_workspace_inbox`.
5. The CLI and the MCP server still take backups and still refuse edits to protected sources. The existing `test_note_overwrite_of_a_source_is_refused_with_exit_2` in `tui/tests/note_commands_test.rs` covers protection. Task 3 adds `cli_vault_is_automated` for the origin itself.

---

### Task 1: `EditOrigin` and a stricter `VaultConfig`

Files:
- Modify: `core/src/vault_config.rs` (the whole file)
- Modify: `core/src/lib.rs:200-300` (`NoteVault` fields and `new`)
- Modify: `core/src/vault_journal.rs:18-25` (remove `set_inbox_path`)
- Modify: `core/src/index/file.rs:60-67` (`legacy_in_workspace` doc, still `pub` until Task 3)
- Modify: every `VaultConfig::new` caller the compiler names: about 90 in `core/src` and `core/benches`, about 50 in `tui/src` and `tui/tests`
- Modify: `tui/src/test_support.rs`, `tui/tests/common/mod.rs`
- Modify: `core/README.md:20-35`
- Test: `core/src/tests/edit_origin.rs` (new, add to `core/src/tests/mod.rs`)

Interfaces:
- Produces, in `kimun_core` (re-exported from `lib.rs` beside `VaultConfig`):

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditOrigin { Person, Automated }

pub struct VaultConfig {
    pub workspace_path: SystemPath,
    pub index: IndexFile,        // required, no Option
    pub origin: EditOrigin,
    pub inbox: VaultPath,        // DEFAULT_INBOX_PATH unless with_inbox
}
impl VaultConfig {
    pub fn new(workspace_path: SystemPath, index: IndexFile, origin: EditOrigin) -> Self;
    pub fn with_inbox(self, inbox: VaultPath) -> Self;
}
#[cfg(test)]
impl VaultConfig {
    /// Root, `IndexFile::legacy_in_workspace(&root)`, `EditOrigin::Person`.
    pub(crate) fn for_test(root: SystemPath) -> Self;
}
```

- Removed: `VaultConfig::with_index`, `with_backup`, `with_protected_sources`, the fields `backup` and `protect_sources`, and `NoteVault::set_inbox_path`.
- Produces, in `tui/src/test_support.rs`: `pub fn vault_config(root: SystemPath) -> VaultConfig`. It uses `IndexFile::at(root.join("kimun.sqlite"))` and `EditOrigin::Person`, so the TUI tests keep the file they had.
- `NoteVault` keeps its private `backup` and `protect_sources` fields. `new` sets both from the origin: `Automated` sets both to `true`, and `Person` sets both to `false`. The internal overrides in `vault_actions.rs:271`, `vault_undo.rs:258` and `vault_wiki_index.rs:200` stay as they are.

- [ ] Step 1: Write the failing tests in `core/src/tests/edit_origin.rs`.

```rust
#[tokio::test]
async fn person_origin_takes_no_backup() {
    // open with EditOrigin::Person, save a note, overwrite it
    // through an automated path (overwrite_note), then:
    assert!(vault.list_backups().await.unwrap().is_empty());
}

#[tokio::test]
async fn automated_origin_backs_up_before_overwrite() {
    // same steps with EditOrigin::Automated
    assert_eq!(vault.list_backups().await.unwrap().len(), 1);
}

#[tokio::test]
async fn automated_origin_refuses_a_protected_source() {
    // wiki_init with defaults, create /wiki/sources/a.md, then overwrite it:
    assert!(matches!(err, VaultError::ProtectedSource { .. }));
}

#[tokio::test]
async fn person_origin_can_change_a_protected_source() { /* overwrite succeeds */ }

#[tokio::test]
async fn with_inbox_sets_the_quick_note_folder() {
    // VaultConfig::for_test(root).with_inbox(VaultPath::new("/capture"))
    assert_eq!(vault.inbox_path(), &VaultPath::new("/capture"));
    assert!(vault.quick_note("x").await.unwrap().path.to_string().starts_with("/capture/"));
}
```

Use the names that core already has for the backup listing and the protection error. If they differ from the names above, keep the assertions and change only the names.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun_core edit_origin`. Expected: the build fails because `EditOrigin` does not exist.
- [ ] Step 3: Implement `EditOrigin` and the new `VaultConfig` in `core/src/vault_config.rs`. Document each value of `EditOrigin` with the two sentences from ADR-0089 decision 4. `NoteVault::new` uses `config.index` directly and `config.inbox` for `inbox_path`. Delete `set_inbox_path`.
- [ ] Step 4: Update every caller the compiler names. Core tests call `VaultConfig::for_test(root)`. A core test that used `with_backup(true)` or `with_protected_sources(true)` uses `EditOrigin::Automated`. If one of those tests asserts that backups did not happen, or that protection did not apply, switch it to `Person` and keep the assertion. TUI tests call `test_support::vault_config(root)`. `tui/tests/common/mod.rs` passes its `IndexFile` and `EditOrigin::Person`. For the TUI's production callers, change only the form and keep the behavior:
  - `cli/mod.rs:130` and `cli/helpers.rs:136`: `EditOrigin::Automated` and `.with_inbox(...)`.
  - `logic/startup.rs:56`: `EditOrigin::Person` and `.with_inbox(...)`.
  - `logic/preferences.rs` `vault_config`: `EditOrigin::Person`, with `None` mapped to `IndexFile::legacy_in_workspace(&workspace)`. Task 3 removes this.
- [ ] Step 5: Update the two examples in `core/README.md` to the new `VaultConfig::new(root, index, origin)`. The second example uses `EditOrigin::Automated`, with one sentence on what it turns on.
- [ ] Step 6: Run `rtk proxy cargo test --workspace`. Expected: every suite passes. The new tests pass.
- [ ] Step 7: Run `rtk proxy cargo clippy --workspace --all-targets -- -D warnings` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`. Expected: no warnings.
- [ ] Step 8: Commit point. Suggested message:

```
feat(core)!: VaultConfig names its index and edit origin

BREAKING CHANGE: VaultConfig::new takes the root, an IndexFile and an
EditOrigin. with_index, with_backup and with_protected_sources are gone:
EditOrigin::Automated turns on backups and source protection,
EditOrigin::Person turns off both. NoteVault::set_inbox_path is gone:
use VaultConfig::with_inbox.
```

### Task 2: the core `workspace` module

Files:
- Create: `core/src/workspace.rs`, declared `pub mod workspace;` in `core/src/lib.rs`
- Modify: `tui/src/settings/workspace_config.rs:66-121` (the entry and its `impl` move out)
- Modify: `tui/src/settings/mod.rs:1032-1041` (`resolve_paths` calls the core step)
- Modify: `tui/src/components/preferences/workspaces_section.rs:404-408` and `workspace_config.rs:164-170` (struct literals lose `last_paths`)
- Modify: `CONTEXT.md`, if a name in this task differs from the glossary
- Test: `core/src/tests/workspace.rs` (new)

Interfaces:
- Consumes: `VaultConfig::new`, `with_inbox` and `EditOrigin` from Task 1.
- Produces, in `kimun_core::workspace`:

```rust
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceEntry {
    pub path: PathBuf,                          // as written
    pub created: DateTime<Utc>,
    #[serde(default)] pub quick_note_path: Option<String>,
    #[serde(default)] pub inbox_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_key: Option<String>,
    #[serde(skip)] pub resolved_path: Option<PathBuf>,
}
impl WorkspaceEntry {
    pub fn file_key_or(&self, name: &str) -> String;           // moved as is
    pub fn effective_path(&self) -> &PathBuf;                  // moved as is
    pub fn effective_inbox_path(&self) -> String;              // moved as is
    pub fn effective_quick_note_path(&self) -> String;         // moved as is
    /// What resolve_paths did per entry: resolve `path` against `base`,
    /// and set `resolved_path` only when the result differs from `path`.
    pub fn resolve_against(&mut self, base: &SystemPath);
    /// The resolved Workspace. Err when the effective path is not absolute.
    pub fn workspace(&self, name: &str) -> Result<Workspace, VaultError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace { /* private: name, root, inbox, quick_note, file_key */ }
impl Workspace {
    /// A Workspace with no entry: default inbox, quick-note folder at the
    /// root, and the name as its file key.
    pub fn new(name: &str, root: SystemPath) -> Self;
    pub fn name(&self) -> &str;
    pub fn root(&self) -> &SystemPath;
    pub fn inbox(&self) -> &VaultPath;
    pub fn quick_note(&self) -> &VaultPath;
    pub fn index_file(&self, cache_dir: &SystemPath) -> IndexFile;   // IndexFile::in_dir(cache_dir, file_key)
    pub async fn open(&self, cache_dir: &SystemPath, origin: EditOrigin)
        -> Result<NoteVault, VaultError>;
}
```

- The `last_paths` field is not in the core type. Serde ignores it in old files, because the struct has no `deny_unknown_fields`.
- `kimun-notes` keeps the old name through `pub use kimun_core::workspace::WorkspaceEntry;` in `workspace_config.rs`. `fresh_file_key`, the list of workspaces and the current-workspace pointer stay in the TUI.
- The error for a non-absolute path is `VaultError::FSError(FSError::InvalidPath { path, message })`. The message says that the workspace path is not absolute.

- [ ] Step 1: Write the failing tests in `core/src/tests/workspace.rs`.

```rust
#[test]
fn entry_from_026_config_keeps_its_index_file() {
    // TOML: path = "/abs/notes", created = "...", last_paths = [], no file_key
    let entry: WorkspaceEntry = toml::from_str(TOML).unwrap();
    let ws = entry.workspace("work").unwrap();
    assert_eq!(ws.index_file(&cache).path(), &cache.join("work.kimuncache"));
}

#[test]
fn file_key_names_the_index_file() {
    // file_key = "a1b2c3d4e5f6"
    assert_eq!(ws.index_file(&cache).path(), &cache.join("a1b2c3d4e5f6.kimuncache"));
}

#[test]
fn serializing_an_entry_writes_no_last_paths() {
    assert!(!toml::to_string(&entry).unwrap().contains("last_paths"));
}

#[test]
fn relative_entry_is_not_a_workspace() {
    // path = "notes", resolve_against never called
    assert!(entry.workspace("w").is_err());
}

#[test]
fn resolve_against_makes_a_relative_entry_usable() {
    entry.resolve_against(&base);
    assert_eq!(entry.workspace("w").unwrap().root(), &base.join("notes"));
}

#[test]
fn entry_defaults_inbox_and_quick_note() {
    assert_eq!(ws.inbox(), &VaultPath::new(DEFAULT_INBOX_PATH));
    assert_eq!(ws.quick_note(), &VaultPath::root());
}

#[tokio::test]
async fn open_puts_the_index_in_the_cache_dir_and_uses_the_inbox() {
    // entry with inbox_path = "/capture"
    let vault = ws.open(&cache, EditOrigin::Person).await.unwrap();
    vault.validate_and_init().await.unwrap();
    assert!(cache.join("work.kimuncache").exists());
    assert!(!root.join("kimun.sqlite").exists());
    assert_eq!(vault.inbox_path(), &VaultPath::new("/capture"));
    vault.close().await;
}

#[tokio::test]
async fn open_of_a_missing_folder_names_the_path() {
    let err = ws.open(&cache, EditOrigin::Person).await.unwrap_err();
    assert!(matches!(err, VaultError::VaultPathNotFound { .. }));
}
```

- [ ] Step 2: Run `rtk proxy cargo test -p kimun_core workspace`. Expected: the build fails because `kimun_core::workspace` does not exist.
- [ ] Step 3: Implement `core/src/workspace.rs` with the interface above. `open` builds `VaultConfig::new(root, index_file(cache_dir), origin).with_inbox(inbox)` and calls `NoteVault::new`. Move the four `impl` methods and their doc comments from the TUI without changes. Keep the `file_key` doc comment, but remove its intra-doc link to `rename_workspace`, because that item is in the TUI.
- [ ] Step 4: Replace the TUI's `WorkspaceEntry` with the re-export. `resolve_paths` calls `entry.resolve_against(base)`. Remove `last_paths` from the two struct literals.
- [ ] Step 5: Run `rtk proxy cargo test --workspace`. Expected: every suite passes, including `resolve_paths_populates_resolved_path` and `resolve_paths_absolute_no_resolved_path` in `tui/src/settings/mod.rs`.
- [ ] Step 6: Run clippy and the docs gate as in Task 1 Step 7. Expected: no warnings.
- [ ] Step 7: Commit point. Suggested message: `feat(core): core owns the Workspace entry and opens a Workspace`.

### Task 3: every frontend opens through the Workspace

Files:
- Modify: `tui/src/logic/startup.rs:40-77` (`try_open_vault`)
- Modify: `tui/src/cli/mod.rs:124-140`, `tui/src/cli/helpers.rs:42-70` and `:128-147`
- Modify: `tui/src/cli/commands/workspace.rs:144-147` and `:355-373`
- Modify: `tui/src/logic/preferences.rs:1440-1488` (`reindex_target`, `vault_config`, `reindex_new_vault`, `fast_reindex`)
- Modify: `tui/src/logic/wiki_settings.rs:236-330` (`load`, `apply`, `setup_defaults`)
- Modify: the callers the compiler names in `tui/src/app_screen/editor.rs`, `tui/src/app_screen/preferences.rs`, `tui/src/components/preferences/wiki_section.rs`, `gui/src/workspace/preferences/wiki.rs`, `gui/src/workspace/preferences/workspaces.rs` and `gui/src/workspace/palette.rs`
- Modify: `core/src/index/file.rs:60-67` and `core/src/vault_config.rs` (doc of `index`)
- Test: `tui/src/logic/startup.rs` (test module), `tui/src/cli/helpers.rs` (test module)

Interfaces:
- Consumes: `WorkspaceEntry::workspace`, `Workspace::new`, `Workspace::open` and `EditOrigin` from Tasks 1 and 2.
- Produces, in `kimun-notes`:

```rust
// tui/src/settings/mod.rs
impl AppSettings {
    /// The current workspace, resolved. None without a current workspace.
    /// Err when the entry's path cannot be used.
    pub fn current_workspace(&self) -> Option<Result<Workspace, VaultError>>;
}
// tui/src/logic/preferences.rs
pub fn reindex_target(s: &AppSettings) -> Option<(Workspace, SystemPath)>; // (workspace, cache dir)
pub async fn reindex_new_vault(workspace: Workspace, cache_dir: SystemPath) -> IndexOutcome;
pub async fn fast_reindex(workspace: Workspace, cache_dir: SystemPath) -> Result<Duration, String>;
// tui/src/logic/wiki_settings.rs
pub async fn load(workspace: Workspace, cache_dir: SystemPath) -> Loaded;
pub async fn apply(workspace: Workspace, cache_dir: SystemPath, declaration: WikiDeclaration)
    -> Result<WikiInitReport, String>;
pub async fn setup_defaults(workspace: Workspace, cache_dir: SystemPath)
    -> Result<PaletteOutcome, String>;
```

- Removed: `preferences::vault_config`, and `resolve_inbox_path` in `cli/helpers.rs` once nothing calls it. `resolve_quick_note_path` stays, because the CLI resolves note paths against it (ADR-0089 decision 6).
- Origins: startup, Preferences, wiki settings and `kimun workspace init/reindex` use `EditOrigin::Person`. `cli/mod.rs` and `create_and_init_vault` use `EditOrigin::Automated`.
- If there is no current workspace, or its entry cannot resolve, `reindex_target` returns `None`. The old `None` index (the legacy in-folder default) is gone.

- [ ] Step 1: Write the failing tests.

```rust
// tui/src/logic/startup.rs
#[tokio::test]
async fn try_open_vault_uses_the_workspace_inbox() {
    // settings with one current workspace, inbox_path = "/capture"
    let VaultOpen::Opened(vault) = try_open_vault(&settings).await else { panic!() };
    assert_eq!(vault.inbox_path(), &VaultPath::new("/capture"));
}

#[tokio::test]
async fn try_open_vault_puts_the_index_in_the_cache_dir() {
    // after validate_and_init:
    assert!(settings.read().unwrap().cache_dir_resolved().join(format!("{key}.kimuncache")).exists());
}

#[tokio::test]
async fn try_open_vault_reports_a_missing_folder() {
    // the workspace folder is deleted before the call
    let VaultOpen::Failed(text) = try_open_vault(&settings).await else { panic!() };
    assert!(text.contains(&missing_path_string));
}

// tui/src/cli/helpers.rs
#[tokio::test]
async fn cli_vault_is_automated() {
    // create_and_init_vault over a config whose vault has a wiki with a
    // protected source; overwriting it fails with VaultError::ProtectedSource
}
```

The existing `try_open_vault` tests for "no workspace" and the wiki settings tests stay. The wiki settings tests change `(ws(&dir), None)` to `(Workspace::new("test", ws(&dir)), ws(&dir))`.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib startup` and `rtk proxy cargo test -p kimun-notes --lib cli::helpers`. Expected: all four tests pass. They are guard tests: this task changes the route, not the behavior, so they must pass before and after Step 3.
- [ ] Step 3: Implement `AppSettings::current_workspace`. Rewrite `try_open_vault` with three results. No current workspace gives `NoWorkspace`. An entry that does not resolve, or a vault that does not open, gives `Failed` with today's message format. Success gives `Opened`. Rewrite the CLI and `workspace.rs` sites to `entry.workspace(name)?.open(&cache_dir, origin)`. Change the Preferences and wiki settings functions to the signatures above. Update the TUI and GUI callers the compiler names. Each caller keeps its destructuring `(workspace, cache)`.
- [ ] Step 4: Make `IndexFile::legacy_in_workspace` `#[cfg(test)] pub(crate)`. Update its doc to say that only core's tests use it. Update the doc of `VaultConfig::index` to say that it is required.
- [ ] Step 5: Run `rtk proxy cargo test --workspace`. Expected: every suite passes.
- [ ] Step 6: Run every gate in `.github/workflows/check.yml`. Before you run clippy and docs, touch the sources so that they run cold: `rtk proxy find core tui gui -name '*.rs' -exec touch {} +`. The gates are: fmt check, the module boundary grep, `check-host-fs.py`, `check-logic-layer.sh`, `check-design-records.py`, `check-agent-guidance.py`, clippy, `cargo check --profile bench --workspace --all-targets`, the docs gate and the tests. Run `cargo fmt --all -- --check` last. Expected: all pass.
- [ ] Step 7: Run a hand test. Start the TUI on a real workspace with a custom inbox. Make a quick note. It must land in the custom inbox. Then run `kimun note create` on a protected source. It must be refused.
- [ ] Step 8: Commit point. Suggested message: `refactor: frontends open a Workspace through core`.
