# Local retrieval cleanup: implementation plan

> For agentic workers: REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: Act on the "fix" findings of the full code review of the local-retrieval work. After this plan, all AI logic lives in `tui/src/agent`, each concern has its own module, and duplicated code and names are gone.

Architecture: The agent module owns every AI type and rule, and the Ask code builds agent types directly. Only the server path converts them to the server's request format, so removing the server (Task 17 of the earlier plan) also removes that conversion. Core's index module is split by concern. Most tasks move code without changing behavior. Each task states the behavior changes it makes.

Tech stack: Rust, the existing `kimun_core`, `kimun-notes` and `kimun-gui` crates. No new dependencies.

Spec: `design/specs/2026-12-01-local-retrieval-design.md` and its amendments. ADRs 0019, 0042, 0044, 0067, 0070, 0071 and 0072. The earlier plan is `design/plans/2026-12-01-local-retrieval-plan.md`.

## Global constraints

- The behavior stays the same unless a task lists a behavior change. The existing test suites are the proof for the moved code. Do not change a test's assertions in a move-only task.
- `tui/src/agent` names no `crate::` path outside `crate::agent::` (ADR 0042). After Task 1, CI enforces this rule for each extractable module on its own.
- Core owns every filesystem operation on vault content. Host paths go through `kimun_core::system` (CLAUDE.md, ADR 0044).
- The API key never appears in Debug output, logs, errors or UI state.
- No new crate and no new dependency.
- The owner commits. Each task ends with the gates green and a suggested commit message. Do not commit.
- Run cargo with `TMPDIR=/dev/shm/kimun-tmp`. A hidden TMPDIR breaks the file-browser tests.

The gates, run from the repository root after `find core tui gui -name '*.rs' -exec touch {} +`:

```bash
cargo fmt --all -- --check
python3 .github/scripts/check-host-fs.py
python3 .github/scripts/check-agent-guidance.py
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p kimun-notes --features embeddings --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test -p kimun_core && cargo test -p kimun-notes && cargo test -p kimun-gui
# plus the module-boundary step of .github/workflows/check.yml
```

## Review focus

1. Ask with a provider must give the same answer, sources, proposals and token line before and after Tasks 5 to 7. Test in Task 6: the agent-input snapshot test.
2. Ask through the server must send the same request as before Task 5. Test in Task 5: `server_request_matches_the_old_dto`.
3. After Task 9, an edited `llm.toml` must take effect at the same moment in both apps. That moment is the next status change, or the next time Ask opens. Test in Task 9.
4. The MCP `search_notes` output changes its matched-by labels in Task 8. Models that read old output must still parse it. The guidance must describe the new labels. Test in Task 8.
5. After the index split in Task 10, a full rebuild of a vault with cards, implicit properties and synonyms must give the same results. Test in Task 10: the existing card, implicit and synonym tests, run unchanged.

---

### Task 1: Tighten the module-boundary check

Review finding 2. Today the CI step lets `agent`, `server_client`, `ropetext` and `clip` name each other.

Files:
- Modify: `.github/workflows/check.yml` (the "Module boundary" step, lines about 169 to 182)

- [ ] Step 1: Replace the single grep with a loop over the four modules. For each module `m`, grep `tui/src/m` for `\bcrate::` (comment lines dropped as today) and allow only `\bcrate::m::`.

```bash
leaks=""
for m in ropetext server_client clip agent; do
  hits=$(grep -rn --include='*.rs' -E '\bcrate::' "tui/src/$m" \
           | grep -vE '^[^:]+:[0-9]+: *//' \
           | grep -vE "\\bcrate::$m::" || true)
  leaks="$leaks$hits"
done
```

- [ ] Step 2: Run the loop by hand from the repository root. Expected: no output.
- [ ] Step 3: Put a temporary `use crate::server_client::RagClient;` line in `tui/src/agent/mod.rs`, run the loop again, and see one leak line. Remove the line.
- [ ] Step 4: Suggested message: `ci: each extractable module may name only itself`.

### Task 2: One set of text helpers in the agent

Review finding 13.

Files:
- Create: `tui/src/agent/text.rs`
- Modify: `tui/src/agent/{mod.rs,run.rs,llm.rs,tools.rs,context.rs}`

