# Ask proposal cards, slice 1: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Ask model proposes note actions as one group card in the TUI Thread. The user ticks items and presses Confirm. Core then runs them with a backup.

**Architecture:** The server adds a `propose_action` tool, gated by a request flag, and returns an ordered `proposals` list with the answer. The TUI turns each proposal into a core `VaultAction`, shows a group card, and runs the ticked items in order through `NoteVault::apply_action`. That core method forces backup and source protection.

**Tech Stack:** Rust workspace (`core`, `server`, `tui`), serde JSON, ratatui, tokio.

**Spec:** `specs/2026-11-29-ask-wiki-actions-design.md`. Also read ADR 0067 in `/home/nico/Development/kimun/adr/`.

## Global Constraints

- The server never reads or writes the vault (ADR 0018). The tool loop gets no client-run tools (ADR 0065).
- Group cap: 15 actions. Loop limits stay at 5 rounds and 4 calls per round.
- Slice 1 action kinds: `create_note`, `append_note`, `rename_note` (also covers move), `set_property`, `remove_property`. No overwrite, replace, or delete.
- Every action Ask runs forces `backup` and `protect_sources` on, even though the TUI leaves both off.
- The request field is `allow_actions: bool`, default false. An old server or an old client must work as before.
- All vault paths use `VaultPath`. Do not hardcode `.md` or `/`. The TUI calls no `rename`, `copy`, `remove_*`, or `create_dir*` itself (`.github/scripts/check-host-fs.py`).
- TUI style: no underlines and no special glyphs. Use `Theme::action()` and `clickable::register`.
- Run `rtk cargo ...` forms through the normal hook. Run the full CI gate set from memory before any push.

## Review Focus

1. A proposal path that does not parse as a `VaultPath` (empty, absolute, with `..`, or with a stray `.md`). Expected: the TUI drops it and the card says how many items it dropped.
2. The note changed between the proposal and the confirm (a create target now exists, a rename target exists, an append target is gone). Expected: that item fails with a plain message, the group stops, and earlier items stay done.
3. One group creates a note and then appends to it, or the reverse order. Expected: items run in list order, so create-then-append works and append-then-create fails at the append.
4. The user presses Confirm twice, or confirms while the group is already running. Expected: the group runs once.
5. The user regenerates the turn or starts a new thread while a group is pending. Expected: the group goes away with its turn, and nothing runs.

---

### Task 1: Core `VaultAction` and `apply_action`

**Files:**
- Create: `core/src/vault_actions.rs`
- Modify: `core/src/lib.rs` (add `mod vault_actions;` and `pub use vault_actions::VaultAction;`)
- Test: inline `#[cfg(test)]` in `core/src/vault_actions.rs`, using the same temp-vault helper as the neighbors in `core/src/vault_wiki.rs`

**Interfaces:**
- Produces:
  - `pub enum VaultAction { CreateNote { path: VaultPath, text: String }, AppendNote { path: VaultPath, text: String }, RenameNote { from: VaultPath, to: VaultPath }, SetProperty { path: VaultPath, key: String, value: String }, RemoveProperty { path: VaultPath, key: String } }` (derive `Debug, Clone, PartialEq`)
  - `impl NoteVault { pub fn automated(&self) -> NoteVault; pub async fn apply_action(&self, action: &VaultAction) -> Result<(), VaultError>; }`

- [ ] **Step 1: Write the failing tests.** Names and assertions:
  - `append_makes_a_backup_even_when_the_vault_has_backups_off`: build a vault with `backup=false` and apply `AppendNote`. Then assert that a backup file exists for the note. Use the helper that the `nfs` backup tests use.
  - `rename_of_a_source_is_refused`: declare a sources folder, apply `RenameNote` on a note in it, assert `Err` with the protected-source error that `ensure_rename_not_protected` returns.
  - `create_in_the_sources_folder_is_refused`: apply `CreateNote` into the declared sources folder, assert `Err`.
  - `create_on_an_existing_note_fails_with_note_exists`: assert `Err(VaultError::NoteExists { .. })` (use the real variant name).
  - `set_property_then_remove_property_round_trips`: assert the property value after set, and `Ok(())` after remove.
  - `remove_of_a_missing_property_is_an_error`: `remove_property` returns `Ok(false)`, so `apply_action` must return an error with a plain message. Assert the message names the key.
