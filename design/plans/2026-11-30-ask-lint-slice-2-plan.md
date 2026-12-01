# Ask lint, slice 2: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The user starts a "lint" run in the TUI Ask view. The client runs `wiki check`, sends a capped fresh report with the question, and the model explains the findings and proposes fixes for three rules as the existing proposal card.

**Architecture:** A new optional request field `lint` carries a grouped report with the message of each finding. The server adds a lint section to the prompt and uses `lint` in place of the cached `vault_context.check`. The TUI builds the report in a new module, starts a lint turn from a leader leaf or from the typed word `lint`, and reuses the slice 1 card for fixes.

**Tech Stack:** Rust workspace (`core`, `server`, `tui`, `gui`), serde JSON, ratatui, tokio.

**Spec:** `design/specs/2026-11-29-ask-wiki-actions-design.md`, section "Amendment, 2026-11-30: lint decisions (slice 2)". Read decision 7 and the amendment together. The slice 1 plan is `design/plans/2026-11-29-ask-wiki-actions-slice-1-plan.md`. ADR 0067 is in `adr/` of the main checkout.

## Global Constraints

- The server never reads or writes the vault (ADR 0018). The tool loop gets no client-run tools (ADR 0065). The report travels in the request, like the vault context.
- The request field is `lint`, optional. An older server ignores it. The field is omitted from the request when there is no lint run.
- Caps: counts for every rule, at most 10 findings for each rule, at most 50 findings in total, a message cut to 300 characters, a path cut to 500 characters. The report holds `left_out`, the number of findings that did not fit.
- `wiki check` runs fresh for every lint run, off the UI thread, with a limit of 30 seconds. A timeout or a failure fails the turn with a plain message and sends nothing to the model.
- The model proposes fixes only for `missing_property`, `orphan`, and `unresolved_link`. For every other rule it only explains. It never sets `updated` to clear `stale_page`. The answer says that there is no whole-vault scan for contradictions.
- When `lint` is present, the server ignores `vault_context.check` in the prompt. The declaration and the schema text stay.
- The question text sent to the server for a lint turn is a fixed instruction that tells the model to use the lint report and to say that the server cannot lint if it received none.
- The typed word `lint` (trimmed, any case) starts a lint run only in a vault with a wiki declaration. In a vault without one, it is a normal question. The leader leaf in a vault without a wiki fails the turn with the message `This vault has no wiki. Lint needs a wiki.`
- Regenerating a lint turn runs a fresh check and sends a fresh report.
- The GUI is untouched in behavior. It shares the Ask types, so it must keep compiling. It passes no lint run.
- Vault paths use `VaultPath`. Do not hardcode `.md` or `/`. The TUI calls no filesystem write functions (`.github/scripts/check-host-fs.py`).
- TUI style: no underlines and no special glyphs.
- Run the seven CI gates from the project memory before the last commit of the plan: fmt, the module-boundary grep, host-fs, clippy with `-D warnings`, the bench-profile check, rustdoc with `-D warnings`, and `cargo test --workspace`. Touch the sources first so that clippy and rustdoc really re-run.

## Review Focus

1. A wiki with zero findings. Expected: the report is empty, the model says that the wiki is clean, and it proposes nothing.
2. A vault without a wiki and the typed word `lint`. Expected: a normal question, no check, no error.
3. `wiki check` takes more than 30 seconds. Expected: the turn fails with a plain message and the model is never called.
4. A finding with a very long message or a path with odd characters (quotes, newlines, unicode). Expected: cut to the caps, still valid JSON, no broken prompt.
5. An older server that ignores `lint`. Expected: the fixed question makes the model say that it received no lint report, and it invents no findings.
6. Regenerating a lint turn, and asking a normal question after a lint turn. Expected: regenerate sends a fresh report. The later question carries the lint turn as history text only, with no report.

---

### Task 1: Server lint report type, caps, and render

**Files:**
- Create: `server/src/lint.rs`
- Modify: `server/src/lib.rs` (add `mod lint;`)
- Test: inline in `server/src/lint.rs`

