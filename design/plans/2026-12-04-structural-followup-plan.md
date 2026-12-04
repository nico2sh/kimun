# Structural Follow-up Implementation Plan

> For agentic workers: REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: close the structural findings of the 2026-12-04 code review, plus three behavior fixes, with no other change that a user can see.

Architecture: tasks 1 to 4 clean the agent and Ask in `tui/`. Tasks 5 to 10 move code down the core layers and narrow core's API. Tasks 11 to 13 clean the frontends and the records. Task 14 holds the LLM configuration items. Tasks 8 and 14 wait until the LLM preferences plan merges, and they run last, task 8 first.

Tech stack: Rust workspace with the crates `kimun_core` (`core/`), `kimun-notes` (`tui/`) and `kimun-gui` (`gui/`).

Spec: `design/specs/2026-12-04-structural-followup-design.md`. Read it with this plan. Its table holds the Likelihood, Impact, Cost and Verdict of each finding.

## Global constraints

- The owner commits. An implementer never commits, stages or stashes, and never spawns subagents.
- Run cargo with `TMPDIR=/dev/shm/kimun-tmp`. Never delete anything in that folder. If core doctests fail with a linker bus error, run them with `TMPDIR` set to the session scratchpad.
- A move task changes no behavior. If a move task needs a test change other than a rename, a new import or a new constructor argument, the implementer stops and reports.
- A fix task (marked "Fix" in its title) writes its new test first and records the RED run in its report.
- Before and after each task, run the full suites of every touched crate, and report both counts:
  - `cargo test -p kimun_core`
  - `cargo test -p kimun_core --features embeddings`, for a task that touches `core/src/vault_fused.rs` or `core/src/embeddings.rs`
  - `cargo test -p kimun-notes --lib`
  - `cargo test -p kimun-gui`
- A random GUI test fails in about one of three full runs, and some TUI tests are timing flakes. Run a failing test once more before you debug it.
- The `tui/src/agent` module must not name `crate::` outside `crate::agent::`. CI checks it in the "Module boundary" step.
- Core's public API uses `VaultPath` for vault paths. Path and file work stays in core. Never hardcode `.md` or `/`.
- Records follow the plain-English style: short sentences, no semicolons, no em-dashes. Amend an accepted ADR or spec with a dated `## Amendment, 2026-12-04: <topic>` section. Never write an absolute local path into a record.
- Tasks 8 and 14 start only after the LLM preferences plan (`design/plans/2026-12-04-llm-preferences-plan.md`) merges to `main`. Both plans change the same files. Rebase this branch first, and check each item of tasks 8 and 14 against the new code. The run order is 1 to 7, 9 to 13, then 8 and 14.

## Gates

The controller writes `.superpowers/sdd/2026-12-04-structural-followup/gates.sh` from this list before task 1. The gate script from the earlier plan was lost. It touches the sources first, because clippy and rustdoc cache their results:

```bash
find core tui gui -name '*.rs' -exec touch {} +
cargo fmt --all -- --check
# module boundary, copied from .github/workflows/check.yml
for m in ropetext clip agent; do
  grep -rn --include='*.rs' -E '\bcrate::' "tui/src/$m" \
    | grep -vE '^[^:]+:[0-9]+: *//' | grep -vE "\bcrate::$m::" && exit 1
done
bash .github/scripts/check-logic-layer.sh
python3 .github/scripts/check-host-fs.py
python3 .github/scripts/check-design-records.py
python3 .github/scripts/check-agent-guidance.py
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p kimun-notes --features embeddings --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test -p kimun_core --features embeddings
cargo test --workspace
cargo fmt --all -- --check
```

Run the gates after each task and at the end.

## Review focus

These are the conditions most likely to break for a user, with no test today. Each line names the task that adds its test.

1. A note named `index.md` outside the wiki folder must still take a card after task 6. Task 6 tests it.
2. A lint answer must still show its review rows after task 2 removes `score`. Today `is_review` depends on `score == 0.0`. Task 2 tests a review row and an agent passage with an empty heading.
3. An `llm.toml` with `provider = "openai"` and `base_url` on the provider's own host must give the same key answer in `kimun llm set` and in Ask. Task 14 tests both.
4. The in-app search tool and the system prompt must state the same counts. Task 4 tests it.
5. A wiki page whose path differs only in case from the declaration must stay a wiki page after task 5 moves `is_wiki_page_of`. Task 5 runs the existing case tests. If none exists, task 5 adds one.