- [ ] **Step 2: Run** `cargo test -p kimun_core vault_actions` and make sure that it fails to compile or fails.
- [ ] **Step 3: Implement.** `automated(&self)` clones the vault and sets `backup = true` and `protect_sources = true` (both are plain `bool` fields, and `NoteVault` derives `Clone`). First make sure that cloning is cheap (shared handles, no re-open of the index). If it is not, add a private `with_flags` that shares the same handles. `apply_action` calls `self.automated()` and maps each variant to a core call. Create goes to `create_note`, after a protection test of the new path against the sources folder. Reuse the helper in `core/src/vault_guard.rs`, or add `ensure_new_not_protected` beside the two that exist. Append goes to `append_to_note(path, text, None)`. Rename goes to `rename_note`. Set goes to `set_property_from_input`, with the same `PropertyInput` and `FrontmatterFormat` calls that the CLI uses for `set_property` in `tui/src/cli/commands/`. Remove goes to `remove_property`.
- [ ] **Step 4: Run** `cargo test -p kimun_core vault_actions` and make sure that it passes. Then run `cargo clippy -p kimun_core --all-targets`.
- [ ] **Step 5: Commit** `feat(core): apply an Ask action as an automated edit`

---

### Task 2: Server proposal type, parse, and filter

**Files:**
- Create: `server/src/proposal.rs`
- Modify: `server/src/lib.rs` (add `mod proposal;`, re-export `Proposal`), `server/src/tools.rs` (`ToolCall::Propose(Proposal)`, `parse_call`, `tool_specs`)
- Test: inline in `proposal.rs` and `tools.rs`

**Interfaces:**
- Produces:
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] #[serde(tag = "kind", rename_all = "snake_case")] pub enum Proposal { CreateNote { path: String, text: String }, AppendNote { path: String, text: String }, RenameNote { from: String, to: String }, SetProperty { path: String, key: String, value: String }, RemoveProperty { path: String, key: String } }`
  - `pub const MAX_PROPOSALS: usize = 15;`
  - `pub fn filter(proposals: Vec<Proposal>, sources_folder: Option<&str>) -> (Vec<Proposal>, usize)` returning the kept list and the number dropped.
  - `pub fn tool_specs(allow_actions: bool) -> Vec<ToolSpec>` replaces `tool_specs()`. With `false` it returns the four read tools. With `true` it adds `propose_action`, whose schema is one object with `kind` (enum of the five kinds) and the fields of each kind.
- Consumes: `ToolSpec`, `parse_call`, `required_str`, `str_arg` in `server/src/tools.rs`.

- [ ] **Step 1: Write the failing tests.**
  - `tool_specs_without_the_flag_has_four_tools` and `tool_specs_with_the_flag_adds_propose_action` (assert names).
  - `parse_call_reads_a_propose_action` for each of the five kinds, and `parse_call_rejects_a_propose_action_with_a_missing_field` (assert `Err` text names the field) and `parse_call_rejects_an_unknown_kind`.
  - `filter_drops_a_path_inside_the_sources_folder` (create, append, rename-from, set, remove: assert each is dropped and counted).
  - `filter_keeps_at_most_fifteen` (20 in, 15 out, 5 dropped).
  - `filter_keeps_the_order`.
- [ ] **Step 2: Run** `cargo test -p kimun-server proposal` and `cargo test -p kimun-server tools` and make sure that they fail.
- [ ] **Step 3: Implement** as in Interfaces. If the normalized lowercase form of a path starts with the folder plus a separator, the path is inside the sources folder. Reuse the core path helpers (the server already depends on core types) and do not hardcode `/`. Update every caller of `tool_specs()`.
- [ ] **Step 4: Run** the same tests and make sure that they pass.
- [ ] **Step 5: Commit** `feat(server): the propose_action tool and the proposal filter`

---

### Task 3: Server loop, request flag, and response field

**Files:**
- Modify: `server/src/agent.rs` (`run` near l.149, the `runner.run` site near l.239, `AgentOutcome`, and `system_prompt` near l.486), `server/src/lib.rs` (`Answer`, `KimunRag::answer`), `server/src/handlers.rs` (`AnswerRequest` l.94, `answer_result_json` l.355, the stream and polled paths)
- Test: `server/src/agent.rs` tests with `FakeLlm`, and `server/src/handlers.rs` tests next to `answer_result_json_carries_the_trail`

