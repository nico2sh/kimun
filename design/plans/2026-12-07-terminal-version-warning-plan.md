# Terminal app mismatch warning: implementation plan

> For agentic workers: REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: If the installed terminal app reports a different version, the desktop app warns once at launch. The user can silence the warning for one pair of versions.

Architecture: The rules and the words go into `logic::update` (TUI crate), next to `terminal_app_text`. The dismissed pair goes into a new state file in the TUI crate's `update` module, beside `update_state.toml`. The GUI extends `gui/src/workspace/terminal_app.rs` with a launch check. The check runs at the same point as `check_updates_on_start`. The GUI also gets a toast variant without the ten-second timer.

Tech stack: Rust, gpui-kit, tokio (blocking pool), serde and toml.

Spec: `design/specs/2026-12-07-terminal-version-warning-design.md`. Read it with this plan. The spec decides the behavior, and this plan decides the names.

## Global constraints

- End-user text says "terminal app" and "desktop app", never "CLI" or "GUI".
- The lookup and every file read or write run on tokio's blocking pool (`crate::tasks::blocking`), never on the UI thread.
- Under `cfg(test)`, the window has no real lookup and no real store. No test starts a process or writes to the real configuration directory.
- Host file writes go through `kimun_core::system::replace_atomically`.
- Do not change the index code, `DBError::IndexNewer`, or the `update_check` setting.
- The user commits. No task commits. Leave the work uncommitted.
- TUI tests: `cargo test -p kimun-notes --lib`. GUI tests: `cargo test -p kimun-gui --bin kimun-gui`, never `--lib`.
- A random GUI test fails in about one of three full runs under load. Run it again before you debug it.

## Decisions on the spec's open calls

- State file: `terminal_app_state.toml`, type `TerminalAppState`, one field `dismissed_pair: Option<VersionPair>`. `VersionPair { desktop: String, terminal: String }`.
- Toast key: the toast is keyed by its text, like every flash. The text holds both versions. A per-launch flag (`launch_done`) stops a second toast in one launch.
- Store seam: a trait `MismatchStore` in `gui/src/workspace/terminal_app.rs`, held next to the lookup in `TerminalAppHost`. It is `None` under `cfg(test)`, and tests set a fake.
- The launch check and the Preferences row keep separate lookups. Preferences is unchanged except for its text.

## Review focus

1. A Preferences open while the launch lookup still runs. Expected: both lookups finish, the row updates, and one toast shows. Test in Task 4 (`a_preferences_open_during_the_launch_check_keeps_both`).
2. A lookup task that fails (panics). Expected: no toast and no error toast. Test in Task 4 (`a_failed_launch_lookup_is_silent`).
3. A dismissed pair where only the terminal app version changed. Expected: the warning returns. Test in Task 2 (`a_dismissal_for_another_pair_does_not_match`) and Task 4 (`a_dismissal_for_another_terminal_version_still_warns`).
4. A corrupt `terminal_app_state.toml`. Expected: treated as empty, the warning shows, and a later dismissal overwrites the file. Test in Task 1 (`a_corrupt_file_loads_empty_and_save_replaces_it`).
5. Two launches in one window (a vault reopen calls the entry again). Expected: one toast only. Test in Task 4 (`the_warning_shows_once_per_launch`).

---

### Task 1: The dismissal state file

Files:
- Create: `tui/src/update/terminal_app_state.rs` (code and its `#[cfg(test)] mod tests`)
- Modify: `tui/src/update/mod.rs` (add `mod terminal_app_state;` and `pub use terminal_app_state::{TerminalAppState, VersionPair};`)

Interfaces:
- Produces:
  - `pub struct VersionPair { pub desktop: String, pub terminal: String }`, deriving `Debug, Clone, PartialEq, Eq, Serialize, Deserialize`.
  - `pub struct TerminalAppState { #[serde(default)] pub dismissed_pair: Option<VersionPair> }`, deriving `Debug, Clone, Default, PartialEq, Serialize, Deserialize`.
  - `TerminalAppState::load(config_dir: &Path) -> Self` and `TerminalAppState::save(&self, config_dir: &Path) -> io::Result<()>`.