Interfaces:
- Produces, in `crate::agent::text`:
  - `pub fn first_line(text: &str, max_chars: usize) -> String`: the first line, cut to `max_chars`. It replaces the two identical copies in `run.rs:245` and `llm.rs:383`.
  - `pub fn collapse_whitespace(text: &str) -> String`: every run of whitespace becomes one space. It replaces `tools.rs:595 one_line`.
  - `pub fn flatten_controls(text: &str) -> String`: control characters, U+2028 and U+2029 become spaces, then trims. It replaces `context.rs:64 one_line`.
  - `pub fn cut_chars(text: &mut String, max_chars: usize)` and `pub fn first_chars(text: &str, n: usize) -> &str`, moved from `context.rs:54` and `tools.rs:587`.

- [ ] Step 1: Move the existing unit tests of these helpers into `text.rs`. Add `collapse_whitespace_and_flatten_controls_differ`: the input `"a\u{2028}b  c"` gives `"a b c"` from `collapse_whitespace` and `"a b  c"` from `flatten_controls`.
- [ ] Step 2: Move the code and update the callers.
- [ ] Step 3: Run `cargo test -p kimun-notes --lib agent::`. Expected: PASS, with the same count plus 1.
- [ ] Step 4: Run the gates. Suggested message: `refactor(agent): one module for text helpers`.

### Task 3: Provider facts on `Provider`

Review finding 14.

Files:
- Modify: `tui/src/agent/llm.rs` (`enum Provider` at :19, the URLs at :193 to :197, `ChatClient::new` at :246 to :262), `tui/src/agent/config.rs` (`provider_name` :62, `PROVIDERS` :74, `parse_provider` :83, `env_var_name` :87), `tui/src/logic/preferences.rs` (`llm_provider_label` :235), `tui/src/components/preferences/llm_section.rs:22` and `gui/src/workspace/preferences/llm.rs:42` (`BASE_URL_HINT`)

Interfaces:
- Produces, on `crate::agent::llm::Provider`:
  - `pub const ALL: [Provider; 5]`
  - `pub fn id(self) -> &'static str`, the file names `anthropic`, `openai`, `gemini`, `mistral`, `openrouter`
  - `pub fn label(self) -> &'static str`, the display names
  - `pub fn env_var(self) -> &'static str`
  - `pub fn default_base_url(self) -> &'static str`
  - `pub fn parse(id: &str) -> Option<Provider>`
- Produces: `pub const BASE_URL_HINT: &str` in `tui/src/logic/preferences.rs`. Both apps use it.

- [ ] Step 1: Write `provider_facts_round_trip`, which checks that `Provider::parse(p.id()) == Some(p)` for every `p` in `ALL`, and that the five `env_var` values are as today.
- [ ] Step 2: Run it. Expected: FAIL (the API does not exist yet).
- [ ] Step 3: Add the methods and delete `provider_name`, `PROVIDERS`, `parse_provider`, `env_var_name`, `llm_provider_label` and the inline names in `ChatClient::new`. Update the callers.
- [ ] Step 4: Run `cargo test -p kimun-notes` and `cargo test -p kimun-gui`. Expected: PASS.
- [ ] Step 5: Run the gates. Suggested message: `refactor(agent): provider facts live on Provider`.

### Task 4: One scripted fake model for tests

Review finding 15.

Files:
- Create: `tui/src/agent/testing.rs`
- Modify: `tui/Cargo.toml` (a feature `test-support = []`), `gui/Cargo.toml` (dev-dependency `kimun-notes` with `features = ["test-support"]`), `tui/src/agent/mod.rs`, `tui/src/agent/run.rs` (the fake at :804), `tui/src/ask/jobs.rs` (the fake at :1364), `gui/src/workspace/ask_tests.rs` (the fake at :2850)

Interfaces:
- Produces, `#[cfg(any(test, feature = "test-support"))] pub mod testing` with:
  - `pub struct ScriptedLlm`
  - `pub enum Script { Reply(ModelReply, Usage), Unsupported, Fail(String) }`
  - `ScriptedLlm::new(script: Vec<Script>) -> Self` and `ScriptedLlm::always(text: &str, usage: Usage) -> Self`
  - `fn systems(&self) -> Vec<String>`, `fn prompts(&self) -> Vec<String>` and `fn chats(&self) -> usize` to read what was recorded
  - `impl LlmClient for ScriptedLlm`

