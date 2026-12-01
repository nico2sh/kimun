# Vault-open module Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Do not commit. The user commits.

**Goal:** One shared module in `tui/src/logic/startup.rs` turns a vault index result into one typed outcome and one vault status, and both frontends only present it.

**Architecture:** `IndexOutcome` (Done, Conflict, Failed) replaces `ReindexOutcome` and three hand-written matches. `VaultStatus` (Ready, Conflicted) replaces the GUI `status.read_only` flag and gives the TUI the same fact. One message, `AppMessage::VaultIndexed(IndexOutcome)`, replaces `IndexingDone` and `VaultConflict`. The change lands in additive steps, so every task ends green.

**Tech Stack:** Rust workspace (`core`, `tui` crate `kimun-notes`, `gui` crate `kimun-gui`), tokio, GPUI test support (`#[gpui_kit::test]`).

**Spec:** the Decisions section below, the terms **Vault conflict** and **Vault status** in `CONTEXT.md`, and the candidate 1 card in `/tmp/architecture-review-20261122-1700.html`.

## Decisions (from the design conversation)

1. A vault conflict never clears or saves the workspace entry. The TUI stops calling `clear_workspace` and `save_to_disk` on conflict.
2. `VaultStatus` lives for the process and is never written to disk. A conflicted vault is not indexed again until the workspace path changes or the user switches workspace.
3. In the TUI, a conflict sets `app.vault = None` and opens Preferences with the error. Closing Preferences reaches the no-vault route in `OpenPath`. For a conflicted vault that route goes back to Preferences with the error, not Onboarding, because rerun Onboarding cannot change the workspace and would be a dead end. An unconfigured app still goes to Onboarding.
4. In the GUI, a conflict keeps today's behavior: read-only editing, autosave stopped, Preferences open on Workspaces.
5. One message, `VaultIndexed(IndexOutcome)`. `IndexingDone` and `VaultConflict` are deleted in the last task.
6. Out of scope: `prefs::fast_reindex` keeps returning `Result<Duration, String>`. A conflict there stays a failure message.

## Global Constraints

- `tui/src/logic` must not name `ratatui`, `crossterm` or `gpui`. CI checks this with `check-logic-layer.sh`.
- Never hardcode `.md` or `/`. This plan adds no path code.
- Run TUI tests with `cargo test -p kimun-notes --lib`. The `kimun` binary has no tests.
- A random GUI test can fail under load. Re-run before you debug.
- After each task, run the task's tests, then `cargo clippy --workspace --all-targets -- -D warnings`. Report what you checked per task.
- Final gate set, in this order: `cargo fmt --all -- --check`, the module-boundary grep, `python3 .github/scripts/check-host-fs.py`, clippy, `cargo check --profile bench --workspace --all-targets`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, `cargo test --workspace`. Touch the sources first so clippy and docs run cold. Run `cargo fmt --all -- --check` once more last.

## Review Focus

- A conflict leaves the bytes of `config.toml` unchanged on disk. Task 4 pins this.
- A `Failed` outcome never clears a `Conflicted` status. Task 2 pins this.
- `PreferencesSaved`, `OnboardingFinished` and `WorkspaceSwitched` reset the TUI status to Ready, so a fixed folder is indexed again. Task 4 pins this.
- The GUI leaves read-only after the user switches to a good workspace. Today `status.read_only` is set to true in `workspace.rs` and no code sets it back. Task 5 pins this.
- A Preferences "Save" that reindexes a moved vault and hits a conflict keeps the saved settings and does not clear them. Task 4 pins this.

---

### Task 1: `IndexOutcome` and `index_vault`

**Files:**
- Modify: `tui/src/logic/startup.rs` (add the type and function)
- Modify: `tui/src/logic/preferences.rs:1066-1102` (remove `ReindexOutcome`, use `IndexOutcome`)
- Modify: `tui/src/logic/preferences/tests.rs`, `tui/src/app_screen/preferences.rs` (4 sites), `gui/src/workspace/preferences/workspaces.rs` (9 sites): rename only
- Test: `tui/src/logic/startup.rs` (a `#[cfg(test)] mod tests`, or the existing one)

