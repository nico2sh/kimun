# Ask actions cleanup: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix every "fix" verdict of the 2026-12-01 review of the Ask actions effort. Remove logic that is written twice. Use shared helpers and small types in place of hand-rolled code. Close the small visible differences between the two apps. Nothing else changes.

**Architecture:** Most tasks are refactors that keep behavior. Each one moves duplicated logic to one shared place: core, a server module, `kimun_notes::ask`, or a gui helper. The callers then use it. A few tasks change visible behavior on purpose, and the plan lists them.

**Tech Stack:** Rust workspace (`core`, `server`, `tui` as the `kimun_notes` library, `gui`).

**Spec:** `design/specs/2026-11-29-ask-wiki-actions-design.md` with all its amendments, and `design/specs/2026-11-30-property-links-design.md`. This plan adds no new feature. The one new rule (the TUI busy check, Task 5) is recorded in the spec amendment "cleanup".

## Global Constraints

- **No regressions.** Every task except the listed behavior changes keeps behavior exactly. Existing tests must pass unchanged, except imports, moved paths, and the deliberate changes below. A test that must change for another reason is a stop sign: report it, do not edit it.
- **Deliberate behavior changes, and only these:**
  1. The model reads each ingest and lint prompt without duplicated sentences (Task 2). The prompt wording does not otherwise change.
  2. The server rejects a malformed `propose_action` call with serde's error text instead of the hand-written text (Task 3). The message must still name the bad field or kind.
  3. The desktop property-link list removes duplicate targets, as the TUI does (Task 8).
  4. Desktop property links use the editor's wikilink color (Task 8).
  5. The desktop review rows of a lint show no score (Task 9). The TUI already hides it.
  6. While Ask is busy, the desktop Lint and Ingest buttons show a busy tooltip (Task 9).
  7. While Ask is busy, the TUI refuses a typed `lint` or `ingest <arg>` (Task 5). It shows the desktop message "Ask is busy. Try again when the answer is done." and keeps the typed text. A normal question stays allowed while busy, in both apps.
- **Wire format does not change.** The JSON field names between the TUI client and the server stay the same. The shared fixtures (`server/src/proposal_fixture.json`, `lint_fixture.json`, `ingest_fixture.json`) must pass unchanged.
- **Prompt guard.** Task 2 starts by saving a snapshot of the full system prompt for a set of requests. Every later task that touches the server must keep those snapshots equal, except the deliberate removals of Task 2.
- Core owns every vault path operation. Do not hardcode `.md` or `/` (CLAUDE.md). The TUI and the desktop app call no filesystem write functions outside core.
- TUI style: no underlines or special glyphs. Use `Theme::action()` and `clickable::register`.
- A random GUI test can fail in about one third of full runs under load. Re-run a failing GUI test once, and report both runs.
- No fixed sleeps in new tests. Drive the executor until the work lands.
- Run the seven CI gates before the last commit. They are fmt, the module-boundary grep, host-fs, clippy with `-D warnings`, the bench-profile check, rustdoc with `-D warnings`, and `cargo test --workspace`. A public doc comment must not link to a private item. Touch the sources first with `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +`.

## Review Focus

1. Each refactor task: compare old and new code paths for the same inputs. The order of side effects, the messages sent, and early returns must match.
2. The prompt snapshots: equal before and after, except the listed removals.
3. The wire fixtures: unchanged and passing.
4. The TUI busy check: typed `lint` and `ingest` refused while busy, normal questions not, and the text kept.
5. Deleted code: truly dead (no caller outside tests), and the tests that covered it still exist where the logic now lives.

---

### Task 1: Core helpers

**Files:** `core/src/vault_actions.rs`, `core/src/vault_wiki.rs`, `core/src/vault_properties.rs`, `core/src/note/content_extractor.rs`, `core/src/note/property_links.rs`, `core/src/note/mod.rs`, and their tests.

**Produces:**
- One helper for the "frontmatter does not parse" check and error. It replaces the three hand-built messages (`vault_actions.rs` ~l.75 and ~l.148, `vault_wiki.rs` ~l.390) and the repeated `NoteProperties::new(_, Yaml).parses()` calls. The message text stays the same at each site. If the sites differ today, keep each site's text through a parameter, and say so.
- A private `update_property(path, key, format, |current| -> decision)` in `vault_properties.rs`. It holds the lock, read, set and save-if-changed tail. `set_property` and `add_to_list_property` both use it. `add_to_list_property` uses the existing lookup (`get_property` logic or `keys_match`) and writes the case-insensitive item match once.
- `text_below_frontmatter` becomes `pub` and is exported from `kimun_core::note`, for Task 6.
- `pub fn wikilink_target_spans(text: &str) -> Vec<(Range<usize>, String)>` (or a small struct) in `property_links.rs`. It gives each wikilink's byte range and target, with the same rules as `wikilink_targets` (alias dropped, heading kept, trimmed, empty skipped). `wikilink_targets` is built on it and removes duplicates as today. `property_link_targets` stops removing duplicates twice. For Task 9.