**Interfaces:**
- Consumes: Task 2 (`Proposal`, `filter`, `tool_specs(allow_actions)`, `ToolCall::Propose`).
- Produces:
  - `AnswerRequest.allow_actions: bool` with `#[serde(default)]`.
  - `AgentOutcome.proposals: Vec<Proposal>` and `Answer.proposals: Vec<Proposal>`.
  - `agent::run(..., allow_actions: bool, ...)` with the flag placed after `vault_context`.
  - JSON field `"proposals": [...]` in `answer_result_json`. The field is always present, and the list is empty when there are none.

- [ ] **Step 1: Write the failing tests.**
  - `a_propose_call_is_queued_and_the_model_gets_a_queued_result`: script `FakeLlm` with one `propose_action` call and then a final text. Assert `outcome.proposals.len() == 1` and that the tool message the model saw contains `queued for confirmation`.
  - `without_the_flag_the_propose_tool_is_not_offered`: assert `llm.chats` tools length is 4.
  - `proposals_over_the_cap_are_dropped_and_the_answer_says_so`: 20 calls over several rounds (respect 4 calls per round and 5 rounds, so use a scripted 4x5 and a cap of 15). Assert 15 kept.
  - `a_proposal_in_the_sources_folder_is_dropped`: give `VaultContext.declaration` a sources folder.
  - `answer_result_json_carries_proposals` and `answer_request_defaults_allow_actions_to_false`.
  - `the_single_pass_fallback_returns_no_proposals`.
- [ ] **Step 2: Run** `cargo test -p kimun-server` and make sure that the new tests fail.
- [ ] **Step 3: Implement.** In the loop at the `runner.run` site, handle `ToolCall::Propose` without `ToolRunner`. Push the proposal to a local list and return the text `queued for confirmation. You cannot see the outcome in this turn.` After the loop, apply `filter` once. Take the sources folder from `vault_context.declaration` if the declaration exists. If `allow_actions` is true, add one sentence to `system_prompt`. The sentence tells the model to propose only what the user asked for, never to repeat a proposal, and to say in the answer text what the proposals do. Keep the citation rules unchanged.
- [ ] **Step 4: Run** `cargo test -p kimun-server` and make sure that everything passes.
- [ ] **Step 5: Commit** `feat(server): carry proposed actions in the answer`

---

### Task 4: TUI client DTO and the action group state

**Files:**
- Modify: `tui/src/server_client/dto.rs` (`QueryRequest` l.63, `AnswerResult` l.248), `tui/src/server_client/mod.rs` (`ask_with_context` l.404)
- Create: `tui/src/ask/actions.rs` (no drawing code, so the GUI can share it under ADR 0049)
- Modify: `tui/src/ask/mod.rs` (`Turn` l.140, `Thread::complete` l.214)
- Test: inline in `tui/src/ask/actions.rs` and `tui/src/ask/mod.rs`

**Interfaces:**
- Consumes: `kimun_core::VaultAction` (Task 1) and the server `proposals` JSON (Task 3).
- Produces:
  - `QueryRequest.allow_actions: bool`. The field is sent only when true, so an old server sees no change. The TUI sets it to true in `ask_with_context`.
  - `AnswerResult.proposals: Vec<ProposedAction>` with `#[serde(default)]`. `ProposedAction` mirrors the server `Proposal` (same serde tags).
  - In `tui/src/ask/actions.rs`:
    - `pub enum ItemState { Pending, Done, Failed(String), NotRun }`
    - `pub struct ActionItem { pub action: VaultAction, pub label: String, pub ticked: bool, pub state: ItemState }`
    - `pub enum GroupState { Open, Running, Finished, Dismissed }`
    - `pub struct ActionGroup { pub items: Vec<ActionItem>, pub dropped: usize, pub state: GroupState }`
    - `pub fn ActionGroup::from_proposals(p: Vec<ProposedAction>) -> Option<ActionGroup>`. It returns `None` if the list is empty after the bad paths are dropped.
    - `ActionGroup::toggle(&mut self, index: usize)`
    - `ActionGroup::dismiss(&mut self)`
    - `ActionGroup::begin(&mut self) -> Option<Vec<(usize, VaultAction)>>`. The first call returns the ticked items and sets `Running`. If the state is not `Open`, it returns `None`.
    - `ActionGroup::finish(&mut self, results: Vec<(usize, Result<(), String>)>)`
  - `Turn.actions: Option<ActionGroup>`. `Thread::complete(..., actions: Option<ActionGroup>)` stores it. `Thread::regenerate` clears it.