- [ ] Step 1: Move the `run.rs` fake into `testing.rs` and widen it to cover the other two copies: a fixed reply via `always`, and recording of prompts.
- [ ] Step 2: Point the three test sites at `ScriptedLlm` and delete the copies. Do not change any assertion.
- [ ] Step 3: Run `cargo test -p kimun-notes` and `cargo test -p kimun-gui`. Expected: PASS with the same counts.
- [ ] Step 4: Run the gates. Make sure that a release build does not compile `testing.rs`: `cargo build -p kimun-notes --release` must not mention it. Suggested message: `test: one scripted model for all Ask tests`.

### Task 5: Ask builds agent types, and only the server path converts

Review findings 3 and 12. Today the Ask job builds the server's request types (`server_client::dto`), and `ask/agent_bridge.rs` copies them into agent types.

Files:
- Modify: `tui/src/ask/vault_context.rs` (`build` :206, `catalogue` :112, `entry` :95, constants :23 to :29), `tui/src/ask/lint.rs` (`summarize` :60, constants :28 to :31), `tui/src/ask/ingest.rs` (the source reader near :70 to :82, `SOURCE_CHARS` :14), `tui/src/ask/jobs.rs` (`answer` :49), `tui/src/ask/session.rs` and the GUI and TUI call sites that hold a `BuiltContext`, `LintReport` or `IngestSource`
- Create: `tui/src/ask/server_request.rs`
- Rename: `tui/src/ask/agent_bridge.rs` to `tui/src/ask/agent_output.rs`

Interfaces:
- Consumes: `agent::context::{VaultContext, LintReport, IngestSource}` and their `capped()` functions (context.rs :209, :363, :431).
- Produces:
  - `vault_context::build(vault, check_limit) -> Option<agent::context::VaultContext>`, with `folder_tree` set to `None`. Task 6 fills it.
  - `lint::summarize(&WikiReport) -> agent::context::LintReport`.
  - The ingest reader returns `agent::context::IngestSource`.
  - In `ask/server_request.rs`: `pub fn vault_context(&agent::VaultContext) -> dto::VaultContext`, `pub fn lint_report(&agent::LintReport) -> dto::LintReport` and `pub fn ingest_source(&agent::IngestSource) -> dto::IngestSource`. Only the server arm of `jobs::answer` calls them.
  - `ask/agent_output.rs` keeps only `ask_source`, `proposed_action` and `usage_line`.
- The `ask` constants are deleted. The builders cut nothing themselves: `capped()` on the agent types applies the limits once.

- [ ] Step 1: Write `server_request_matches_the_old_dto` in `server_request.rs`. From one fixture, build a vault context, a lint report and an ingest source through the new path. Convert each with `server_request`. Assert that each equals the dto value the old builder produces. Keep the old builders in the test module as fixtures until this test passes, then delete them.
- [ ] Step 2: Run it. Expected: FAIL to compile.
- [ ] Step 3: Change the builders, add `server_request.rs`, rename and trim `agent_bridge.rs`, and update `jobs::answer`. The server arm converts, and the agent arm passes the values through.
- [ ] Step 4: Run `cargo test -p kimun-notes` and `cargo test -p kimun-gui`. Expected: PASS.
- [ ] Step 5: Run `grep -rn "agent_bridge\|MAX_SCHEMA_CHARS\|SOURCE_CHARS" tui/src/ask`. Expected: no hits.
- [ ] Step 6: Run the gates. Suggested message: `refactor(ask): build agent types and convert only for the server`.

### Task 6: One builder for the agent's input

Review finding 4.

Files:
- Create: `tui/src/ask/agent_input.rs`
- Modify: `tui/src/ask/jobs.rs` (the agent arm :88 to :126, `FOLDER_TREE_DEPTH` :131) and `tui/examples/eval_retrieval.rs` (`run_agent` :315, `FOLDER_TREE_DEPTH` :59)

Interfaces:
- Consumes: Task 5's `vault_context::build` and `folder_tree(vault, depth)` (`vault_context.rs:169`).
- Produces: `pub async fn agent_context(vault: &NoteVault, check_limit: Duration) -> Option<agent::context::VaultContext>`. It builds the context and sets `folder_tree: Some(folder_tree(vault, FOLDER_TREE_DEPTH))`. `pub const FOLDER_TREE_DEPTH: u8 = 2` is defined once, in this file.