**Interfaces:**
- Consumes: `RuleCount` from `server/src/vault_context.rs`.
- Produces:
  - `pub const MAX_PER_RULE: usize = 10; pub const MAX_TOTAL: usize = 50; pub const MAX_MESSAGE_CHARS: usize = 300; pub const MAX_PATH_CHARS: usize = 500;`
  - `#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)] pub struct LintFinding { pub rule: String, pub severity: String, pub path: String, pub message: String }`
  - `#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)] pub struct LintReport { #[serde(default)] pub notes_checked: usize, #[serde(default)] pub counts: Vec<RuleCount>, #[serde(default)] pub findings: Vec<LintFinding>, #[serde(default)] pub left_out: usize }`
  - `impl LintReport { pub fn capped(self) -> LintReport; pub fn render(&self) -> String }`. `capped` enforces the caps again (the server trusts no client), cuts each message and path on a character boundary, and adds the findings it drops to `left_out`. `render` returns the text block for the prompt: a line with `notes_checked`, one `rule: count` line for each rule, one line for each finding as `rule path (severity): message`, and a line `left out: N findings` when `left_out > 0`.

- [ ] **Step 1: Write the failing tests.**
  - `capped_keeps_at_most_ten_findings_for_each_rule_and_fifty_in_total` (60 findings over 3 rules, expect the per-rule and total caps, and the exact `left_out`).
  - `capped_keeps_the_order_of_the_findings`.
  - `capped_cuts_a_long_message_on_a_character_boundary` (a message of 400 unicode characters, expect 300 characters and no panic).
  - `render_lists_counts_findings_and_what_was_left_out`.
  - `render_of_an_empty_report_says_there_are_no_findings` (the text must name `notes_checked` and say that nothing was found).
  - `a_report_parses_when_fields_are_missing` (an empty JSON object parses to the default).
- [ ] **Step 2: Run** `cargo test -p kimun_server lint::` and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces. Keep the order of the input. Count `left_out` as the input findings minus the kept ones, plus the `left_out` the client sent.
- [ ] **Step 4: Run** `cargo test -p kimun_server lint::` and make sure that they pass. Run `cargo clippy -p kimun_server --all-targets -- -D warnings`.
- [ ] **Step 5: Commit** `feat(server): the lint report type with its caps`

---

### Task 2: Server request field, prompt section, and both answer paths

**Files:**
- Modify: `server/src/handlers.rs` (`AnswerRequest`), `server/src/agent.rs` (`run`, `system_prompt`, the single-pass fallback), `server/src/lib.rs` (`KimunRag::answer` if it forwards arguments)
- Test: `server/src/agent.rs` tests with `FakeLlm`, `server/src/handlers.rs` request tests

**Interfaces:**
- Consumes: Task 1 (`LintReport`, `capped`, `render`).
- Produces:
  - `AnswerRequest.lint: Option<LintReport>` with `#[serde(default)]`.
  - `agent::run(..., lint: Option<&LintReport>, ...)`, placed after `allow_actions`.
  - A lint section in the system prompt when `lint` is present. When present, `vault_context.check` is left out of the prompt. The declaration and the schema text stay.

- [ ] **Step 1: Write the failing tests.**
  - `answer_request_defaults_lint_to_none`.
  - `a_lint_report_puts_a_lint_section_in_the_prompt` (assert the findings text and the rule instructions are in the system prompt the `FakeLlm` saw).
  - `with_a_lint_report_the_cached_check_summary_is_left_out` (give both a `vault_context.check` finding and a lint finding, and assert that only the lint finding is in the prompt).
  - `without_a_lint_report_the_prompt_is_unchanged` (compare with the slice 1 prompt).
  - `the_lint_prompt_names_the_three_fixable_rules_and_forbids_updated_for_stale_page` (assert the exact rule names `missing_property`, `orphan`, `unresolved_link`, and a sentence that says to only explain every other rule and never to set `updated` to clear `stale_page`).
  - `the_lint_prompt_says_there_is_no_whole_vault_scan`.
  - `the_single_pass_fallback_carries_the_lint_report` (the fallback block holds the findings).
  - `an_oversized_lint_report_is_capped_by_the_server`.
- [ ] **Step 2: Run** `cargo test -p kimun_server` and make sure that the new tests fail.
- [ ] **Step 3: Implement.** The lint section is fixed text plus `report.render()`. The fixed text tells the model: explain each finding group in plain words, read the pages that the findings name with `read_note` when it needs more, mention a contradiction or a stale claim only if it sees one in a page it read, propose a fix only for the three rules and only through `propose_action`, only explain every other rule, say how many findings were left out, say that it did not scan the whole vault for contradictions, and say that the wiki is clean when the report has no findings. Keep the citation rules and the server rules above the schema text. Update every caller of `agent::run` and every test call.
- [ ] **Step 4: Run** `cargo test -p kimun_server` and make sure that everything passes. Run clippy with `-D warnings`.
- [ ] **Step 5: Commit** `feat(server): lint reports reach the model on both answer paths`