---

## Task 1: one proposal type for Ask cards (SA2)

Files:
- Modify: `tui/src/ask/actions.rs` (`CardProposal` at about line 26, `convert` and `convert_wire` at about lines 188 to 260)
- Modify: `tui/src/ask/agent_output.rs` (the map at about lines 39 to 80)
- Delete: `tui/src/ask/proposed_action.rs`, and its `mod` line in `tui/src/ask/mod.rs`
- Modify: callers in `tui/src/ask/session.rs`, `tui/src/components/ask_thread.rs` and `gui/src/workspace/ask_tests.rs`

Interfaces:
- Consumes: `crate::agent::proposal::Proposal` (`tui/src/agent/proposal.rs:15`), unchanged.
- Produces: an action card holds `Proposal` directly. The field that a card shows is `description`. The type `ProposedAction`, the enum `CardProposal` and the function `proposed_action()` no longer exist. Only `CardProposal::Wire` has the cite and log kinds today. If `Proposal` lacks them, move them into `Proposal`. One function `fn to_vault_action(p: &Proposal, ...) -> Result<VaultAction, _>` replaces `convert` and `convert_wire`. Keep the parameters that `convert` takes today.

- [ ] Step 1: Record the baseline counts of the `kimun-notes` and `kimun-gui` suites.
- [ ] Step 2: Make cards hold `Proposal`, rename `summary` to `description`, and delete the three types and the second converter.
- [ ] Step 3: Run the suites. These tests prove the behavior is unchanged: `ask::actions::tests` (44 tests, for example `a_regroup_with_a_bad_path_is_dropped_and_counted`), `agent::proposal::tests` (27), `ask::agent_output::tests::every_shared_kind_maps_to_the_same_card_form` and the GUI `ask_tests`. Expected: the same counts as the baseline, minus tests of deleted types only. List each deleted test in the report with the reason.
- [ ] Step 4: Run the gates.

## Task 2: Ask session cleanup (SA4, SF7, SF6, engine comments)

Files:
- Modify: `tui/src/ask/engine.rs` (`AskEngine` at line 12), `tui/src/ask/jobs.rs:67`, `tui/src/ask/availability.rs:169`
- Modify: `tui/src/ask/mod.rs` (`AskSource` at about line 49, `is_review` at 83, `shows_score` at 90, `complete_with_review` at 342, `set_usage` at 379)
- Modify: `tui/src/ask/agent_output.rs:28`
- Modify: `tui/src/components/ask_sources.rs` (score branches near lines 794 and 835, date branch near 820 to 827), `gui/src/workspace/ask_sources.rs` (score near 115 to 121 and 216, date near 168)
- Modify: `gui/src/.../result_row.rs` and its one caller `gui/src/workspace/find.rs:156`
- Modify: `tui/src/components/query_list_panel.rs` (the `LOCAL_FILTER = false` and `BORDERED_INPUT = true` paths, which only its tests use, near lines 447 and 473)
- Modify: `tui/src/components/ask_thread.rs:355-360`, `gui/src/workspace/ask.rs:1044-1049`
- Modify: doc comments that say "engine" alone for the Ask engine. They are in `ask/session.rs`, `components/ask_thread.rs`, `app_screen/panel_set.rs`, `app_screen/ask.rs` and `app_screen/editor.rs`. They are also in `ask/engine.rs`, `ask/jobs.rs`, `gui/src/workspace/ask.rs` and `gui/src/workspace.rs`. Leave every "engine" that means the list engine or the vim engine.

Interfaces:
- Produces: `pub struct AskEngine { vault: Arc<NoteVault>, model: String, .. }` with the fields of today's `Agent` variant. Matches on `AskEngine::Agent { .. }` become field access.
- Produces: `AskSource` without `score` and `date`, and with `pub review: bool`. `AskSource::review(path, ordinal)` sets `review: true`. `is_review()` returns `self.review`. `shows_score()` is deleted.
- Produces: `pub fn complete_with_review(&mut self, id: u64, answer: String, sources: Vec<AskSource>, actions: Option<actions::ActionGroup>, review: &[VaultPath], usage: Option<crate::agent::llm::Usage>) -> bool`. `set_usage` is deleted.
- Produces: `result_row` without its `score` parameter. `QueryListPanel` without the server-backed filter and input paths.