- [ ] Step 1: Write `agent_context_carries_the_folder_tree` with a temp vault of two folders. Assert that the rendered context contains the folder lines and the wiki catalogue.
- [ ] Step 2: Run it. Expected: FAIL (`agent_input` does not exist).
- [ ] Step 3: Add the function and use it from `jobs.rs` and the eval example. Delete both depth constants.
- [ ] Step 4: Run `cargo test -p kimun-notes`, which includes the eval example's tests. Expected: PASS.
- [ ] Step 5: Run the gates. Suggested message: `refactor(ask): one builder for the agent's input`.

### Task 7: The agent reports its searches and reads as data

Review finding 5. The eval reads the trail's display text today.

Files:
- Modify: `tui/src/agent/run.rs` (`AgentOutcome` :109), `tui/src/agent/tools.rs` (where `"Reading {path}"` :854, :1033 and `"Searching: {}"` :929 are made), `tui/examples/eval_retrieval.rs` (`search_variants` :139, `read_targets` :154)

Interfaces:
- Produces two new `AgentOutcome` fields:
  - `pub searches: Vec<Vec<String>>`: the variants of each `search` call, in order, including the forced first search.
  - `pub reads: Vec<VaultPath>`: each note served by `read` or `journal`, without duplicates, in order. A failed read is not included.
- `ToolOutput` gains `search: Option<Vec<String>>` and `read: Option<VaultPath>`. The runner collects them.

- [ ] Step 1: Write `outcome_lists_searches_and_reads` in `run.rs` with `ScriptedLlm`. Script one `search` with two variants, one `read` of an existing note and one `read` of a missing note. Assert `searches == [[question terms], [v1, v2]]` and `reads == [that note]`.
- [ ] Step 2: Run it. Expected: FAIL.
- [ ] Step 3: Implement it. In the eval, delete `search_variants` and `read_targets` and use the new fields.
- [ ] Step 4: Run `cargo test -p kimun-notes`. Expected: PASS. The eval's `trail_lines_give_variants_and_reads` test is replaced by `eval_uses_outcome_reads`.
- [ ] Step 5: Run the gates. Suggested message: `refactor(agent): report searches and reads as data`.

### Task 8: MCP uses the agent's search and card rules

Review finding 6.

Behavior change: the MCP `search_notes` matched-by line uses the agent labels (`matched_by: q1, q3`, and `e1` for embedding lists), not bare numbers.

Files:
- Modify: `tui/src/agent/tools.rs` (`MAX_QUERIES` :59 and the check at :463, `matched_label` :702, the weak header :944 to :952, the `write_card` error mapping :1325), `tui/src/cli/commands/mcp/mod.rs` (:758 to :766, :829 to :831, :866 to :872, `write_card` :713 to :744), `tui/src/cli/commands/mcp/results.rs:69` to :71, `tui/src/cli/commands/mcp/guidance.md`, `skills/kimun-ask/SKILL.md`, `docs/content/using-kimun/ai-mcp-server.md`

Interfaces:
- Produces, in `crate::agent::tools`, as `pub`:
  - `MAX_QUERIES`
  - `fn check_queries(queries: &[String]) -> Result<(), String>`: 1 to 10 non-empty entries. The message is "Give 1 to 10 queries, each with some text."
  - `fn matched_label(index: usize, query_count: usize) -> String`
  - `fn weak_line(weak: bool, query_count: usize) -> Option<&'static str>`: if `weak` is true and `query_count > 1`, the result is `Some("weak: true")`. Otherwise it is `None`
  - `fn card_error_text(err: &CardError) -> String`, with the MCP texts of today: Stale gives "The note changed since you read it; read it again and retry.", Disabled gives "Card writing is turned off in .kimun/retrieval.toml.", NoSuchNote gives "No such note.", Invalid(m) gives m, and Io(e) gives the error text.
- The agent's `write_card` tool and MCP's `write_card` both use `card_error_text`.

- [ ] Step 1: Write `mcp_matched_by_uses_query_labels` in the MCP tests. Two queries that both hit a note give `matched_by: q1, q2`.
- [ ] Step 2: Write `agent_write_card_stale_text_matches_mcp`, which asserts that the agent tool's error output for a stale card equals the MCP text.
- [ ] Step 3: Run both. Expected: FAIL.
- [ ] Step 4: Implement them, then update the guidance, the skill copy and the MCP docs page to describe `q1` and `e1` labels.
- [ ] Step 5: Run `cargo test -p kimun-notes` (lib and `mcp_smoke`) and `python3 .github/scripts/check-agent-guidance.py`. Expected: PASS.
- [ ] Step 6: Run the gates. Suggested message: `refactor(mcp): reuse the agent's search and card rules`.

