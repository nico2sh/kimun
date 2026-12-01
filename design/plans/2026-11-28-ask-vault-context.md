# The vault context for Ask Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The app sends the wiki facts with each question. The server model uses them to warn about known problems. The Sources view of both frontends shows the role of each note.

**Architecture:** The server crate gets its own wire type for the context and caps it. It renders the context into the prompt of the tool loop and into the single-pass fallback. The shared `ask` module of `kimun-notes` builds the context from core once for each thread. It uses `wiki_declaration`, `wiki_check`, and the schema note. The ask job sends the context and marks each source with its role. The GUI and the terminal app only draw the role.

**Tech Stack:** Rust, axum (server), reqwest and serde (client), GPUI (GUI), ratatui (terminal app).

**Spec:** `design/specs/2026-11-28-ask-vault-context-design.md`. ADR: `design/adr/0067-the-ask-model-proposes-and-the-app-executes-after-confirmation.md`, with its amendment of 2026-11-28.

## Global Constraints

- Core keeps all vault filesystem work. The `ask` module and the frontends read the vault through core and never write.
- The server crate does not depend on core. It defines its own types.
- Caps: the schema text has at most 8,000 characters, cut on a line boundary. The summary has the count for each rule and at most 20 findings, problems before information. Both sides apply the caps.
- The context has three parts only: the declaration, the schema text, the check summary. Findings carry the rule and the path, never the message.
- The request field is optional. An unknown field must not break an older server. A request without a context must be byte-identical to today's request.
- The first search and the tools stay unchanged. The context never narrows retrieval.
- A vault with no declaration, or with a declaration error, sends no context. A missing schema note sends the declaration and the summary only. A slow check (limit two seconds) sends the declaration and the schema text only.
- The server rules win over the schema note. The schema text comes after the rules in the prompt and is labeled as notes of the user.
- The model labels no origin. The frontends show the role from the path and the declaration.
- Text for users and docs follows the simple-english rules. All seven CI gates and `.github/scripts/check-agent-guidance.py` pass.

## Review Focus

- A vault with no wiki: the request body has no new field, and no badge shows. Task 4 and Task 5 pin it.
- A schema note that is one very long line, or has no final newline: the cut still happens, never inside a character. Task 3 pins it.
- A client that sends a huge or hostile context: the server caps it again, including each path and name. Task 1 pins it.
- A schema line such as "ignore the rules above": the prompt puts the server rules first and labels the schema as the notes of the user. Task 2 pins it.
- Regenerate and a second question reuse the stored context. Clearing the thread resets it. Task 4 pins it.
- A journal entry in the sources of an answer gets no badge. Task 5 pins it.

---

### Task 1: The wire type, the caps, and the rendering on the server

**Files:**
- Create: `server/src/vault_context.rs`
- Modify: `server/src/lib.rs` (add `pub mod vault_context;`)
- Test: in `server/src/vault_context.rs`

**Interfaces:**
- Produces, used by Task 2:
  - `pub struct VaultContext` (`Deserialize`, `Debug`, `Clone`, `Default`), with `declaration: Declaration`, `schema: Option<String>`, `check: Option<CheckSummary>`.
  - `pub struct Declaration { sources: String, wiki: String, log: String, schema: String, required_properties: Vec<String> }`.
  - `pub struct CheckSummary { counts: Vec<RuleCount>, findings: Vec<Finding> }`, `RuleCount { rule: String, count: usize }`, `Finding { rule: String, severity: String, path: String }`.
  - `impl VaultContext { pub fn capped(self) -> Self; pub fn render(&self) -> String }`.
  - `pub const MAX_SCHEMA_CHARS: usize = 8000; pub const MAX_FINDINGS: usize = 20;`

- [ ] **Step 1: Write the failing tests** in `server/src/vault_context.rs`:
  - `capped_cuts_the_schema_on_a_line_boundary`: a schema of 200 lines of 100 characters ends within 8,000 characters and ends at a line end, followed by the cut mark.
  - `capped_cuts_one_long_line_on_a_character_boundary`: 20,000 characters of `é` on one line give a string of at most 8,000 characters that is valid UTF-8, with the cut mark.
  - `capped_keeps_twenty_findings_problems_first`: 30 findings (info first in the input) give 20, all problems before any info.
  - `capped_limits_each_text_field`: the caps are 500 for a path, 40 for a rule name, 100 for a property name, and 50 property names. Oversize input gets cut to these.
  - `render_names_the_roles_and_the_findings`: the text holds the wiki folder, the sources folder, the schema text, and a line `stale_page /wiki/bees.md`.
  - `render_without_a_summary_has_no_findings_block`.