- [ ] Step 1: Record the baseline counts of the `kimun-notes` and `kimun-gui` suites.
- [ ] Step 2: Write `an_agent_passage_with_an_empty_heading_is_not_a_review_row` in `tui/src/ask/mod.rs` tests. It builds an `AskSource` the way `agent_output.rs` does, with `heading` and `text` empty, and asserts `!s.is_review()`. Run it before step 3. It fails today, because `is_review` reads only empty fields and a zero score. Record the RED run. This is the one behavior change of the task, and it is a fix of a latent bug.
- [ ] Step 3: Make the changes in the Interfaces block.
- [ ] Step 4: Run the suites. These tests prove the behavior is unchanged: `ask::mod::tests` (24, with the review tests near line 872), the `components::ask_sources` tests and the `query_list_panel` tests. Drop only the score and date tests and the server path tests. The usage tests are `components::ask_thread` `an_answer_shows_its_usage_line_and_one_without_usage_none` and `a_regenerate_clears_the_usage`, and the GUI test `the_agent_answers_and_shows_its_usage`. List each deleted test in the report with the reason.
- [ ] Step 5: Run the gates.

## Task 3: the agent uses core's wiki types (SA1, P2, SA10, P4)

Files:
- Modify: `tui/src/agent/context.rs`. Delete `Declaration`, `CheckSummary`, `RuleCount` and `Finding` (about lines 71 to 100). If core has types of the same shape, also delete `LintFinding` and `LintReport` (about lines 331 to 346). `trust_rank` is at line 174.
- Modify: `tui/src/agent/catalogue.rs` (delete `Catalogue`, `CatalogueEntry`, `CatalogueGroup` at lines 16 to 52 and `plural` at 69)
- Modify: `tui/src/ask/vault_context.rs` (conversions at about lines 25 to 48, 90 to 97 and 160 to 166), `tui/src/ask/lint.rs:57-73`, `tui/src/ask/wiki_check.rs:54-67`, `tui/src/ask/jobs.rs:112-121`
- Move: `plural` from `tui/src/util/text.rs` into `tui/src/agent/text.rs`, with its test. Point `tui/src/ask/actions.rs:12` and `tui/src/cli/commands/wiki.rs:17` at `crate::agent::text::plural`. If nothing else is left in `tui/src/util/text.rs`, delete it.
- Modify: `design/adr/0071-the-agent-loop-runs-in-the-app-and-replaces-the-server.md`

Interfaces:
- Consumes: core's `WikiDeclaration`, `WikiRule`, `Severity`, `CatalogueEntry` and `CatalogueGroup`, from `kimun_core`.
- Produces: the agent's context and catalogue functions take and return core's types. Paths are `VaultPath`. Severity is `Severity`. `capped_catalogue` cuts at render time, because it can no longer cut string paths.

- [ ] Step 1: Record the baseline count of the `kimun-notes` suite.
- [ ] Step 2: Replace the duplicate types with core's types and delete the conversions. If core's type differs in shape, keep the duplicate and name it in the report.
- [ ] Step 3: Move `plural`.
- [ ] Step 4: Run the suite. These tests prove the behavior is unchanged: `agent::context::tests` (19, for example `capped_keeps_twenty_findings_problems_first` and `capped_puts_each_catalogue_field_on_one_line`), `ask::vault_context::tests` (17, for example `a_wiki_over_the_cap_sends_the_groups_and_the_pages_of_each`), `ask::lint::tests` (13) and `agent::catalogue::tests` (4). Fixtures change their constructors only. The rendered text in every assertion must stay the same.
- [ ] Step 5: Add the amendment to ADR 0071. It says three things. The in-app catalogue tool and the MCP catalogue tool keep their own renderers. The in-app tool keeps at most 1000 entries (`MAX_CATALOGUE_ENTRIES`) and pages by a 12,000-character limit. The MCP tool lists at most 200 pages (`CATALOGUE_CAP`) and adds a page-type column. The caps measure different things, so one shared cap changes what the model sees. It also lists ADRs 0022, 0027, 0028 and 0029 as superseded by this ADR, next to the others that the 2026-12-04 amendment names. It notes that the Status lines of 0027 and 0029 name 0071.
- [ ] Step 6: Run the gates.