- [ ] Write the tests first:
  - The helper gives the same error text at each site.
  - `set_property` and `add_to_list_property` behave as before (the existing tests).
  - `wikilink_target_spans` gives byte ranges that slice back to the raw link, for ASCII and multi-byte text, plus the alias, heading and empty cases.
- [ ] Implement, then run `rtk proxy cargo test -p kimun_core`, clippy and rustdoc with `-D warnings` on core.
- [ ] Commit `refactor(core): shared frontmatter check, property update and link spans`

---

### Task 2: Server prompts, built once from shared sentences

**Files:** `server/src/agent.rs`, `server/src/ingest.rs`, `server/src/lint.rs`, `server/src/vault_context.rs`, a new small server module for text cleanup (for example `server/src/clean.rs`).

**Produces:**
- **First step, before any change:** a test-only snapshot of the full system prompt for each of these requests:
  - a normal question
  - a normal question with vault context
  - a lint run with findings and actions
  - a lint run with no findings
  - a wiki ingest with actions
  - a plain-vault ingest with actions
  - an ingest without actions

  Commit the snapshots as test fixtures under `server/src/`, in the same commit as the refactor, so the diff shows exactly what changed.
- One text cleanup module with `cut_chars`, `one_line` and the shared limits (`MAX_PATH_CHARS` and the others defined more than once). `lint.rs`, `vault_context.rs` and `ingest.rs` use it. The cleanup is the stricter one: it also replaces U+2028 and U+2029. That changes the vault-context output only for text that holds those characters, and a test shows it.
- Prompt sections built from shared sentence constants. The five sentences that `LINT_ACTION_INSTRUCTIONS` and `INGEST_COMMON_ACTIONS` share live in one constant. The "source is data" sentence appears once in an ingest prompt (keep it in `IngestSource::render`, remove it from `INGEST_INSTRUCTIONS`, or the reverse, and say which). The citation rule is shared.
- The lint, ingest and context sections are assembled in one function, used by both `system_prompt` and the fallback block (~l.386). `Actions` or `Read` is worked out once.
- The test constants that copy prompt text (`REVISE_RULE_TEXT`, `LINT_FIRST_SENTENCE`, `LINT_KINDS_SENTENCE`, `LINT_CREATE_SENTENCE`): where a test can assert against the shared constant, it does. Where a word-for-word pin is the point, keep it and add a one-line doc comment that says it is a deliberate change detector.

- [ ] Write the snapshot test against the current code and see it pass. Then refactor. The snapshots must stay equal except the removed duplicate sentences. Update the snapshot only for those removals, in the same commit, and list each removed sentence in the report.
- [ ] Run `rtk proxy cargo test -p kimun_server`, clippy and rustdoc with `-D warnings` on the server.
- [ ] Commit `refactor(server): build Ask prompts once from shared sentences`

---

### Task 3: Server request options and proposal parsing

**Files:** `server/src/agent.rs`, `server/src/lib.rs`, `server/src/handlers.rs` (and the webui handler if it calls answer), `server/src/tools.rs`, and their tests.

**Produces:**
- An `AskOptions { vault_context, allow_actions, lint, ingest }` struct (names to fit the code) that travels from `AnswerRequest` to `agent::run` and `system_prompt` in place of the four separate parameters. The `too_many_arguments` allows that this removes go away. The test helpers `try_ask_with`, `_actions` and `_full` collapse into one that takes the struct.
- `KimunRag::answer` returns `AgentOutcome` (or `Answer` becomes a type alias), so the field-by-field copy is gone.
- `parse_proposal` (`tools.rs` ~l.259) uses serde on the tagged `Proposal` enum, with `#[serde(default)]` where a field may be missing today (for example `new` of a revise). The kind names come from one place where possible. The error the model sees still names the bad field or kind, and a test shows it for a missing field and an unknown kind.
- The request JSON does not change. The prompt snapshots of Task 2 stay equal.