**Interfaces:**
- Produces, in `kimun_notes::logic::startup`:
  - `pub enum IndexOutcome { Done(Duration), Conflict(String), Failed(String) }` deriving `Debug, Clone, PartialEq, Eq`
  - `impl From<Result<IndexReport, VaultError>> for IndexOutcome` (CaseConflict gives Conflict, other errors give Failed)
  - `impl From<Result<Duration, String>> for IndexOutcome` (Err gives Failed)
  - `pub async fn index_vault(vault: &NoteVault) -> IndexOutcome`

- [ ] **Step 1: Write the failing tests** in `startup.rs`: `from_a_case_conflict_error_is_conflict` (build `VaultError::CaseConflict`, assert `IndexOutcome::Conflict` and that the message equals `e.to_string()`), `from_another_error_is_failed`, `from_ok_report_is_done_with_its_duration`, and `index_vault_on_a_case_clashing_vault_is_conflict`. The last test is Linux only (`#[cfg(target_os = "linux")]`) and copies the setup of `on_enter_case_conflict_sends_vault_conflict_not_indexing_done` in `tui/src/app_screen/start.rs`.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib logic::startup` and expect a compile failure: `IndexOutcome` is not defined.
- [ ] **Step 3: Implement** the type, both `From` impls and `index_vault` in `startup.rs`. `index_vault` calls `vault.validate_and_init()` and converts. It logs a conflict with `tracing::warn!` and a failure with `tracing::error!`, as `gui/src/startup.rs:245-253` does now.
- [ ] **Step 4: Replace** `ReindexOutcome` with `IndexOutcome`: delete the enum in `logic/preferences.rs`, import the new one, and make `reindex_new_vault` convert with `From`. Rename at the 14 listed sites. `fast_reindex` is unchanged.
- [ ] **Step 5: Run** `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui` and expect PASS. Run clippy.

### Task 2: `VaultStatus`

**Files:**
- Modify: `tui/src/logic/startup.rs`
- Test: same file

**Interfaces:**
- Consumes: `IndexOutcome` from Task 1.
- Produces: `pub enum VaultStatus { Ready, Conflicted(String) }` with `Default` (Ready) and `Debug, Clone, PartialEq, Eq`.
- Produces: `pub fn apply(&mut self, outcome: &IndexOutcome)`.
- Produces: `pub fn is_conflicted(&self) -> bool`.
- Produces: `pub fn conflict(&self) -> Option<&str>`.

- [ ] **Step 1: Write the failing tests:** `done_makes_the_status_ready`, `conflict_stores_the_message`, `failed_leaves_a_conflicted_status_unchanged`, `failed_leaves_a_ready_status_ready`, `a_later_done_clears_a_conflict`.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib logic::startup::` and expect FAIL: type not defined.
- [ ] **Step 3: Implement** the enum and methods. `apply`: Done sets Ready, Conflict(m) sets Conflicted(m.clone()), Failed changes nothing.
- [ ] **Step 4: Run** the same command and expect PASS.

### Task 3: the `VaultIndexed` message (additive)

**Files:**
- Modify: `tui/src/logic/message.rs` (next to `IndexingDone` at line 185 and `VaultConflict` at line 225)
- Modify: `tui/src/logic/startup.rs`
- Test: `tui/src/logic/startup.rs`

**Interfaces:**
- Consumes: `IndexOutcome`.
- Produces: `AppMessage::VaultIndexed(IndexOutcome)` and `impl IndexOutcome { pub fn send(self, tx: &AppTx) }`. `send` ignores a closed channel, as the old code did with `.ok()`.