- [ ] **Step 1: Write the failing tests.**
  - `from_proposals_drops_an_unparsable_path_and_counts_it` (Review Focus 1).
  - `from_proposals_returns_none_for_an_empty_list`.
  - `toggle_flips_one_item_and_ignores_an_index_out_of_range`.
  - `begin_returns_ticked_items_once` (second call returns `None`) (Review Focus 4).
  - `begin_returns_none_after_dismiss`.
  - `finish_marks_done_failed_and_not_run_in_order` (first failure marks the rest `NotRun`) (Review Focus 2 and 3).
  - `regenerate_clears_the_group` (Review Focus 5).
  - `answer_result_parses_without_a_proposals_field` and `query_request_omits_allow_actions_when_false`.
- [ ] **Step 2: Run** `cargo test -p kimun --lib ask::` (the TUI package name is the one in `tui/Cargo.toml`) and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces. Build the `label` from the action in plain words (for example `Create notes/idea`, `Append to notes/idea`, `Rename a to b`, `Set status on notes/idea`). Build each `VaultPath` through the core path constructor, never by string concatenation.
- [ ] **Step 4: Run** the same tests and make sure that they pass.
- [ ] **Step 5: Commit** `feat(tui): the Ask action group state and DTOs`

---

### Task 5: TUI run job and message routing

**Files:**
- Modify: `tui/src/ask/jobs.rs`, `tui/src/logic/message.rs` (`AskData` l.268), `tui/src/components/ask_thread.rs` (`handle_data`), `tui/src/app_screen/ask.rs` (routing l.91), `tui/src/logic/ask_flow.rs` as needed
- Test: `tui/src/ask/jobs.rs` (stub vault or temp vault, same style as the existing job tests), `tui/src/components/ask_thread.rs`

**Interfaces:**
- Consumes: Task 1 (`apply_action`) and Task 4 (`ActionGroup`).
- Produces:
  - `AskData::AnswerReady` carries the group: change `result: Result<(String, Vec<AskSource>), String>` to also hold `Option<ActionGroup>`. Update every constructor and match (`app_screen/editor.rs:~4229` tests too).
  - `AskData::ActionsDone { turn_id: u64, results: Vec<(usize, Result<(), String>)> }`.
  - `pub async fn run_actions(vault: Arc<NoteVault>, turn_id: u64, items: Vec<(usize, VaultAction)>, tx: AppTx)` in `tui/src/ask/jobs.rs`. It runs items in order with `vault.apply_action`, stops at the first `Err`, and sends one `ActionsDone`.

- [ ] **Step 1: Write the failing tests.**
  - `run_actions_runs_in_order_and_stops_at_the_first_failure` (temp vault: create ok, append ok, rename to an existing target fails, the next item is absent from `results`).
  - `run_actions_makes_a_backup_for_an_append`.
  - `actions_done_updates_the_group_on_the_right_turn` and `actions_done_for_a_removed_turn_is_ignored` (Review Focus 5).
- [ ] **Step 2: Run** `cargo test -p kimun --lib ask::jobs` and make sure that the new tests fail.
- [ ] **Step 3: Implement.** Use the vault handle the Ask code already holds. If a screen owns `Arc<NoteVault>`, pass a clone. Do not call any filesystem function in the TUI.
- [ ] **Step 4: Run** the TUI lib tests: `cargo test -p kimun --lib` and make sure that everything passes.
- [ ] **Step 5: Commit** `feat(tui): run a confirmed Ask action group through core`

---

### Task 6: TUI card rendering, keys, and mouse

**Files:**
- Modify: `tui/src/components/ask_thread.rs` (`RowSlot` l.65, `render_turns` l.575, `handle_turns_key` l.~290, `handle_mouse` l.344, `click_turns` l.416, `sync_actions` l.401)
- Test: `tui/src/components/ask_thread.rs` (`mod rendering`, `test_panel()`, `find_text`)