## Task 4: one query limit, and counts that agree (P5, Fix SA9)

Files:
- Modify: `core/src/vault_fused.rs:15` and `core/src/lib.rs:116`
- Modify: `tui/src/agent/tools/mod.rs:66`, `tui/src/agent/tools/specs.rs:29-43`, `tui/src/agent/tools/args.rs:211`
- Test: `tui/src/agent/tools/specs.rs` tests

Interfaces:
- Produces: `pub const MAX_QUERIES: usize = 10;` in `core/src/vault_fused.rs`, re-exported from `kimun_core`. `tui/src/agent/tools/mod.rs` keeps the name with `pub use kimun_core::MAX_QUERIES;`.
- Produces: `pub const SUGGESTED_MIN_QUERIES: usize = 4;` in `tui/src/agent/tools/mod.rs`.

- [ ] Step 1: Record the baseline counts of the `kimun_core` and `kimun-notes` suites.
- [ ] Step 2: Write `the_search_tool_and_the_prompt_state_the_same_counts` in the `specs.rs` tests:

```rust
let spec = tool_specs(false, false).into_iter().find(|s| s.name == SEARCH_TOOL).unwrap();
assert!(spec.description.contains("4 to 10 queries (1 to 10 allowed)"), "{}", spec.description);
assert_eq!(spec.schema["properties"]["queries"]["description"], "4 to 10 queries for the same thing (1 to 10 allowed).");
assert!(crate::agent::prompt::HOW_TO_WORK.contains("4 to 10 variants"));
```

If the test cannot see `HOW_TO_WORK`, make it `pub(crate)`.
- [ ] Step 3: Run it. Expected: FAIL, because the description says "Give 1 to 10 queries". Record the RED run.
- [ ] Step 4: Build both texts with `format!` from `SUGGESTED_MIN_QUERIES` and `MAX_QUERIES`. The description starts "Search the notes. Give 4 to 10 queries (1 to 10 allowed): the question in its own words, ..." and keeps the rest of today's text.
- [ ] Step 5: Run the suites. Expected: the new test passes. `core::vault_fused` tests (10), the `agent::tools` tests and the `mcp` tests `search_notes_rejects_too_many_queries` pass unchanged. If a prompt snapshot test fails because the tool text is in a snapshot, update that snapshot and list it in the report.
- [ ] Step 6: Run the gates.

## Task 5: the wiki vocabulary moves down (SC2, SC3, SC13)

Files:
- Modify: `core/src/nfs/wiki_declaration.rs` (gains the names and the page test)
- Modify: `core/src/wiki_okf.rs:16-30` (loses `INDEX_NOTE`, `LOG_NOTE`, `is_reserved_note`)
- Modify: `core/src/wiki.rs:88,191,470` (loses `is_wiki_page_of`. If `SOURCE_URL` and `PAGE_KEYS` are page vocabulary, they move too)
- Modify: `core/src/vault_wiki_index.rs:641-655` (`PROP_OKF_VERSION` and the entry-line constants)
- Modify: `core/src/index/implicit.rs:11,40`, `core/src/vault_journal.rs:94`, `core/src/dates.rs`
- Modify: `core/src/card.rs:231,252-276`, `core/src/vault_cards.rs:209`, `core/src/index/cards.rs`, `core/src/index/mod.rs:1885`

Interfaces:
- Produces, in `nfs/wiki_declaration.rs`: `pub(crate) const INDEX_NOTE: &str = "index";`, `pub(crate) const LOG_NOTE: &str = "log";`, `pub(crate) fn is_reserved_note(path: &VaultPath) -> bool` and `impl WikiDeclaration { pub(crate) fn is_page(&self, path: &VaultPath) -> bool }`. `is_page` has the body of today's `is_wiki_page_of`. Every caller of `is_wiki_page_of(d, p)` calls `d.is_page(p)`.
- Produces: `PROP_DESCRIPTION` next to the other `PROP_*` constants, used in `card.rs` and `vault_cards.rs` in place of `"description"`.
- Produces: `pub(crate) fn journal_date_in(journal: &VaultPath, note: &VaultPath) -> Option<NaiveDate>` in `core/src/dates.rs`. Keep today's signature.
- Produces: `index_text(card: &Card) -> String`, `index_keywords(card: &Card) -> String` and `section_keywords(card: &Card, ..) -> ..` as `pub(crate)` free functions in `core/src/index/cards.rs`. Keep today's parameters and return types.
- After the task, no file under `core/src/index/` or `core/src/nfs/` names `crate::wiki`, `crate::wiki_okf` or `crate::vault_journal`.