Follow `tui/src/update/state.rs` for the shape. The module doc says why this file is not `update_state.toml`: an older terminal app rewrites that file and drops fields that it does not know. The header:

```
# Kimün terminal app state — auto-generated, do not edit.
# Holds the pair of versions for which the desktop app does not warn about a
# terminal app mismatch. Your settings live in config.toml, not here.
```

- [ ] Step 1: Write the failing tests in `terminal_app_state.rs`, each on a `tempfile::tempdir()`:
  - `a_missing_file_loads_empty`: `TerminalAppState::load(dir) == TerminalAppState::default()`.
  - `a_corrupt_file_loads_empty_and_save_replaces_it`: write `"not = [toml"` to `terminal_app_state.toml`, assert that `load` is the default, save a pair, assert that `load` returns the pair.
  - `a_saved_pair_round_trips`: save `{desktop: "0.26.0", terminal: "0.24.8"}`, then `load` returns it, and the raw file starts with `"# Kimün terminal app state"`.
  - `a_new_dismissal_replaces_the_old_pair`: save pair A, then pair B, then `load().dismissed_pair == Some(B)`.
- [ ] Step 2: Run `cargo test -p kimun-notes --lib terminal_app_state`. Expected: compile failure, because the type does not exist.
- [ ] Step 3: Implement the types, `load` and `save` with the constant `STATE_FILE: &str = "terminal_app_state.toml"`.
- [ ] Step 4: Run the same command. Expected: 4 passed.

### Task 2: The mismatch rules and the words

Files:
- Modify: `tui/src/logic/update.rs` (the "terminal app row" section and its tests)

Interfaces:
- Consumes: `VersionPair` from Task 1, `update::parse_version`, `update::is_newer`.
- Produces:
  - `pub use crate::update::VersionPair;`
  - `pub struct TerminalAppMismatch { pub pair: VersionPair, pub terminal_is_older: bool }`, deriving `Debug, Clone, PartialEq, Eq`.
  - `pub fn terminal_app_mismatch(app: &TerminalApp, desktop: &str) -> Option<TerminalAppMismatch>`
  - `impl TerminalAppMismatch { pub fn is_dismissed(&self, dismissed: Option<&VersionPair>) -> bool }`
  - `pub fn mismatch_text(m: &TerminalAppMismatch) -> String`
  - `pub const MISMATCH_DISMISS_LABEL: &str = "Do not warn for these versions";`
  - `pub fn save_choice_failed_text(reason: &str) -> String`, which returns `"Cannot save the choice: {reason}"`.

The rule: `Some` only for `TerminalApp::Installed { version }` where `parse_version` accepts both versions and the tuples differ. If the stored pair equals `self.pair` in both fields, `is_dismissed` is true. Otherwise it is false.

The exact words of `mismatch_text` (one line, no line breaks):

```
older: "The terminal app is {terminal}, but this app is {desktop}. Different versions can break the notes index. Run `kimun update` in a terminal."
newer: "The terminal app is {terminal}, but this app is {desktop}. Different versions can break the notes index. Check for updates in Preferences > Display."
```

The row text for a newer terminal app changes to `"Terminal app: {version} (this app is {desktop}). Check for updates with Check now."`. Take the direction from `terminal_app_mismatch(app, desktop)` and its `terminal_is_older`, so that the row and the warning cannot disagree. (Changed in review on 2026-12-07. The first draft used `update::is_newer` for each arm.) The other arms stay. Update the doc comment of `terminal_app_text`.