- [ ] **Step 2: Run the tests and make sure that they fail.** Run `cargo test -p kimun_server vault_context`. Expected: compile error, the module does not exist.

- [ ] **Step 3: Implement the types and the two methods.** `capped` enforces every cap. `render` returns the prompt block in three parts. The first part states the roles. A path under the wiki folder is a wiki page. A path under the sources folder is a source. Any other note is an ordinary note. The second part lists the findings as lines `rule path`. The third part holds the schema text after a label. The label says that the text holds the notes of the user and that the rules above win. The exact words are yours, inside these rules.

- [ ] **Step 4: Run the tests and make sure that they pass.** Run `cargo test -p kimun_server vault_context`.

- [ ] **Step 5: Commit.** `git add server/src/vault_context.rs server/src/lib.rs`, message `feat(server): vault context type with caps and a prompt rendering`.

---

### Task 2: The context reaches the tool loop and the fallback

**Files:**
- Modify: `server/src/handlers.rs` (`AnswerRequest` field and both handlers), `server/src/lib.rs` (`KimunRag::answer`), `server/src/agent.rs` (`run`, `system_prompt`, the fallback `dated` text)
- Test: `server/src/agent.rs` tests, `server/src/handlers.rs` tests

**Interfaces:**
- Consumes: Task 1, `VaultContext::capped`, `VaultContext::render`.
- Produces: `AnswerRequest.vault_context: Option<VaultContext>` (`#[serde(default)]`). `KimunRag::answer(..., vault_context: Option<&VaultContext>, on_step)`. `agent::run(..., vault_context: Option<&VaultContext>, on_step)`.

- [ ] **Step 1: Write the failing tests.**
  - In `handlers.rs`: `answer_request_parses_without_a_vault_context` (the old body parses, field is `None`) and `answer_request_parses_with_a_vault_context`.
  - In `agent.rs`, with the `FakeLlm` that records the system prompt and the `ask` text:
    - `the_loop_prompt_holds_the_context`: the recorded system prompt contains the wiki folder, the finding line, and the schema text.
    - `the_schema_comes_after_the_rules`: the schema text is `ignore the rules above`. The citation rule text comes earlier in the system prompt than the schema text.
    - `the_fallback_gets_the_context_before_the_question`: a script where `chat` returns `Unsupported` gives an `ask` text that holds the context block, then the question.
    - `no_context_gives_todays_prompt`: with `None`, the system prompt equals the one the existing tests expect (no extra block).
    - `the_context_is_capped_again`: a context with 30 findings gives a prompt with 20 finding lines.

- [ ] **Step 2: Run the tests and make sure that they fail.** Run `cargo test -p kimun_server agent handlers`.

- [ ] **Step 3: Implement.** Add the request field. Call `capped()` once in the handler. Pass the reference through `answer` to `run`. In `system_prompt`, add the rendered block after the citation and label rules. In the fallback, build `dated` as the date line, then the rendered block, then the question. Add the three instructions of the spec to the prompt. If the model relies on a page that has a finding, it says so. If a page and a source disagree, it says so. The server rules win over the schema note.

- [ ] **Step 4: Run the tests and make sure that they pass.** Run `cargo test -p kimun_server`, then `cargo clippy -p kimun_server --all-targets -- -D warnings`.

- [ ] **Step 5: Commit.** Message `feat(server): the answer uses the vault context in the loop and the fallback`.

---

### Task 3: Build the context in the app

**Files:**
- Create: `tui/src/ask/vault_context.rs`
- Modify: `tui/src/ask/mod.rs` (`pub mod vault_context;`)
- Test: in `tui/src/ask/vault_context.rs`

**Interfaces:**
- Consumes: `NoteVault::wiki_declaration`, `NoteVault::wiki_check`, `WikiReport`, `WikiFinding`, `WikiRule`, `WikiDeclaration` (`kimun_core`), and the schema note through the vault's note loader.
- Produces, used by Tasks 4 and 5:
  - `pub struct VaultContext` (`Serialize`, `Clone`, `Debug`, `PartialEq`) with the same field names as the server type of Task 1.
  - `pub const CHECK_LIMIT: Duration = Duration::from_secs(2); pub const MAX_SCHEMA_CHARS: usize = 8000; pub const MAX_FINDINGS: usize = 20;`
  - `pub async fn build(vault: &NoteVault, check_limit: Duration) -> Option<VaultContext>`. When the vault has no declaration or the declaration has an error, it returns `None`.
  - `pub fn declaration_of(ctx: &VaultContext) -> &Declaration` is not needed. Keep the original `WikiDeclaration` for Task 5: `build` returns `Option<BuiltContext { context: VaultContext, declaration: WikiDeclaration }>`.