- [ ] Step 1: Record the baseline count of the `kimun_core` suite.
- [ ] Step 2: Search the core tests for a test of a wiki page whose path case differs from the declaration. If none exists, write `a_wiki_page_matches_the_declaration_in_any_case` next to the `is_wiki_page_of` tests: declaration folders `/Wiki` and `/Sources`, and `/wiki/Queues.md` is a page. It passes today. It guards the move.
- [ ] Step 3: Make the moves in the Interfaces block. The SC13 half is the `Card` methods and `PROP_DESCRIPTION`. If it grows the task past about 80 changed lines, skip it and say so in the report.
- [ ] Step 4: Run `grep -rn 'crate::wiki\b\|crate::wiki_okf\|crate::vault_journal' core/src/index core/src/nfs`. Expected: no output.
- [ ] Step 5: Run the suite. These tests prove the behavior is unchanged: `index::tests::index_and_log_are_not_wiki_pages`, `index::tests::the_declared_log_and_schema_notes_are_not_wiki_pages`, the `wiki_okf::tests` for reserved names, `tests/vault.rs::renaming_journal_note_updates_implicit_date`, `card::tests::wiki_card_reads_description`, `tests/wiki_index.rs::index_line_escapes_brackets_and_joins_lines`, `tests/vault.rs::card_keywords_make_a_note_findable` and `card_change_replaces_the_words_on_the_sections`.
- [ ] Step 6: Run the gates.

## Task 6: Fix P7, a wiki index or log note takes no card, and record SC11

Files:
- Modify: `core/src/vault_cards.rs:57`, `core/src/index/mod.rs:795`
- Test: `core/src/tests/vault.rs`
- Modify: `design/specs/2026-12-01-local-retrieval-design.md`

Interfaces:
- Consumes: `is_reserved_note` and `WikiDeclaration` from task 5.
- Produces: `pub(crate) fn is_wiki_reserved_note(&self, path: &VaultPath) -> bool` on the index, next to `is_wiki_page`. It is true for an `index` or `log` note under the declared wiki folder.

- [ ] Step 1: Write `write_card_refuses_a_wiki_index_or_log_note` in `core/src/tests/vault.rs`. Set it up as `wiki_frontmatter_is_the_card` does (line 2878): write the declaration with `/sources` and `/wiki` before `make_vault`. Create `/wiki/index.md`, `/wiki/bees/log.md` and `/notes/index.md`, each with 80 words of text. Assert that `write_card` returns `CardError::Invalid(_)` for the first two, and that no card file exists for them. Assert that `write_card` returns `Ok(())` for `/notes/index.md`.
- [ ] Step 2: Run it. Expected: FAIL, because `/wiki/index.md` takes a card today. Record the RED run.
- [ ] Step 3: Add `is_wiki_reserved_note`, and refuse in `write_card` right after the wiki page check, with this message: `"{path} is a generated wiki note. OKF decision 31 keeps cards off index and log notes."`.
- [ ] Step 4: Run the suite. Expected: the new test passes. `stale_card_is_refused`, `invalid_card_is_refused`, `write_card_is_refused_when_switched_off` and `wiki_frontmatter_is_the_card` pass unchanged.
- [ ] Step 5: Add a dated amendment to the local retrieval spec, next to rule 19 of the card lifecycle. It records three things. Four checks read the wiki layout that the index reads at vault open: the card guard, the card summary, the scan and the index card filter. So after `wiki init`, a new page can still take and index a card until the vault reopens. `write_card` now refuses a generated `index` or `log` note under the wiki folder. A card file placed by hand next to such a note is still indexed.
- [ ] Step 6: Run the gates.

## Task 7: card rules leave `VaultSync` (SC6, SC8)

Files:
- Create: `core/src/sync/cards.rs`
- Modify: `core/src/sync/mod.rs:95-223`
- Modify: `core/src/card.rs`, `core/src/vault_cards.rs:69,182`, `core/src/nfs/cards.rs:407-408`, `core/src/sync/mod.rs:184`