### Task 9: One place decides how Ask answers

Review findings 7, 16, 20 and 21, plus the glossary clash of finding 1.

Behavior changes:
- The desktop app reads `llm.toml` again on each status change, as the TUI does.
- The section is named "AI provider" in both apps.

Files:
- Rename: `tui/src/ask/backend.rs` `AskBackend` to `AskEngine` (`CONTEXT.md` lists "backend" as a word to avoid, because it collides with Editor backend)
- Create: `tui/src/ask/availability.rs`
- Modify: `tui/src/logic/rag_caps.rs` (move out `AgentState`, `AgentSetup`, `agent_setup_from`, `agent_setup`, `load_llm`, `intern`, `server_backend`, `ask_backend`, `ask_capability`, `ask_unavailable_message(_desktop)`, `ASK_NEEDS_PROVIDER(_DESKTOP)` and `ASK_SERVER_HAS_NO_LLM`; keep only what concerns semantic search and the server status), `tui/src/logic/preferences.rs` (`llm_path` :401 to :406), `tui/src/app_screen/editor.rs` (:159, :175, :1490, :1496, :1610, :1982, :2255), `tui/src/app_screen/ask.rs:79`, `tui/src/components/ask_thread.rs:236`, `tui/src/components/preferences/llm_section.rs:124`, `tui/src/app_screen/preferences.rs:1052`, `gui/src/workspace/ask.rs` (:306, :578, :2148 to :2163, :2210, :2468), `gui/src/workspace/preferences/llm.rs:108` and `:248`, the docs that say "AI Provider"

Interfaces:
- Produces, in `crate::ask::availability`:
  - `pub enum AgentState { Missing, Ready, Broken(&'static str) }` (moved)
  - `pub struct AskAvailability { pub engine: Option<AskEngine>, pub reason: Option<&'static str>, pub agent: AgentState }`
  - `pub fn resolve(vault: &Arc<NoteVault>, status: &RagStatus, server: Option<&RagClientConfig>, llm_path: Option<&SystemPath>) -> AskAvailability`: the single rule. If `llm.toml` loads, the agent answers. If it is broken, nothing answers and `reason` is the error. If it is missing, a server with a model answers. Otherwise nothing answers, with `ASK_NEEDS_PROVIDER` as the reason. Use the existing server-client config type where `RagClientConfig` is written. `llm_path = None` means "no file".
  - `pub const ASK_NEEDS_PROVIDER: &str = "Ask needs an AI provider. Set one in Preferences, AI provider, or run kimun llm set."` This is the only copy. `_DESKTOP` is deleted.
- Both apps keep one `llm_path: Option<SystemPath>`, set from `agent::config::llm_config_path()` at startup and `None` in tests. Every `cfg!(test)` and `#[cfg(test)]` guard around `llm.toml` is deleted: `rag_caps::load_llm`, `preferences::llm_path`, `gui preferences/llm.rs:108` and `gui ask.rs:2148 to 2151`.
- Both apps call `resolve` at vault open and on every status change.

- [ ] Step 1: Move the existing `rag_caps` tests for these functions into `availability.rs`, rewritten against `resolve` with a temp `llm.toml`. Add `missing_file_and_no_server_needs_a_provider`, `broken_file_blocks_the_server` and `valid_file_beats_the_server`.
- [ ] Step 2: Add a GUI headless test `an_edited_llm_toml_takes_effect_on_the_next_status_change`. Start with no file, write a valid file, send a status change, and assert that Ask is available.
- [ ] Step 3: Run them. Expected: FAIL.
- [ ] Step 4: Implement it. Rename `AskBackend` to `AskEngine` everywhere, and rename the TUI section title to "AI provider".
- [ ] Step 5: Run `grep -rn "cfg!(test)" tui/src/logic/rag_caps.rs tui/src/logic/preferences.rs gui/src/workspace/preferences/llm.rs` and `grep -rn "AskBackend\|ASK_NEEDS_PROVIDER_DESKTOP\|AI Provider" tui gui docs`. Expected: no hits.
- [ ] Step 6: Run `cargo test -p kimun-notes` and `cargo test -p kimun-gui`. Expected: PASS.
- [ ] Step 7: Run the gates. Suggested message: `refactor(ask): one rule decides how Ask answers`.