---

### Task 3: TUI lint wire type and the lint report builder

**Files:**
- Create: `tui/src/ask/lint.rs`
- Modify: `tui/src/ask/mod.rs` (add `pub mod lint;`), `tui/src/server_client/dto.rs` (`LintReport`, `LintFinding`, `QueryRequest.lint`), `tui/src/server_client/mod.rs` (`ask_with_context` and the stub trait method take `lint: Option<&LintReport>`), `server/src/lint_fixture.json` (new shared fixture, like `proposal_fixture.json`)
- Test: inline in `tui/src/ask/lint.rs` and `dto.rs`, plus a server test that reads the same fixture

**Interfaces:**
- Consumes: `kimun_core` `wiki_check`, `WikiReport`, `WikiFinding { rule, severity, path, message }`, `WikiRule::as_str()`.
- Produces:
  - In `dto.rs`: `LintFinding` and `LintReport` with the same fields and serde defaults as the server types. `QueryRequest.lint: Option<LintReport>` with `skip_serializing_if = "Option::is_none"`.
  - `ServerClient::ask_with_context(&self, query, history, context_size, context, allow_actions, lint: Option<&LintReport>)` and the same change on the stub trait method.
  - In `tui/src/ask/lint.rs`:
    - `pub const LINT_LIMIT: Duration = Duration::from_secs(30);`
    - `pub const LINT_TITLE: &str = "Lint wiki";`
    - `pub const LINT_QUESTION: &str` (the fixed instruction from the Global Constraints).
    - `pub fn is_lint_word(text: &str) -> bool` (trimmed, case-insensitive, exactly `lint`).
    - `pub enum LintError { NoWiki, TimedOut, Failed(String) }` with `Display` giving plain messages: `This vault has no wiki. Lint needs a wiki.`, `The wiki check took longer than 30 seconds, so Kimün stopped it. Try again.`, and `The wiki check failed: <reason>`.
    - `pub fn summarize(report: &WikiReport) -> LintReport` (pure: counts for every rule in the order of first appearance, then at most 10 findings per rule and 50 in total in report order, messages cut to 300 characters on a character boundary, `left_out` counted).
    - `pub async fn build_report(vault: &NoteVault, limit: Duration) -> Result<LintReport, LintError>` (returns `NoWiki` when `wiki_declaration` is `None`, runs `wiki_check` in a spawned task under `tokio::time::timeout`, and maps the errors).

- [ ] **Step 1: Write the failing tests.**
  - Pure: `summarize_caps_per_rule_and_in_total_and_counts_left_out`, `summarize_cuts_a_long_message_on_a_character_boundary`, `summarize_of_a_clean_report_is_empty_with_notes_checked`, `is_lint_word_accepts_any_case_and_surrounding_spaces_and_nothing_else` (`lint`, ` Lint `, `LINT` yes; `lint the wiki`, `linting`, empty no).
  - Wire: `query_request_omits_lint_when_none`, `query_request_carries_lint_when_set`, `the_lint_fixture_parses_on_both_sides` (the server test and the TUI test read `server/src/lint_fixture.json`; a field renamed on one side only must fail one of them).
  - Builder with a temp vault: `build_report_without_a_wiki_is_no_wiki`, `build_report_finds_an_orphan_in_a_wiki_vault` (create a declared wiki with one orphan page and assert the finding with its message), `build_report_times_out` (use a limit of zero or a stub that sleeps, and assert `TimedOut`).
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib ask::lint` and `cargo test -p kimun_server lint` and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces. Reuse the wiki test helpers of `core/src/tests/` or `tui/src/ask/vault_context.rs` tests to build a wiki vault. Update every caller and stub of `ask_with_context` in `tui/` and `gui/` (the GUI passes `None`).
- [ ] **Step 4: Run** `cargo test -p kimun-notes --lib`, `cargo test -p kimun-gui`, and clippy with `-D warnings`.
- [ ] **Step 5: Commit** `feat(tui): the lint report builder and the lint wire type`

---

### Task 4: Refactor `jobs::ask` to take one job struct

**Files:**
- Modify: `tui/src/ask/jobs.rs`, `tui/src/components/ask_thread.rs` (`spawn_ask`), `gui/src/workspace/ask.rs` (`spawn_ask`), every test call
- Test: existing `jobs.rs` tests, adapted

**Interfaces:**
- Produces: `pub struct AskJob { pub client: Arc<RagClient>, pub vault: Option<Arc<NoteVault>>, pub slot: Arc<ContextSlot>, pub question: String, pub history: Vec<(String, String)>, pub turn_id: u64, pub allow_actions: bool, pub lint: LintMode, pub tx: AppTx }`, `#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub enum LintMode { Off, Typed, Command }`, and `pub async fn ask(job: AskJob)` replacing the eight-argument function. Remove the `#[allow(clippy::too_many_arguments)]`.