- [ ] **Step 1: Write the failing test** `send_delivers_vault_indexed`: make an unbounded channel, send `IndexOutcome::Conflict("x".into())`, assert `rx.recv()` yields `AppMessage::VaultIndexed(IndexOutcome::Conflict(..))`.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib logic::startup::send` and expect a compile failure.
- [ ] **Step 3: Add** the variant and `send`. Check that `AppMessage`'s derives accept `IndexOutcome`. Match arms that list every variant need a new arm. Most use `_`.
- [ ] **Step 4: Run** `cargo test --workspace` and expect PASS. Both old variants still exist.

### Task 4: TUI migration

**Files:**
- Modify: `tui/src/app_screen/start.rs:57-76, 94-99` and its tests (lines 186, 205, 254, 343-370)
- Modify: `tui/src/app_screen/preferences.rs:193-212, 245-261, 838-860` and its tests (lines 1366-1450)
- Modify: `tui/src/app/mod.rs` (`App` struct near line 164, handler near lines 692-725, `OpenPath` comment near line 660)
- Test: `tui/src/app/mod.rs` tests, `start.rs` tests, `preferences.rs` tests

**Interfaces:**
- Consumes: `index_vault`, `IndexOutcome::send`, `VaultStatus`, `AppMessage::VaultIndexed`.
- Produces: `pub vault_status: VaultStatus` on `App`, default Ready, no other API.

- [ ] **Step 1: Write the failing tests.**
  - In `app/mod.rs` tests, add `a_vault_conflict_keeps_the_workspace_and_opens_preferences_with_the_error`. Build settings with a workspace and handle `VaultIndexed(Conflict("boom"))`. Assert that the settings still name the workspace and that `app.vault.is_none()`. Assert that `app.vault_status.conflict() == Some("boom")` and that the screen kind is Preferences.
  - Add `a_vault_conflict_does_not_write_the_settings_file`. Point the settings at a temp file and record its bytes. Handle the conflict and assert that the bytes are equal.
  - `closing_preferences_after_a_conflict_returns_to_preferences_with_the_error`: after the conflict, handle `ClosePreferences` and the follow-up messages, then assert the Preferences kind, the workspace still set and no vault. Also `no_vault_with_a_ready_status_still_reaches_onboarding` and `after_a_conflict_saving_preferences_clears_the_conflicted_route`.
  - `saving_preferences_resets_the_status_to_ready`, `finishing_onboarding_resets_the_status_to_ready` and `switching_workspace_resets_the_status_to_ready`: set a Conflicted status, handle each message, assert Ready.
  - `start.rs`: change `on_enter_case_conflict_sends_vault_conflict_not_indexing_done` into `on_enter_case_conflict_sends_vault_indexed_conflict`, and adapt the three `IndexingDone` tests to `VaultIndexed(Done)` and `VaultIndexed(Failed)`.
  - `preferences.rs`: adapt the tests at lines 1366-1450 to `VaultIndexed`.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib app::` and expect FAIL.
- [ ] **Step 3: Implement.**
  - `start.rs` `on_enter`: spawn `async move { index_vault(&vault).await.send(&tx2) }`. `handle_app_message` reads `VaultIndexed(outcome)` and uses `matches!(outcome, IndexOutcome::Done(_))` as `vault_reachable`.
  - `preferences.rs`: `spawn_recreate_index` sends `outcome.send(&tx2)`. `do_save` error at line 206 sends `IndexOutcome::Failed(e.to_string()).send(tx)`. The fast reindex at lines 838-847 sends `IndexOutcome::from(result).send(..)`. The handler at line 856 matches `Done` and `Failed`, and ignores `Conflict` (the app owns it).
  - `app/mod.rs`: add `vault_status`. Replace the `VaultConflict` arm with a `VaultIndexed` arm. It calls `app.vault_status.apply(&outcome)`. On Conflict it sets `app.vault = None`, calls `respawn_rag`, and switches to `OpenPreferencesWithError(msg)`. It must not touch `clear_workspace` or `save_to_disk`. On other outcomes it forwards the message to the screen as `IndexingDone` was. Reset `app.vault_status = VaultStatus::default()` in the `PreferencesSaved | OnboardingFinished` and `WorkspaceSwitched` arms. Update the comments at `app/mod.rs:704-706`, `preferences.rs:191-194` and the no-vault branch of `OpenPath` so they describe the new behavior.
- [ ] **Step 4: Run** `cargo test -p kimun-notes --lib` and `cargo test -p kimun-notes --test app_loop_test` and expect PASS. `IndexingDone` and `VaultConflict` still exist, so the GUI still compiles.

### Task 5: GUI migration