- [ ] Step 1: Write the failing tests:
  - `an_older_terminal_app_is_a_mismatch`: `("0.24.8", "0.26.0")` gives `Some` with `terminal_is_older: true` and the pair `{desktop: "0.26.0", terminal: "0.24.8"}`.
  - `a_newer_terminal_app_is_a_mismatch`: `("0.27.0", "0.26.0")` gives `terminal_is_older: false`.
  - `a_patch_difference_is_a_mismatch`: `("0.26.1", "0.26.0")` gives `Some`.
  - `equal_versions_are_no_mismatch`: `("0.26.0", "0.26.0")` gives `None`.
  - `unparseable_versions_are_no_mismatch`: `"0.24.0-beta.1"` against `"0.26.0"`, `"0.24.0"` against `"0.26.0-beta.1"`, and `"garbage"` give `None`.
  - `a_missing_or_unknown_terminal_app_is_no_mismatch`: `NotInstalled` and `VersionUnknown { path }` give `None`.
  - `a_dismissal_matches_its_exact_pair`: `is_dismissed(Some(&same pair))` is true, `is_dismissed(None)` is false.
  - `a_dismissal_for_another_pair_does_not_match`: a pair with another terminal version, and one with another desktop version, are both false.
  - `the_warning_words_each_direction`: assert both exact strings above for `0.24.8`/`0.26.0` and `0.27.0`/`0.26.0`.
  - `a_failed_save_names_the_reason`: `save_choice_failed_text("disk full") == "Cannot save the choice: disk full"`.
  - Rename `a_newer_terminal_app_has_no_hint` to `a_newer_terminal_app_gets_the_check_now_hint` and assert `terminal_app_text(&installed("0.26.0"), "0.25.3") == "Terminal app: 0.26.0 (this app is 0.25.3). Check for updates with Check now."`.
- [ ] Step 2: Run `cargo test -p kimun-notes --lib logic::update`. Expected: compile failure, then the renamed row test fails.
- [ ] Step 3: Implement the items listed under Produces.
- [ ] Step 4: Run the same command. Expected: all pass, `versions_that_cannot_be_compared_give_no_hint` included.

### Task 3: A toast that stays until the user closes it

Files:
- Modify: `gui/src/workspace.rs` (next to `flash_error_with_action`, about line 1434)
- Test: `gui/src/workspace/update_tests.rs` (next to the existing timer tests, about line 1216)

Interfaces:
- Produces: `pub(crate) fn flash_error_until_closed(&mut self, text: impl Into<SharedString>, action: ToastAction, cx: &mut Context<Self>)`.

It calls `show_flash(text, true, Some(action), cx)` and starts no timer. If `action_timers` holds a timer for the same key, remove it, so an earlier timed toast with that text does not take this one down. The doc comment says that the kit never hides a toast with an action on its own. So this toast stays until the user clicks its close button or its action.

- [ ] Step 1: Write the failing test `an_error_toast_until_closed_outlives_the_action_lifetime`: show the toast with `ToastAction::new("Do it", |_, _, _| {})`, run `s.age_toasts(ACTION_TOAST_LIFETIME + Duration::from_secs(1), cx)`, then assert `s.up_toasts(cx) == ["left up"]` and `s.up_flashes(cx).last() == Some(&("left up".into(), true))`.
- [ ] Step 2: Run `cargo test -p kimun-gui --bin kimun-gui an_error_toast_until_closed`. Expected: compile failure.
- [ ] Step 3: Implement `flash_error_until_closed`.
- [ ] Step 4: Run the same command. Expected: pass.

### Task 4: The launch check and the dismissal