Interfaces:
- Produces: `card_changes` and `handle_orphans` in `core/src/sync/cards.rs`, with today's signatures. They stay methods of `VaultSync` (an `impl VaultSync` block in the new file) or become free functions that take what they need. Choose the form with the smaller diff.
- Produces: `pub(crate) fn source_hash_matches(stored: &str, hash: &str) -> bool` in `core/src/card.rs`. It trims both sides and compares without case. All four sites call it.

- [ ] Step 1: Record the baseline count of the `kimun_core` suite.
- [ ] Step 2: Move the two functions with no logic change.
- [ ] Step 3: Add `source_hash_matches`, with a unit test `source_hash_matches_ignores_case_and_spaces`, and use it at the four sites.
- [ ] Step 4: Run the suite. These tests prove the behavior is unchanged: `tests/vault.rs::an_externally_moved_note_gets_its_card_back`, `two_notes_with_the_same_text_get_no_reattached_card`, `an_old_orphan_card_is_removed_with_its_conflict_copies`, `a_folder_scan_never_removes_cards`, `a_full_scan_with_read_errors_keeps_orphan_cards`, `a_wiki_pages_stray_card_survives_a_full_scan`, `stale_card_is_refused`, `card_status_turns_stale_when_the_note_changes` and `conflict_copy_without_matching_hash_keeps_the_later_card`.
- [ ] Step 5: Run the gates.

## Task 8: narrow the settings readers (SC9)

Start this task only after the LLM preferences plan merges.

Amendment after the merge: LLM preferences added `read_retrieval_settings_blocking` and `write_write_cards` in `core/src/nfs/retrieval_settings.rs`, exported from `core/src/lib.rs`. Preferences calls them with a workspace path, without an open vault, and it can target a workspace other than the open one. So these two stay exported free functions. A vault-scoped caller uses the new `NoteVault` method instead.

Files:
- Modify: `core/src/lib.rs` (the `retrieval_settings` and `synonyms` export lines), `core/src/nfs/mod.rs:7`, `core/src/nfs/synonyms.rs`, `core/src/nfs/retrieval_settings.rs`, `core/src/vault_cards.rs:12`
- Modify: `tui/src/agent/run/mod.rs:215`

Interfaces:
- Produces: `pub async fn retrieval_settings(&self) -> Result<RetrievalSettings, _>` on `NoteVault`, in the same file and shape as the pinned notes and saved searches methods. Use the error type that `read_retrieval_settings` returns today.
- Produces: the synonyms module is `pub(crate)`, and `kimun_core` no longer exports `Synonyms` or `read_synonyms`. The async `read_retrieval_settings` is no longer exported.
- Unchanged: `read_retrieval_settings_blocking` and `write_write_cards` stay exported. Their doc comments say they take a workspace path because Preferences edits a workspace that may not be open.

- [ ] Step 1: Record the baseline counts of the `kimun_core`, `kimun-notes` and `kimun-gui` suites.
- [ ] Step 2: Make the changes. The agent call site becomes `vault.retrieval_settings().await`.
- [ ] Step 3: Run the suites. These tests prove the behavior is unchanged: `retrieval_settings::tests`, `synonyms::tests`, `agent::run::tests::write_cards_override_off_beats_the_vault_switch`, `logic::preferences::tests` and the GUI `preferences_tests`.
- [ ] Step 4: Run the gates.

## Task 9: path moves use `VaultPath::relocated` (SC1)

Files:
- Modify: `core/src/index/mod.rs:458-465`, `core/src/nfs/pinned_notes.rs:254-294`, `core/src/note_rename.rs:276`

Interfaces:
- Consumes: `VaultPath::relocated` and `VaultPath::is_at_or_below`, unchanged.
- Produces: no new names. The `dir_prefix` in `pinned_notes.rs` is deleted. The `dir_prefix` at `index/mod.rs:2184` stays, because the SQL `LIKE` queries use it.

- [ ] Step 1: Record the baseline count of the `kimun_core` suite.
- [ ] Step 2: Replace the string-prefix code with `relocated` and `is_at_or_below`. Change the `moved` closure in `note_rename.rs` to `relocated` to match `vault_wiki_moves.rs:167`.
- [ ] Step 3: Run the suite. These tests prove the behavior is unchanged: `pinned_notes::tests::directory_rename_rewrites_entries_beneath_it`, `directory_rename_matches_regardless_of_absoluteness`, `remove_under_directory_drops_descendants_only`, `tests/vault.rs::moving_directory_into_wiki_sets_kind_wiki` and the `vault_path::tests::relocated_*` tests.
- [ ] Step 4: Run the gates.