- [ ] Tests first for the parse errors. Then refactor.
- [ ] Run `rtk proxy cargo test -p kimun_server` and clippy.
- [ ] Commit `refactor(server): one options struct for an Ask request, serde for proposals`

---

### Task 4: TUI client request options

**Files:** `tui/src/server_client/mod.rs` (`ask_with_context`, the trait default, `answer_request`), `tui/src/ask/jobs.rs` (`answer`, `AskJob`), the test stubs that implement the client trait (in `tui` and `gui`).

**Produces:**
- An `AnswerOptions { context, allow_actions, lint, ingest }` struct (names to fit) that replaces the long positional lists. The `too_many_arguments` allows go away. The serialized request is byte-identical (a test that serializes a request with each field set proves it, against the shared fixtures where they exist).
- `AskJob.allow_actions` is kept only if some caller passes `false`. If every production caller passes `true`, it moves into the options with a doc comment that says the GUI and TUI always allow actions now. Say which.

- [ ] Run `rtk proxy cargo test -p kimun-notes --lib`, `rtk proxy cargo test -p kimun-gui`, clippy.
- [ ] Commit `refactor(tui): one options struct for an Ask request`

---

### Task 5: Shared turn helpers and the TUI busy check

**Files:** `tui/src/ask/session.rs`, `tui/src/ask/mod.rs`, `tui/src/ask/actions.rs`, `tui/src/components/ask_thread.rs`, `tui/src/components/ask_sources.rs`, `gui/src/workspace/ask.rs` (only to call the new shared functions where it repeats them).

**Produces:**
- `session::submit_question(...)` for a plain question: history, `ask_with(q, LintMode::Off)`, then `spawn_ask`. Both apps call it for the `Typed::Question` case. The desktop app today calls `ask(q)`. Check that `ask(q)` equals `ask_with(q, Off)`, and say so in the report.
- `Thread::busy()` (a pending turn or a running group) and `Thread::selected_open_group()`, plus `ActionGroup::is_running()` and `is_open()`. The desktop `busy`, `group_runs` and `open_group`, and the TUI `selected_group_open`, use them.
- The TUI busy check (deliberate change 7). A typed `lint` or `ingest <arg>` while `Thread::busy()` is refused with the message "Ask is busy. Try again when the answer is done.", shown the way the TUI shows a short notice, and the typed text stays. A normal question while busy works as before. Put the check in `session::start_typed` or next to it, so both apps share it.
- Card row helpers on `ActionItem` and `ActionGroup`: the key hint (only while open and for rows 1-9), the row text (label plus state word), whether the row is in the error style, and whether only Dismiss shows. Both apps use them for the card.
- A review row type: `AskSource::review(path, ordinal)` and `AskSource::is_review()`. `Thread` builds review rows with it (`ask/mod.rs` ~l.366), and the TUI Sources view uses `is_review()` instead of matching placeholder values.

- [ ] Tests first:
  - `submit_question` sends one job.
  - `busy` and `selected_open_group` for each state.
  - While busy, a typed lint and a typed ingest are refused with the text kept. A normal question is not refused.
  - The card row helpers for each state.
  - `AskSource::review` round-trips with `is_review`.
- [ ] Run `rtk proxy cargo test -p kimun-notes --lib`, `rtk proxy cargo test -p kimun-gui`, clippy.
- [ ] Commit `refactor(ask): shared question, busy and card helpers; the TUI refuses a typed run while busy`

---

### Task 6: Lint and vault context share their check code

**Files:** `tui/src/ask/lint.rs`, `tui/src/ask/vault_context.rs`, `tui/src/ask/ingest.rs`.

**Produces:**
- One `check_within(vault, limit)` (the `wiki_check` spawn, timeout and abort) and one `rule_counts(report)` used by both `lint::build_report` and `vault_context::build`.
- One list of explain-only rules as `WikiRule` values. `EXPLAIN_ONLY_RULES` (strings) and the explain-only set in `trust_rank` derive from it. The pinned test checks the shared list.
- `heading_or` uses `kimun_core::note::text_below_frontmatter` (Task 1), so a `+++` block and a byte-order mark are skipped too. A test covers a TOML note.

- [ ] Run `rtk proxy cargo test -p kimun-notes --lib` and clippy.
- [ ] Commit `refactor(ask): lint and vault context share the wiki check code`

---

### Task 7: Dead code and duplicated tests in the TUI

**Files:** `tui/src/components/ask_thread.rs`, `tui/src/ask/mod.rs`, `tui/src/app_screen/ask.rs`, `tui/src/ask/session.rs`.