Files:
- Modify: `gui/src/workspace/terminal_app.rs` (module doc, the store seam, the host, the launch check)
- Modify: `gui/src/workspace.rs` (the host's construction at about line 885, and the call next to `self.check_updates_on_start(cx)` at about line 1171)
- Test: `gui/src/workspace/update_tests.rs` (the terminal app section, about line 1361)

Interfaces:
- Consumes: Task 1 `TerminalAppState`, `VersionPair`. Task 2 `terminal_app_mismatch`, `TerminalAppMismatch::is_dismissed`, `mismatch_text`, `MISMATCH_DISMISS_LABEL`, `save_choice_failed_text`. Task 3 `flash_error_until_closed`.
- Produces:
  - `pub(crate) trait MismatchStore: Send + Sync { fn dismissed(&self) -> Option<VersionPair>; fn dismiss(&self, pair: VersionPair) -> Result<(), String>; }`. Both methods block.
  - `#[cfg(not(test))] struct ConfigDirStore { config_dir: PathBuf }`, over `TerminalAppState::load` and `save`. `dismiss` loads, sets `dismissed_pair`, saves, and maps the `io::Error` to its text.
  - `pub(crate) fn default_store() -> Option<Arc<dyn MismatchStore>>`, the same shape as `default_lookup`.
  - `TerminalAppHost::new(lookup, store: Option<Arc<dyn MismatchStore>>)`, with new fields `store`, `launch_done: bool`, `launch_task: Option<Task<()>>` and `save_task: Option<Task<()>>`.
  - `Workspace::check_terminal_app_on_start(&mut self, cx: &mut Context<Self>)`, `pub(super)`.
  - `#[cfg(test)] Workspace::set_mismatch_store(&mut self, store: Arc<dyn MismatchStore>)`.

The flow:

1. If `launch_done` is set, `self.onboarding_open()` is true, or the lookup or the store is `None`, `check_terminal_app_on_start` returns at once. It ignores `update_check`. Otherwise it sets `launch_done`, then runs `lookup.find()` and `store.dismissed()` in one `blocking` job.
2. When the job lands with `Ok((app, dismissed))`, it calls `terminal_app_mismatch(&app, kimun_notes::update::CURRENT_VERSION)`. If that gives a mismatch that `is_dismissed(dismissed.as_ref())` does not cover, it calls `flash_error_until_closed(mismatch_text(&m), action, cx)`. The action has the label `MISMATCH_DISMISS_LABEL` and calls a private `dismiss_mismatch(pair, cx)`. An `Err` from the job is logged with `tracing::debug!` and shows nothing.
3. `dismiss_mismatch` runs `store.dismiss(pair)` in a `blocking` job, kept in `save_task`. The toast closes on the click (`ToastAction::attach` already does that). If the job fails, or `dismiss` returns `Err(reason)`, the window calls `flash_error(save_choice_failed_text(&reason), cx)`.

Rewrite the module doc so that it covers both uses: the Preferences row and the launch warning. Test setup: add `open_configured(cx, start, settings, configure: impl FnOnce(&mut Workspace))`, which runs `configure` before `workspace.start(...)`, and make `open_with` call it. Add a fake `MemoryStore { pair: Mutex<Option<VersionPair>>, fail: Option<String> }`. The `FakeTerminalApp` gate is an mpsc channel, so a test can send the release before it opens the window. The tests use `"0.0.1"` as the older terminal version and `"999.0.0"` as the newer one, against `CURRENT_VERSION`.

- [ ] Step 1: Write the failing GUI tests:
  - `an_older_terminal_app_warns_at_launch`: one toast. `up_flashes` ends with `(mismatch_text(..), true)`. `up_action_label == Some(MISMATCH_DISMISS_LABEL)`.
  - `a_newer_terminal_app_warns_at_launch`: the toast text has `"Check for updates in Preferences > Display."`.
  - `a_matching_missing_or_unknown_terminal_app_does_not_warn`: loop over `Installed { CURRENT_VERSION }`, `NotInstalled` and `VersionUnknown`. For each, `up_flashes` is empty.
  - `a_dismissed_pair_does_not_warn`: the store holds the exact pair, and no flash shows.
  - `a_dismissal_for_another_terminal_version_still_warns`: the store holds `{CURRENT_VERSION, "0.0.2"}`, the lookup returns `"0.0.1"`, and one toast shows.
  - `the_action_stores_the_pair_and_closes_the_toast`: `up_click(TOAST_ACTION_ID)`, drive until the save lands, then the store holds `{desktop: CURRENT_VERSION, terminal: "0.0.1"}` and `up_toasts` is empty.
  - `a_failed_save_shows_an_error_toast`: the store `fail: Some("disk full")`, click the action, then `up_flashes` ends with `("Cannot save the choice: disk full", true)`.
  - `the_warning_does_not_close_after_ten_seconds`: `age_toasts(ACTION_TOAST_LIFETIME + 1s)`, then the toast is still up.
  - `the_check_runs_with_update_check_off`: `set_update_check(&v, false)`, then one toast.
  - `the_warning_shows_once_per_launch`: after the toast, call `check_terminal_app_on_start` again. `fake.asked() == 1` and one flash.
  - `the_terminal_app_check_waits_for_the_setup_assistant`: open on `Start::NoWorkspace`, drive until `onboarding_open()`, then `fake.asked() == 0`. Call `drop_onboarding()` and `check_terminal_app_on_start`, and one toast shows.
  - `a_failed_launch_lookup_is_silent`: a lookup whose `find` panics. Drive until `launch_task` ends, and no flash shows.
  - `a_preferences_open_during_the_launch_check_keeps_both`: hold the launch lookup, open Preferences > Display, release both answers. The row shows the row text, and one toast shows.
- [ ] Step 2: Run `cargo test -p kimun-gui --bin kimun-gui terminal_app`. Expected: compile failure.
- [ ] Step 3: Implement the seam, the host fields, the check, the dismissal, the call in `workspace.rs` and the module doc.
- [ ] Step 4: Run the same command. Expected: the new tests pass, and the existing Preferences row tests pass unchanged. Those tests set the lookup after the launch, so the launch check finds no lookup and does nothing.
- [ ] Step 5: Run `cargo test -p kimun-gui --bin kimun-gui update`. Expected: the update flow tests pass.

### Task 5: User documentation

Files:
- Modify: `docs/content/using-kimun/desktop-app.md`, section `## Updates` (about line 403)
- Modify: `docs/content/getting-started/troubleshooting.md`

Write both in plain English (simple-english skill). Say "terminal app" and "desktop app".

- [ ] Step 1: In `## Updates`, add one paragraph after the existing two. It says that the desktop app compares its version with the terminal app at start. If they differ, a red message names both versions. If the terminal app is older, run `kimun update` in a terminal. If it is newer, check for updates with `Check now` in Preferences, in the Display section. (Amended 2026-12-07: `Check now` does not install on every channel.) Click `Do not warn for these versions` to stop the message for that pair. If either version changes, the message returns.
- [ ] Step 2: In `troubleshooting.md`, add an entry in the style of the existing entries. Title: every folder shows 0 notes, or note autocomplete finds nothing. Cause: the terminal app and the desktop app have different versions, and one of them rebuilt the index. Fix: update the older app (`kimun update` for the terminal app), then open the vault again.
- [ ] Step 3: Read both files. Make sure that every sentence is under 25 words and that no text says "CLI" or "GUI".

### Task 6: The full gate set

- [ ] Step 1: Touch the sources so that clippy and rustdoc run cold: `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +`.
- [ ] Step 2: Run the seven gates. Run clippy and the tests through `rtk proxy`, and read the tail for "Finished" or "test result".

```bash
cargo fmt --all -- --check
grep -rn --include='*.rs' -E '\bcrate::' tui/src/ropetext tui/src/server_client \
  | grep -vE '^[^:]+:[0-9]+: *//' | grep -vE '\bcrate::(ropetext|server_client)::'
python3 .github/scripts/check-host-fs.py
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
rtk proxy cargo test --workspace
```

Expected: no fmt diff, no boundary output, the host-fs script passes, and clippy, bench, docs and tests finish without errors.

- [ ] Step 3: Run `cargo fmt --all -- --check` again last.
- [ ] Step 4: Report to the user the manual check that tests cannot cover: with an older `kimun` on `PATH`, start the desktop app, see the red toast, click `Do not warn for these versions`, restart, and see no toast. Also report that the release note line is the owner's.