**Interfaces:**
- Consumes: Task 4 (`ActionGroup`, `toggle`, `begin`, `dismiss`) and Task 5 (`run_actions`, `ActionsDone`).
- Produces:
  - `RowSlot::CardItem { turn_id: u64, index: usize }`, `RowSlot::CardConfirm(u64)`, `RowSlot::CardDismiss(u64)`.
  - Card layout under the answer of its turn: a heading line (`Proposed changes`), one line per item (`[x] label` or `[ ] label`, then the state word after a run: `done`, `failed: <message>`, `not run`), a note line when `dropped > 0` (`N proposed items were not valid and are hidden`), and a line with the two chips `Confirm` and `Dismiss` (hidden after the group is `Finished` or `Dismissed`).
  - Keys when the selected turn has an `Open` group: `1` to `9` toggle item n, `c` confirms, `x` dismisses. Make sure that these keys do not clash with `y`, `e`, `r`, `n`, `i`, `/`, `j`, `k`. Mouse: a click on an item toggles it, a click on a chip acts. Chips use `Theme::action()` and `clickable::register`.

- [ ] **Step 1: Write the failing tests.**
  - `card_renders_items_and_both_chips_for_an_open_group`.
  - `card_shows_the_hidden_count_when_items_were_dropped`.
  - `pressing_a_digit_toggles_that_item_and_c_confirms_only_ticked_items`.
  - `x_dismisses_and_the_chips_disappear`.
  - `a_second_c_after_confirm_sends_no_second_job` (Review Focus 4).
  - `clicking_an_item_toggles_it_and_clicking_confirm_sends_the_job`.
  - `a_finished_group_shows_done_failed_and_not_run_words`.
- [ ] **Step 2: Run** `cargo test -p kimun --lib components::ask_thread` and make sure that the new tests fail.
- [ ] **Step 3: Implement.** Follow the existing `RowSlot::Answer` hit-testing pattern for `row_map`. Keep the card in the scroll flow of its turn so `follow_bottom` still works.
- [ ] **Step 4: Run** `cargo test -p kimun --lib` and make sure that everything passes. Then run `cargo clippy --workspace --all-targets` and `cargo fmt --check`.
- [ ] **Step 5: Hand test in the TUI** against a running server with an LLM: ask "create a note called scratch/idea with one line about tests, and append a second line". Make sure that one group card appears, that unticking works, that Confirm creates the note, and that a backup exists after the append. This step cannot be covered by tests, because the model's choice is not scripted.
- [ ] **Step 6: Commit** `feat(tui): the Ask action group card`

---

### Task 7: Docs, glossary, and ADR

**Files:**
- Modify: `CONTEXT.md` (the **Proposed action** entry near l.505, and a new **Action group** entry), `docs/content/using-kimun/wiki.md` (section "Ask and the wiki", near l.316)
- Modify (outside this worktree, not tracked): `/home/nico/Development/kimun/adr/0067-the-ask-model-proposes-and-the-app-executes-after-confirmation.md`

- [ ] **Step 1: Update `CONTEXT.md`.** Add **Action group**: the ordered list of proposed actions that one answer carries, shown as one card, at most 15 items. Add to **Proposed action** that Ask runs it with backup and source protection forced on.
- [ ] **Step 2: Update `docs/content/using-kimun/wiki.md`.** In "Ask and the wiki", describe the card, the keys (`1` to `9`, `c`, `x`), that nothing runs before Confirm, that backups are the way back, and that Ask never edits a source. Write for end users only.
- [ ] **Step 3: Amend ADR 0067.** Add an amendment dated 2026-11-29 that records: the TUI ships first (reversing decision 8), the group card with a cap of 15, forced `protect_sources`, the `allow_actions` request field and `propose_action` tool, and the plan for the "revise page" action.
- [ ] **Step 4: Run** the docs gates from memory (docs build and link check) and make sure that they pass.
- [ ] **Step 5: Commit** the `CONTEXT.md` and docs changes: `docs: Ask proposal cards`. Do not add the ADR file to the commit.

---

## Self-review

- Spec coverage: decisions 1, 4, 5, 10, 11, 12 and the wire design have tasks 1 to 6. Decisions 2, 3, 6, 7, 8, 9 belong to slices 2 and 3 on purpose. Decision 2 has no gate yet because slice 1 has only plain actions, which work in every vault.
- Unknowns that the implementer must settle in code: whether `NoteVault::clone` is cheap (Task 1), the exact `PropertyInput` call (Task 1), the TUI package name for `cargo test -p` (Task 4), and whether Ask code already holds an `Arc<NoteVault>` (Task 5).
- Names are consistent across tasks: `Proposal` (server), `ProposedAction` (TUI DTO), `VaultAction` (core), `ActionGroup`, `ActionItem`, `ItemState`, `GroupState`, `AskData::ActionsDone`, `run_actions`, `allow_actions`.