- [ ] **Step 1: Make sure that the existing job tests pass** (`cargo test -p kimun-notes --lib ask::jobs`) before the change. Record the count.
- [ ] **Step 2: Refactor.** This is a pure refactor: no behavior change. `lint` is `LintMode::Off` at every call site in this task. The GUI call site passes `allow_actions: false` and `LintMode::Off` as before.
- [ ] **Step 3: Run** the same tests, `cargo test -p kimun-gui`, and clippy with `-D warnings`. The counts must match Step 1.
- [ ] **Step 4: Commit** `refactor(tui): Ask jobs take one job struct`

---

### Task 5: The lint turn

**Files:**
- Modify: `tui/src/ask/jobs.rs` (lint path in `ask`), `tui/src/ask/mod.rs` (`Turn.lint: LintMode`, `Thread::ask_lint`, `regenerate` keeps the mode), `tui/src/components/ask_thread.rs` (`submit` uses `is_lint_word`, new `submit_lint`)
- Test: `tui/src/ask/jobs.rs`, `tui/src/ask/mod.rs`, `tui/src/components/ask_thread.rs`

**Interfaces:**
- Consumes: Task 3 (`build_report`, `LINT_LIMIT`, `LINT_TITLE`, `LINT_QUESTION`, `is_lint_word`, `LintError`) and Task 4 (`AskJob`, `LintMode`).
- Produces:
  - `Turn.lint: LintMode` (default `Off`).
  - `Thread::ask_lint(&mut self) -> u64` (starts a turn with the question `LINT_TITLE` and mode `Command`, same return as `Thread::ask`).
  - `ThreadPanel::submit_lint(&mut self, tx: &AppTx)`, used by the leaf in Task 6.
  - Job behavior in `jobs::ask`:
    - `Off`: as before.
    - `Typed`: if the vault has no wiki declaration, run the normal question with the typed text. Otherwise build the report and send `LINT_QUESTION` with the report.
    - `Command`: build the report. On `Err(e)`, fail the turn with `e.to_string()` and do not call the server. On `Ok`, send `LINT_QUESTION` with the report.
  - The turn keeps the question the user sees (`lint` or `Lint wiki`). History for later turns carries that text and the answer only, never the report.
  - `regenerate` starts a job with the turn's own `LintMode`, so the check runs fresh.

