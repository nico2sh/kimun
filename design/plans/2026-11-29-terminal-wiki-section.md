# Terminal Wiki section and the set up wiki leaf: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a Wiki section to the terminal Preferences, add the leader leaf `VaultWikiSetup` on `+vault w`, and make the GUI use the same leaf.

**Architecture:** The logic model `tui/src/logic/wiki_settings.rs` already holds the state, fields, rules, and calls. Task 1 adds the shared message and the leaf with its route. Task 2 builds the terminal section. Task 3 moves the GUI from its special row to the leaf. Task 4 writes the docs.

**Tech Stack:** Rust, ratatui (terminal), GPUI (desktop), tokio.

**Spec:** `design/specs/2026-11-29-terminal-wiki-section-design.md`

## Global Constraints

- The leader key is `Ctrl+B` in the terminal and `Ctrl+Shift+B` in the desktop app. Never write `Ctrl+G`.
- `tui/src/logic` names no UI crate. `.github/scripts/check-logic-layer.sh` checks this.
- The terminal never calls a filesystem write. Vault work goes through core.
- The Wiki section comes after Server in both apps.
- The section acts at once and never joins the Preferences Save step.
- A result that arrives after a change of workspace is dropped.
- Markdown files that you write use plain English, short sentences, and no em-dashes. A hook checks them.
- All seven CI gates pass at the end: format, clippy, tests, docs, bench profile, and the two guidance checks. Read `memory/ci-gates-before-push.md` for the list.

## Review Focus

- The leaf is added to every table that lists leader actions (id, label, tree, route, keyboard help). A missing row must fail a test.
- The leaf runs with no vault open. It flashes the no-workspace message and does nothing else.
- A second press while setup runs does not start a second run.
- The section in a narrow terminal still shows the Apply button and the result lines.
- A broken declaration shows the reader words and keeps the fields editable.

---

### Task 1: The shared message, the leaf, and the terminal route

**Files:**
- Modify: `tui/src/logic/wiki_settings.rs`, `tui/src/keys/leader.rs`, `tui/src/logic/leader_route.rs`, `tui/src/logic/leader_route/tests.rs`, `tui/src/app_screen/editor.rs` for the job.
- Modify only if it lists leaves: `tui/src/logic/keyboard_help.rs`.

**Interfaces:**
- Produces: `wiki_settings::setup_message(result: Result<PaletteOutcome, String>) -> String`. The text is the text of `wiki_setup_message` in `gui/src/workspace/palette.rs`, moved without change.
- Produces: `LeaderAction::VaultWikiSetup`, in the +vault group on `w`, label "set up wiki", id `vault.wiki_setup`.
- Produces: a leader route `Route::Job(LeaderJob::WikiSetup)` with the status text `"setting up wiki…"`.

- [ ] **Step 1: Write the failing tests.**
  - `setup_message` for `Created(vec!["a","b"])` gives `Wiki set up: created a, b.`
  - For `AlreadyAWiki` and `BrokenDeclaration`, it gives the two texts of the GUI function.
  - For `Err(t)`, it gives `t`.
  - The leader tree has a leaf on `v` then `w` that holds `VaultWikiSetup`.
  - The existing test that checks a route for every leaf covers the new leaf.
- [ ] **Step 2: Run the tests and make sure they fail.** Run `cargo test -p kimun-notes wiki_settings leader`.
- [ ] **Step 3: Move `wiki_setup_message` into `wiki_settings.rs` as `setup_message`.** Add the leaf to the enum, the id table, the label table, the tree, and the route. The GUI keeps compiling: the GUI function becomes a call to `setup_message`.
- [ ] **Step 4: Add the job in `tui/src/app_screen/editor.rs`.** Follow the `LeaderJob::Reindex` arm. The job calls `wiki_settings::setup_defaults` off the UI thread and flashes `setup_message`. After `Created`, it refreshes the file list as the reindex job does. A second press while the job runs does nothing. With no vault open, it flashes the no-workspace message.
- [ ] **Step 5: Run the tests and make sure they pass.** Add a test for the job that uses a fake workspace.

### Task 2: The terminal Wiki section

**Files:**
- Create: `tui/src/components/preferences/wiki_section.rs`
- Modify: `tui/src/components/preferences/mod.rs`, `tui/src/app_screen/preferences.rs`

**Interfaces:**
- Consumes: `wiki_settings::{WikiSettings, WikiDraft, Loaded, load, apply, report_lines}` and `AppTx`, `AppMessage` for async results.
- Produces: `PreferencesSection::Wiki` after `Server`, and `WikiSection` that implements `Component`.

- [ ] **Step 1: Write the failing tests** in the style of the other section tests, with a fake workspace for each `WikiState`:
  - the section shows the two-line explanation only for `NotAWiki`
  - the five fields hold the draft values for `Wiki`
  - Tab and Shift+Tab walk the five fields and the button
  - Enter on the button calls `apply` and shows `report_lines`
  - a result for another workspace is dropped
  - a `Broken` state shows the parse error in a bordered box with the reader words
  - with no vault, the fields are off and a line says why
  - unapplied edits stay after the user leaves the section and returns
  - a click on a field and on the button works
- [ ] **Step 2: Run the tests and make sure they fail.**
- [ ] **Step 3: Build the section.** Follow `IndexingSection` for the immediate action and `single_line_input` for the fields. Each field has a label and a one-line hint. The hint texts come from the GUI file `gui/src/workspace/preferences/wiki.rs`: copy the words so both apps say the same. Add the section to the sidebar, the section enum, and the screen field, after Server.
- [ ] **Step 4: Run the tests and make sure they pass.** Run `cargo test -p kimun-notes preferences`.

### Task 3: The GUI uses the leaf

**Files:**
- Modify: `gui/src/workspace/palette.rs`, `gui/src/workspace/palette_tests.rs`, and the file that launches leaves (`gui/src/workspace/config.rs` or the nearest owner).

- [ ] **Step 1: Update the tests first.** The palette lists "set up wiki" once, as a leaf with the chord. No row has `PaletteRun::WikiSetup`.
- [ ] **Step 2: Run the tests and make sure they fail.**
- [ ] **Step 3: Remove `PaletteRun::WikiSetup`, `SET_UP_WIKI`, and the special row.** Make the launch of `LeaderAction::VaultWikiSetup` call the existing `run_wiki_setup`. Keep the `index_rebuilt` call after `Created`.
- [ ] **Step 4: Run the tests and make sure they pass.** Run `cargo test -p kimun-gui palette preferences`.

### Task 4: Documents and the gates

**Files:**
- Modify: `docs/content/using-kimun/wiki.md` and `docs/content/using-kimun/keybindings.md`, which has the +vault list.
- Modify `CONTEXT.md` only for a new term.

- [ ] **Step 1: Add the terminal twin** of the section "In the desktop app" to `wiki.md`, with the chord `Ctrl+B v w` and, for the desktop app, `Ctrl+Shift+B v w`. Add the leaf to the keybindings page.
- [ ] **Step 2: Run the full gates.** All seven CI gates and the agent guidance check pass.