### Task 10: Split the core index by concern

Review findings 10, 17, 18, 19, 22 and 23. The task moves code, plus two small type changes.

Files:
- Create: `core/src/index/implicit.rs`, `core/src/index/cards.rs`, `core/src/index/match_expr.rs`
- Modify: `core/src/index/mod.rs` (the ranges below), `core/src/vault_fused.rs` (the `rrf` sort at :72 to :76), `core/src/sync/mod.rs` and `core/src/vault_cards.rs` (the callers of `is_wiki_page`)

What moves:
- To `implicit.rs`: `ImplicitProps` (:276 to :338), `IMPLICIT_KEYS` (:340), `rederive_implicit` (:347 to :424) and `has_explicit_date` (:1240 onward). The wiki-page rule is exposed once, as `ImplicitProps::is_wiki_page`. `NoteIndex::is_wiki_page` (:1083) becomes a one-line accessor to it, or its callers use `ImplicitProps` directly.
- To `cards.rs`: `KIND_SECTION`/`KIND_CARD` (:177, :179), `IndexedCard` (:243), `CardSlot` and `card_slot` (:2858 to :2880), `replace_cards` (:2889), `set_section_keywords` (:2944), `bulk_delete_content` (:2973), `fill_kept_card_terms` (:3147), and the card parts of `NoteBatch` (:3001 to :3068) where they can move without splitting `NoteBatch`.
- To `match_expr.rs`: `add_fts_query` (:1715), `positive_match` (:1750), the three targets (:1809 to :1815), `scoring_match_expression` (:1819), `add_fts_field_query` (:1848) and `fts5_quote` (:3406).

Interfaces:
- Produces: `pub(crate) enum RowKind { Section, Card }` with `fn as_str(self) -> &'static str`, which returns `""` and `"card"`. Every SQL use of `KIND_SECTION` and `KIND_CARD` goes through it.
- Produces: `pub(crate) enum ImplicitKey { Date, Kind }` with `fn as_str(self) -> &'static str`. It replaces `IMPLICIT_KEYS` and the `_ =>` arm of `value_of`.
- `positive_match` and `add_fts_field_query` lose the `quote` parameter and call `fts5_quote` directly.
- A `PropertyRow::matches(&self, other: &PropertyRow) -> bool` helper replaces the two field-by-field comparisons in `rederive_implicit` and `has_explicit_date`.
- `NOTE_PATH_TABLES` (:212 to :217) is built as `["notesContent"]` followed by the entries of `NOTE_DATA_TABLES` (:206). Use a const fn or a test that pins the relation, not hand-copied entries.
- `rrf` returns its list unsorted, or sorted by score only. Its doc comment says that `fused()` does the final order.

- [ ] Step 1: Add `bm25_weights_follow_the_column_order`. It reads the column order of the `CREATE VIRTUAL TABLE notesContent` statement and asserts that `BM25_WEIGHTS` has one weight for each column, in that order. Add a doc line on `stem_text` and `stem_term` saying the two must use the same normalization, and that section rows hold their own stems only, so card words reach stems through the card row.
- [ ] Step 2: Move the code in three steps (implicit, cards, match_expr). Run `cargo test -p kimun_core` after each step. Expected: PASS with no assertion changed.
- [ ] Step 3: Apply the type changes. Run `cargo test -p kimun_core` and `cargo test -p kimun_core --features embeddings`. Expected: PASS.
- [ ] Step 4: Check that `wc -l core/src/index/mod.rs` is under 2,600.
- [ ] Step 5: Run the gates. Suggested message: `refactor(core): split the index into implicit, cards and match_expr`.

### Task 11: Split the agent's loop and tools

Review findings 8 and 9. The task moves code, plus one state type.

Files:
- Create: `tui/src/agent/run/tests.rs`, `tui/src/agent/run/state.rs`, `tui/src/agent/tools/specs.rs`, `tui/src/agent/tools/args.rs`, `tui/src/agent/tools/runner.rs`
- Modify: `tui/src/agent/run.rs` (becomes `run/mod.rs`) and `tui/src/agent/tools.rs` (becomes `tools/mod.rs`)