- [ ] **Step 1: Write the failing tests.**
  - Jobs (stub client that records its arguments): `a_command_lint_turn_sends_the_fixed_question_and_the_report`, `a_command_lint_turn_in_a_vault_without_a_wiki_fails_the_turn_and_never_calls_the_server`, `a_typed_lint_in_a_vault_without_a_wiki_is_a_normal_question` (the stub sees the typed text and no report), `a_typed_lint_in_a_wiki_vault_sends_the_report`, `a_timed_out_check_fails_the_turn_with_the_plain_message`, `an_empty_report_is_still_sent`.
  - State: `ask_lint_creates_a_turn_titled_lint_wiki_with_command_mode`, `regenerate_keeps_the_lint_mode`, `history_for_the_next_question_holds_no_report`.
  - Panel: `typing_the_word_lint_starts_a_typed_lint_turn`, `typing_a_longer_sentence_with_lint_is_a_normal_question`.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib ask::` and `cargo test -p kimun-notes --lib components::ask_thread` and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces. The job decides about the wiki, because the check is asynchronous.
- [ ] **Step 4: Run** `cargo test -p kimun-notes --lib`, `cargo test -p kimun-gui`, and clippy with `-D warnings`.
- [ ] **Step 5: Commit** `feat(tui): the Ask lint turn`

---

### Task 6: The leader leaf and the palette entry

**Files:**
- Modify: `tui/src/keys/leader.rs` (`LeaderAction::AskLint`, `ALL`, `id`, `default_label`, the `+ask` group), `tui/src/logic/leader_route.rs` (`AskStep::Lint` and the route), `tui/src/app_screen/editor.rs` (`perform_ask_step`)
- Test: the leaf-count and route tests in those files

**Interfaces:**
- Produces: `LeaderAction::AskLint` with id `ask.lint`, label `lint wiki`, a leaf under `+ask`, an `AskStep::Lint` route, and a handler that opens the Ask workspace and calls `ThreadPanel::submit_lint`. The palette lists it automatically.

- [ ] **Step 1: Write the failing tests.** `the_ask_group_has_a_lint_wiki_leaf`, `the_lint_leaf_routes_to_the_lint_step`, `the_palette_lists_lint_wiki`, and update the tests that count the leaves and the size of `ALL`. `performing_the_lint_step_starts_a_lint_turn` (in the screen test style of `editor.rs`, with a stub client).
- [ ] **Step 2: Run** the tests and make sure that the new ones fail.
- [ ] **Step 3: Implement** as in Interfaces. Pick the leaf key by the free keys in the `+ask` group, and say which key you took in the report. If the server has no LLM, follow what the other `+ask` leaves do.
- [ ] **Step 4: Run** `cargo test -p kimun-notes --lib` and clippy with `-D warnings`.
- [ ] **Step 5: Commit** `feat(tui): the lint wiki leaf and palette entry`

---

### Task 7: Docs, glossary, and ADR

**Files:**
- Modify: `CONTEXT.md` (new term **Lint run**), `docs/content/using-kimun/wiki.md` and `docs/content/using-kimun/server.md` (how to lint, what it shows, which fixes it proposes)
- Modify (outside this git tree, never staged): `design/adr/0067-the-ask-model-proposes-and-the-app-executes-after-confirmation.md` in the main checkout

- [ ] **Step 1: Update `CONTEXT.md`.** Add **Lint run**: one fresh `wiki check` that the client sends with a question. Use the format of the neighbor entries. Add `_Avoid_` for "lint tool" (the model gets no tool, the report travels in the request).
- [ ] **Step 2: Update the docs for end users.** Say how to start it (the leaf `lint wiki` or the word `lint`), that it needs a wiki and the server, what the answer holds, that only three kinds of problems get a fix card (missing property, page with no links to it, link to a missing page), that other problems are only explained, that there is no whole-vault scan for contradictions, that a long report is cut and the answer says how many were left out, and that the user fixes some and runs lint again to see more. No internal names, no ADR numbers in `docs/`.
- [ ] **Step 3: Amend ADR 0067** with a dated amendment: read-only facts for a lint run travel in a new request field `lint`, so the cached `check` summary stays small and the tool loop stays unchanged (ADR 0065); the caps; the 30 second limit; the three fix rules; and that the GUI waits for one later slice.
- [ ] **Step 4: Run** `cd docs && zola build && zola check` and make sure that they pass.
- [ ] **Step 5: Commit** `docs: Ask lint`. Do not add the ADR to the commit.

---

## Self-review

- Spec coverage: amendment decisions 1 and 8 are Tasks 1 and 2, decisions 2 and 3 are Tasks 1 and 3, decision 4 is Task 2 (the prompt), decision 5 is Tasks 5 and 6, decisions 6 and 7 need no code (the GUI and the trail wait). The rulings (regenerate, the fixed question, `lint` over `check`) are Tasks 5, 3, and 2.
- Unknowns that the implementer settles in code: the free leaf key in `+ask`, the wiki test helpers to reuse, and whether `KimunRag::answer` forwards arguments (Task 2).
- Names are consistent across tasks: `LintReport`, `LintFinding`, `RuleCount`, `LintMode { Off, Typed, Command }`, `AskJob`, `LintError`, `build_report`, `summarize`, `is_lint_word`, `LINT_TITLE`, `LINT_QUESTION`, `LINT_LIMIT`, `LeaderAction::AskLint`, `AskStep::Lint`.
- Known weak spot: no test can show how a real model reacts to the lint prompt. The plan ends with a hand test for the user: run lint on a wiki with an orphan page and a page that lacks a required property, and read the answer and the cards.