**Files:**
- Modify: `gui/src/startup.rs:235-257` (`index_and_restore`) and `gui/src/startup/tests.rs`
- Modify: `gui/src/workspace.rs:1200-1230` (the two arms) and `gui/src/status_row.rs:90` (`Status`)
- Modify: `gui/src/workspace/reopen.rs:342-362` (`leave_vault`)
- Modify: every reader of `status.read_only`: `note/save.rs:75`, `note/switch.rs:146`, `file_ops.rs:644`, `note.rs:232,259,294`, `properties.rs:1238,1367`, `update.rs:805`, `status_row.rs:261`
- Modify tests that send the old messages: `workspace/start_tests.rs`, `reopen_tests.rs`, `files_tests.rs`, `find_tests.rs`, `new_entry_tests.rs`, `note_tests.rs`, `preferences_workspaces_tests.rs`
- Test: `gui/src/workspace/start_tests.rs` or `reopen_tests.rs`

**Interfaces:**
- Consumes: `index_vault`, `IndexOutcome::send`, `VaultStatus`, `VaultIndexed`.
- Produces: `Status.vault: VaultStatus`. The `read_only` field is removed.
- Produces: `Status::read_only(&self) -> bool`. If the vault is conflicted, it returns true.

- [ ] **Step 1: Write the failing tests.** `a_vault_conflict_makes_the_workspace_read_only` (send `VaultIndexed(Conflict(..))`, assert `status.read_only()` and a stopped autosave, as the old arm did). `read_only_clears_when_a_later_index_is_done` (conflict, then `VaultIndexed(Done(..))`, assert not read-only). `read_only_clears_when_the_workspace_is_switched` (conflict, then `leave_vault`, assert not read-only). Adapt the old-message tests in the listed files.
- [ ] **Step 2: Run** `cargo test -p kimun-gui read_only` and expect FAIL: no such method.
- [ ] **Step 3: Implement.**
  - `index_and_restore`: `let outcome = index_vault(&vault).await; let indexed = matches!(outcome, IndexOutcome::Done(_)); outcome.send(&tx);`. Keep the rest.
  - `workspace.rs`: one `VaultIndexed(outcome)` arm. It sets `status.indexing = false` and calls `status.vault.apply(&outcome)`. Done runs the old refresh calls. Failed runs the old `flash_error("Indexing failed: ..")`. Conflict runs the old conflict body without setting a field.
  - `leave_vault`: add `self.status.vault = VaultStatus::default();` beside `self.status.git = None;`.
  - Replace the field reads with `status.read_only()`.
- [ ] **Step 4: Run** `cargo test -p kimun-gui` and expect PASS. If one unrelated GUI test fails, re-run once.

### Task 6: delete the old messages and update the records

**Files:**
- Modify: `tui/src/logic/message.rs` (delete `IndexingDone` at line 185 and `VaultConflict` at line 225)
- Modify: `design/adr/0049-the-gui-is-a-sibling-frontend-over-shared-modules.md` (Decision 4)
- Modify: any remaining comment that names the two variants (`rtk grep -rn "IndexingDone\|VaultConflict" tui gui`)

- [ ] **Step 1: Delete** both variants. Run `cargo check --workspace --all-targets` and expect compile errors only at stale sites. Fix each one. Rename test names and comments that still say "IndexingDone".
- [ ] **Step 2: Edit ADR-0049 Decision 4.** State that the index result is one message, `AppMessage::VaultIndexed(IndexOutcome)`. State that autosave starts in `NoteSession::spawn_autosave`, because the text that says TUI code spawns autosave is stale. Keep the edit to those two facts.
- [ ] **Step 3: Run the full gate set** in the Global Constraints order. Expect all seven to pass.
- [ ] **Step 4: Report** per task what ran and what passed. Do not commit.

## Self-review

- Spec coverage: Tasks 2 and 4 cover decisions 1 and 2. Task 4 covers decision 3 and Task 5 covers decision 4. Tasks 3 and 6 cover decision 5. Decision 6 is out of scope. Every Review Focus line has a named test.
- Type consistency: `IndexOutcome`, `VaultStatus`, `index_vault`, `send`, `apply`, `is_conflicted`, `conflict` and `Status::read_only()` keep one spelling across tasks.
- Open check for the implementer: read how the app loop forwards a message to the current screen after the app handler runs. Keep that contract for `VaultIndexed(Done | Failed)`.