## Task 10: `matched_by` says what matched (SC4)

Files:
- Modify: `core/src/vault_fused.rs:46,138` and `core/src/lib.rs:116`
- Modify: `tui/src/agent/tools/runner.rs:192,475`, `tui/src/cli/commands/mcp/mod.rs:899`

Interfaces:
- Produces: `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum MatchedBy { Query(usize), Embedding(usize) }` in `core/src/vault_fused.rs`, exported from `kimun_core`. Both indexes are 0-based. `FusedHit::matched_by` becomes `Vec<MatchedBy>`. `rrf` and `is_weak` keep their plain indexes inside core and convert at the end.
- Produces: `fn matched_label(m: &MatchedBy) -> String` in the runner, with today's labels.

- [ ] Step 1: Record the baseline counts of `kimun_core` (with and without `--features embeddings`) and `kimun-notes`.
- [ ] Step 2: Make the change. Correct the field doc at line 46.
- [ ] Step 3: Run the suites. These tests prove the behavior is unchanged: `runner::tests::embedding_lists_are_labelled_apart_from_the_queries`, `runner::tests::search_tool_reports_matched_by_and_weak`, `mcp::tests::mcp_matched_by_uses_query_labels`, the `matched_by` test near `core/src/tests/vault.rs:2526` and the test near `core/src/embeddings.rs:424`. Assertions change from numbers to `MatchedBy` values only.
- [ ] Step 4: Run the gates.

## Task 11: `MoveReport` becomes a struct (SF4)

Files:
- Modify: `tui/src/logic/file_ops.rs:169`, `tui/src/components/dialogs/move_dialog.rs:183-195`, `tui/src/components/dialogs/rename_dialog.rs:142-154`, `gui/src/workspace/file_ops.rs:475`

Interfaces:
- Produces: `pub struct MoveReport { pub op: FileOp, pub notice: Option<String> }` in `tui/src/logic/file_ops.rs`, and one TUI function that sends a move result. It covers the success and the error branch that the two dialogs repeat today. Name it from what the dialogs send, for example `send_move_result(result, tx)`.

- [ ] Step 1: Record the baseline counts of the `kimun-notes` and `kimun-gui` suites.
- [ ] Step 2: Make the change.
- [ ] Step 3: Run the suites. These tests prove the behavior is unchanged: `logic::file_ops::tests`, `move_dialog` tests `a_valid_destination_is_checked_and_enter_moves` and `moving_the_sources_folder_flashes_the_declaration_notice`, `rename_dialog` test `renaming_the_log_note_sends_the_declaration_notice_as_a_long_flash`, and GUI `file_ops_tests::renaming_the_sources_folder_flashes_the_declaration_notice` and `a_rename_outside_the_declaration_flashes_no_notice`.
- [ ] Step 4: Run the gates.

## Task 12: `EditorScreen::new` resolves Ask once (SF2, reduced)

Files:
- Modify: `tui/src/app_screen/editor.rs:147-165,193-205`

Interfaces:
- Produces: no new names. `EditorScreen::new` builds with `Caps::default()` and then calls `refresh_ask()`, in place of its own copy of the resolve and push.

- [ ] Step 1: Record the baseline count of the `kimun-notes` suite.
- [ ] Step 2: Make the change. If `refresh_ask` cannot run inside `new` without a change in what the first frame shows, stop and report.
- [ ] Step 3: Run the suite. These tests prove the behavior is unchanged: `ask::availability::tests` and the `app_screen::editor` tests `the_ask_composer_reason_follows_llm_toml`, `refresh_ask_capability_disables_without_an_engine` and `ask_rail_entry_follows_llm_toml`.
- [ ] Step 4: Run the gates.

## Task 13: embeddings records and the eval cache key (P3, SF10)

Files:
- Modify: `design/adr/0072-embeddings-are-an-optional-fused-list-behind-a-feature-flag.md`
- Modify: `tui/Cargo.toml:99-101`, `core/Cargo.toml:63-65`
- Modify: `tui/examples/eval_retrieval.rs:178-183,203-208`

Interfaces:
- Produces: `fn eval_temp_path(abs: &Path, ext: &str) -> PathBuf` in `eval_retrieval.rs`. Both the index and the embedding cache use it with the absolute vault path.