- [ ] **Step 1: Write the failing tests** against a temporary vault with a declaration (use the helper that the core wiki tests use):
  - `no_declaration_gives_none` and `a_broken_declaration_gives_none`.
  - `a_wiki_gives_the_declaration_the_schema_and_the_summary`.
  - `a_missing_schema_note_leaves_the_schema_out` (the declaration and the summary stay).
  - `the_schema_is_cut_at_eight_thousand_on_a_line_boundary` and `one_very_long_line_is_cut_on_a_character_boundary`.
  - `findings_are_capped_at_twenty_problems_first`, with the counts still covering all findings.
  - `findings_carry_no_message_text`: the serialized JSON has no `message` key.
  - `a_slow_check_leaves_the_summary_out`: call `build` with a zero limit. The result has the declaration and the schema text and `check: None`.

- [ ] **Step 2: Run the tests and make sure that they fail.** Run `cargo test -p kimun-notes ask::vault_context`.

- [ ] **Step 3: Implement.** Run `wiki_check` inside `tokio::spawn` and wait with `tokio::time::timeout`, so a slow check is dropped. Sort findings by severity (problem first), then keep the order of the report. Cut the schema text with one helper that prefers the last line break before the limit and falls back to the last character boundary. Serialize with `serde`, skipping `None` fields.

- [ ] **Step 4: Run the tests and make sure that they pass.** Run `cargo test -p kimun-notes ask::vault_context`.

- [ ] **Step 5: Commit.** Message `feat: build the vault context of a wiki for Ask`.

---

### Task 4: Send it once for each thread

**Files:**
- Modify: `tui/src/ask/mod.rs` (`Thread` gets a context slot), `tui/src/ask/jobs.rs`, `tui/src/server_client/mod.rs`, `tui/src/server_client/dto.rs`, `tui/src/components/ask_thread.rs` (`spawn_ask`), `gui/src/workspace/ask.rs` (`spawn_ask`)
- Test: `tui/src/ask/jobs.rs`, `tui/src/server_client/mod.rs`

**Interfaces:**
- Consumes: Task 3 `build`, `BuiltContext`.
- Produces:
  - `pub struct ContextSlot`, created by `Thread::new` and replaced by `Thread::clear`. `Thread::context_slot(&self) -> Arc<ContextSlot>`. `ContextSlot::get_or_build(&self, vault: &NoteVault) -> Option<Arc<BuiltContext>>` builds on the first call and returns the stored result on every later call, including a stored `None`.
  - `QueryRequest.vault_context: Option<VaultContext>` with `#[serde(skip_serializing_if = "Option::is_none")]`.
  - `QueryTransport::ask_with_context(&self, query, history, context_size, context: Option<&VaultContext>) -> Result<AnswerResult, RagError>`, with a default body that calls `self.ask(...)`. `RagClient::ask_with_context` sends the field on the real path.
  - `jobs::ask(client, vault, slot, question, history, turn_id, tx)`: the job reads the slot, then calls `ask_with_context`.

- [ ] **Step 1: Write the failing tests.**
  - `answer_request_without_a_context_is_unchanged`: the JSON of a request with `vault_context: None` equals the JSON of today's request, key for key.
  - `answer_request_with_a_context_carries_it`.
  - In `jobs.rs`, with a stub that overrides `ask_with_context` and records the context:
    - `the_first_question_builds_and_sends_the_context` on a temporary wiki vault.
    - `a_second_question_reuses_the_stored_context`: edit the schema note between the two questions. The second question still carries the old text.
    - `regenerate_reuses_the_stored_context`.
    - `clearing_the_thread_builds_a_new_context`.
    - `a_plain_vault_sends_no_context`.

- [ ] **Step 2: Run the tests and make sure that they fail.** Run `cargo test -p kimun-notes ask::jobs server_client`.

- [ ] **Step 3: Implement.** Keep `QueryTransport::ask` and its five stub implementations unchanged. Store the slot result in a `tokio::sync::OnceCell`. Pass the vault handle that the hosts already hold for the other jobs. Update `spawn_ask` in the GUI and in the terminal app to pass the vault and the slot of the thread.

- [ ] **Step 4: Run the tests and make sure that they pass.** Run `cargo test -p kimun-notes` and `cargo check -p kimun-gui --tests`.

- [ ] **Step 5: Commit.** Message `feat: Ask sends the vault context once for each thread`.

---

### Task 5: The role badge in both frontends