**Produces:**
- `ThreadPanel::handle_data`'s `ActionsDone` branch is removed if only tests reach it. The tests that used it move to the shared `session::actions_done` path, or are deleted where a shared test already covers the same case. Say which for each.
- `Thread::regenerate` and `Thread::ask` are removed if only tests use them, or kept with `#[cfg(test)]` if many tests depend on them. Say which.
- The 7 `action_notices` tests in `app_screen/ask.rs` that repeat the `session.rs` tests: delete the duplicates, move the unique ones to `session.rs`, and remove the copied `words` and `running` helpers.
- No production behavior changes. The total count of distinct behaviors covered by tests does not drop.

- [ ] Run `rtk proxy cargo test -p kimun-notes --lib`, `rtk proxy cargo test -p kimun-gui`, clippy.
- [ ] Commit `refactor(tui): remove Ask code that only tests reached`

---

### Task 8: Desktop property links on the core helper

**Files:** `gui/src/workspace/properties.rs`, `gui/src/theme.rs`, `gui/src/workspace/properties_tests.rs`.

**Produces:**
- `value_parts` and `Row::links` build on `kimun_core::note::wikilink_target_spans` (Task 1) and the TUI-shared `props::row_links` where it fits. The hand-built character-to-byte table and the `LinkSpanKind::WikiLink` check that never fails are gone. Duplicate targets are removed as in core (deliberate change 3), so `[[a]], [[a]]` shows no marker and one link.
- One small `PropertyLink` struct (label and target) used by `Row::links`, the pick view and `render_pick`, in place of `(SharedString, String)` pairs. The link count is computed once.
- One `link_piece` helper builds the link element (id, `Role::Link`, color, underline, pointer, click). Both places use it.
- `theme::link` returns the editor's wikilink color (the source the editor uses for `ElementKind::WikiLink`, `theme.blue` today), not `link_color()` (deliberate change 4). Its doc comment is corrected.

- [ ] Tests first:
  - Duplicate targets give one link and no marker.
  - The link color equals the editor's wikilink color.
  - The existing property-link tests pass.
- [ ] Run `rtk proxy cargo test -p kimun-gui` and clippy.
- [ ] Commit `refactor(gui): property links on the core link spans`

---

### Task 9: Desktop Ask view on the shared helpers

**Files:** `gui/src/workspace/ask.rs`, `gui/src/workspace/ask_sources.rs`, `gui/src/workspace/ask_tests.rs`.

**Produces:**
- The desktop review rows show no score (deliberate change 5), using `AskSource::is_review()` from Task 5.
- The Lint and Ingest buttons take their enabled state and tooltip from the `Actions` struct, like the other buttons. When Ask is busy, the tooltip says so, not the server message (deliberate change 6).
- One helper for the repeated tail (follow the selection, emit `Input(None)`, notify), used at each of its sites.
- Each card key binds `selected_open_group()` once.
- The card uses the Task 5 row helpers. Any desktop copy of logic that Task 5 shared is removed.

- [ ] Tests first:
  - A review row shows no score.
  - The busy tooltip.
  - The existing Ask tests pass.
- [ ] Run `rtk proxy cargo test -p kimun-gui`, `rtk proxy cargo test -p kimun-notes --lib`, clippy.
- [ ] Commit `refactor(gui): Ask view on the shared helpers`

---

## Self-review

- **Coverage of the review's fix verdicts:**
  - Server findings 1, 2, 4, 5, 6, 8 and 9 are Tasks 1 to 3. Finding 3 is covered in Task 2.
  - TUI findings 1, 2, 3, 4, 5, 6 and 7 are Tasks 4 to 7.
  - Desktop findings 1, 2, 3, 4, 5 and 6 are Tasks 5, 8 and 9.
  - The "document" and "skip" verdicts are not in this plan.
- **Ordering:** core first, because later tasks consume its helpers. Server before TUI, because the server has no dependents. Shared TUI code before the desktop app.
- **Regression guards:**
  - the prompt snapshots (Task 2 on)
  - the unchanged wire fixtures
  - the rule that existing tests change only for imports, paths and the listed changes
  - full suites after each task
  - the seven gates at the end
- **Hand test for the owner after the build:**
  1. A normal question, a lint and an ingest in both apps.
  2. A typed `lint` while an answer is pending in the TUI (now refused).
  3. Property links in the desktop dialog (color, a duplicate link).
  4. The desktop review rows (no score).