Interfaces:
- Produces: `struct LoopState` in `run/state.rs`. It holds the flags that `run()` keeps in local variables today (`forced`, `prompt_capped`, `asked_again`, `first_answer`, the closing-round count, the malformed count, and the rest). Each stop rule becomes a method with an honest name, for example `fn must_force_answer(&self) -> bool` and `fn closing_round_left(&self) -> bool`. `run()` reads as: build the prompt, loop over requests, dispatch the tool calls, finish.
- `tools/specs.rs` holds `tool_specs` and the JSON schemas. `tools/args.rs` holds argument parsing and the Task 8 checks. `tools/runner.rs` holds `ToolRunner`, `Budget` and the tool bodies. The embeddings hook stays in `runner.rs`, behind its feature.
- The public paths stay the same: `crate::agent::run::{run, AskInput, AgentOutcome}` and `crate::agent::tools::{tool_specs, ToolRunner, …}`.

- [ ] Step 1: Move the tests to `run/tests.rs` and the `tools` tests next to the code they test. Run `cargo test -p kimun-notes --lib agent::`. Expected: the same count, PASS.
- [ ] Step 2: Introduce `LoopState` and rewrite `run()` around it, with no change to any test.
- [ ] Step 3: Check that `run()` is under 150 lines and that no file under `tui/src/agent/run/` or `tui/src/agent/tools/` has more than 900 lines of non-test code.
- [ ] Step 4: Run the gates. Suggested message: `refactor(agent): loop state and tools split by role`.

### Task 12: A card replaces the snippet in FIND results

Spec decision 22, which is still open in the apps. Core search results carry no card data today. The FIND rows (`QueryHit { entry: BacklinkEntry, total }`, `tui/src/logic/query/find.rs:248`) carry a `context` text. The GUI shows it at `gui/src/workspace/find.rs:154`. The TUI shows it in the preview at `query_panel.rs:819` and :919.

Behavior change: when a note has a card, FIND shows the card summary in place of the matched context.

Files:
- Modify: `tui/src/logic/query/find.rs` (where `context` is filled, :121 and :186), `gui/src/workspace/find.rs:154`, `tui/src/components/query_panel.rs` (the preview at :819 and :919)

Interfaces:
- Consumes: `NoteVault::read_card(&VaultPath) -> Result<Option<CardFile>, VaultError>`. For a wiki page, the frontmatter card counts too. If `read_card` does not return it, use the page's `summary` property, as the agent's search tool does.
- Produces: `BacklinkEntry` gains `card_summary: Option<String>`. The row and the preview show `card_summary` when it is `Some`, with a muted "card" label, else `context` as today.

- [ ] Step 1: Write `find_hit_carries_the_card_summary` in `find.rs` tests, using a temp vault and `write_card`. Write a GUI headless test `find_row_shows_the_card_summary`.
- [ ] Step 2: Run them. Expected: FAIL.
- [ ] Step 3: Implement it. Read cards for the shown hits only (the visible page), not for every match.
- [ ] Step 4: Run `cargo test -p kimun-notes` and `cargo test -p kimun-gui`. Expected: PASS.
- [ ] Step 5: Run the gates. Suggested message: `feat: FIND shows a note's card summary`.

### Task 13: Glossary and naming

Review finding 1.

Files:
- Modify: `CONTEXT.md` (the Ask section at :471 to :475, and the Logic-layer entry with the "Avoid" list at :382)

- [ ] Step 1: Rewrite the Ask workspace entry: Ask answers with the in-app agent when an AI provider is set (`llm.toml`), else with a Kimün server that has a model, else it is unavailable. Add entries for these terms:
  - **AI provider**: the per-machine `llm.toml`.
  - **Agent**: the bounded tool loop in `tui/src/agent`.
  - **Ask engine**: agent or server.
  - **Card**: the retrieval card in `.kimun/cards/`, which is different from a proposal card.
  - **Fused search**: several queries merged with RRF.
  - **Synonyms file**: `.kimun/synonyms.toml`.
  - **Implicit properties**: `date` and `kind`.
- [ ] Step 2: Make sure that no term in the new entries is on an "Avoid" list, and that the code names match the glossary: `AskEngine`, `agent`, `card`, `search_fused`, `synonyms`, `ImplicitProps`.
- [ ] Step 3: Run `python3 .github/scripts/check-design-records.py`. Expected: OK. Suggested message: `docs: glossary for the in-app agent and local search`.