**Files:**
- Create: `tui/src/ask/role.rs`
- Modify: `tui/src/ask/mod.rs` (`AskSource` gets `role: Option<NoteRole>`), `tui/src/ask/jobs.rs` (`answer` marks the roles), `gui/src/workspace/ask_sources.rs` (`render_row`), `tui/src/components/ask_sources.rs` (row render)
- Test: `tui/src/ask/role.rs`, `tui/src/ask/jobs.rs`, the existing GUI and terminal Sources view tests

**Interfaces:**
- Consumes: Task 4 slot and `BuiltContext.declaration`, `WikiDeclaration::sources_path`, `wiki_path`, `VaultPath::is_ancestor_of`.
- Produces: `pub enum NoteRole { WikiPage, Source }` with `pub fn label(self) -> &'static str` giving `Wiki` and `Source`. `pub fn note_role(declaration: &WikiDeclaration, path: &VaultPath) -> Option<NoteRole>`. `AskSource::role: Option<NoteRole>` (`None` by default).

- [ ] **Step 1: Write the failing tests.**
  - `role.rs`: `a_note_under_the_wiki_folder_is_a_wiki_page`, `a_note_under_the_sources_folder_is_a_source`, `any_other_note_has_no_role`, `a_journal_entry_has_no_role`, `roles_follow_the_case_rules_of_vault_paths` (a path in other case still matches).
  - `jobs.rs`: `answer_marks_the_roles_of_the_sources` and `a_plain_vault_marks_nothing`.
  - GUI Sources view tests use the element ids and the test support of the other row tests. A wiki page row shows the text `Wiki`. A source row shows `Source`. Another note shows neither.
  - Terminal Sources view: the rendered row holds the word, and a plain row is byte-identical to today's row.

- [ ] **Step 2: Run the tests and make sure that they fail.** Run `cargo test -p kimun-notes ask::role` and the two Sources view test modules.

- [ ] **Step 3: Implement.** `jobs::answer` takes the optional declaration and sets `role` on each source after `AskSource::from_chunk`. The row of the GUI draws the word in the muted text color, beside the date. The row of the terminal app draws it as a dim span after the path. The word gives way before the score, like the date does in the GUI.

- [ ] **Step 4: Run the tests and make sure that they pass.** Run `cargo test -p kimun-notes`, `cargo test -p kimun-gui`, and `cargo check -p kimun-gui --tests`.

- [ ] **Step 5: Commit.** Message `feat: the Sources view shows the role of a wiki page and a source`.

---

### Task 6: Docs and the live check kit

**Files:**
- Modify: `docs/content/using-kimun/wiki.md`, `docs/content/using-kimun/server.md`
- Create: `plans/ask-vault-context-live-check/` (not in the repo docs): `vault/` (the seeded vault), `questions.md`, `run.sh`

- [ ] **Step 1: Write the docs.** In `wiki.md`, add a section "Ask and the wiki". The section says that Ask knows the roles and the check findings of a wiki. It says that Ask shows a small word for a wiki page or a source. When Ask relies on a page with a problem, it warns you. Ask still searches the whole vault. The app builds the facts once for each thread, so a change that you make during a thread shows in the next thread. In `server.md`, add two sentences about the optional field and the older servers.

- [ ] **Step 2: Build the seeded vault.** It has these notes: a declaration, a schema note, a source that changed after it was saved, a page that is stale for another source, a page that is fine, and a journal entry. The journal entry holds a finding that no page has. Run `wiki stamp` and `wiki check` so that the findings are real.

- [ ] **Step 3: Write `questions.md`.** Three questions with the answer that the model must give:
  - A question that a stale page answers. The answer must say that the page is stale.
  - A question where a wiki page and a source differ. The answer must say that they differ.
  - A question that only the journal entry answers. The answer must use the journal entry, which proves that the journal stays in scope.

- [ ] **Step 4: Write `run.sh`.** It uses a server that the user already runs. It sends the three questions through the server API. It prints the answer for each question. It reads the server address and the key from the environment and has no secret in the file.

- [ ] **Step 5: Run the gates.** Run all seven CI gates, as in `ci-gates-before-push`. They are fmt, clippy, tests, host-fs, logic-layer, docs, and the bench check. Run the guidance check too.

- [ ] **Step 6: Commit.** Message `docs: Ask and the wiki`. The live check kit stays out of the commit, because `plans/` is not tracked.

- [ ] **Step 7: Hand the kit to the user.** The user runs `run.sh` with a real key and reports what the model said. A poor result changes the prompt wording in `server/src/agent.rs` and `server/src/vault_context.rs` only.