- [ ] Step 1: Add the amendment to ADR 0072. Decision 3 says that with the feature on, the app loads a Model2Vec model. Today only the eval runner loads it, through `set_embeddings` in `tui/examples/eval_retrieval.rs`. Ask does not use section embeddings until they are keyed by vault.
- [ ] Step 2: Correct both `Cargo.toml` comments to say the same.
- [ ] Step 3: Add `eval_temp_path` and use it at both sites.
- [ ] Step 4: Run `cargo check -p kimun-notes --features embeddings --examples`. Expected: it compiles with no warnings. There are no tests for the eval runner.
- [ ] Step 5: Run the gates.

## Task 14: LLM configuration cleanup (SA4 config part, SA7, Fix SF5)

Start this task only after the LLM preferences plan merges. Rebase first, and check every line number and function name below against the new code. If LLM preferences already removed or changed an item, say so in the report and skip that item.

Files:
- Modify: `tui/src/agent/config.rs`. The functions to check are `save_llm_settings` (line 112), private `save_to` (116), `LlmFileView::key_source` (263), `write_path` (269), `load_llm_file` (311), `save_llm_fields` (342) and `set_llm_key` (398). The "unknown provider" text is at lines 161 and 323. The key rule is at line 176.
- Modify: `tui/src/agent/llm.rs` (`provider == "openrouter"` at 505, the `&str` provider in `no_answer_error` and the reply parsers near 485, 803, 832 and 848)
- Modify: `tui/src/cli/commands/llm.rs:42,138`
- Modify: `tui/src/logic/preferences.rs` (`key_hint`, about line 446, added by LLM preferences: a third copy of the no-key rule)

Interfaces:
- Produces: `pub fn needs_key(provider: Provider, base_url: Option<&str>) -> bool` in `config.rs`, and `impl LlmFields { pub fn needs_key(&self) -> bool }` that calls it. The free function returns `!(provider == Provider::OpenAi && is_other_host(provider, base_url))`. The Preferences key hint calls the free function with its provider and effective base URL. `is_other_host` goes back to private if nothing else needs it. The Ask key check and `kimun llm set` both call it.
- Produces: `fn unknown_provider(name: &str) -> String` in `config.rs`, used at both sites and by `cli/commands/llm.rs:42`.
- Produces: `Provider` in place of `&str` in `agent/llm.rs`.
- Deleted: each of the seven functions in the Files block that still has no caller outside tests. Keep `load_llm_settings` and `load_embedding_model_path`, because `examples/eval_retrieval.rs` calls them. The two `Debug` impls stay as they are.

- [ ] Step 1: Record the baseline count of the `kimun-notes` suite.
- [ ] Step 2: Write `set_shows_the_key_hint_for_openai_on_its_own_host` in the `cli/commands/llm.rs` tests. Use `provider = "openai"`, `base_url = "https://api.openai.com/v1"`, no key in the file and no key in the environment. Assert that the output of `set` contains "Set the key with `kimun llm key`". Write `needs_key_follows_the_host` in the `config.rs` tests. For `openai`, it expects `true` with no base URL and `true` with `https://api.openai.com/v1`. It expects `false` with `http://localhost:11434/v1`. For `openrouter`, it expects `true` with any base URL.
- [ ] Step 3: Run both. Expected: the CLI test fails, because the CLI hides the hint whenever a base URL is set. The `config.rs` test fails to compile, because `needs_key` does not exist. Record the RED runs.
- [ ] Step 4: Add `needs_key` and use it at all three sites. The Preferences key hint keeps its current results, and `logic::preferences::tests` proves it.
- [ ] Step 5: Pass `Provider` through `agent/llm.rs`, and add `unknown_provider`.
- [ ] Step 6: Delete the functions with no caller. Move the tests `saving_keeps_the_embedding_model_path` and `save_then_load_round_trips_with_reasoning` to `save_fields_at`.
- [ ] Step 7: Run the suite. Expected: the two new tests pass. These tests prove the rest is unchanged: `agent::config::tests` (21, including `parse_error_does_not_echo_api_key`), `agent::llm::tests` (47), the `cli/commands/llm.rs` tests (12, including the local server test) and `logic::preferences::tests` (60).
- [ ] Step 8: Run the gates.
