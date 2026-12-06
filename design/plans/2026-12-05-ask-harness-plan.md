# Ask harness Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ask creates notes from many sources, changes the vault behind a confirm step with a diff and an undo, and picks the right zone (sources, wiki, general vault).

**Architecture:** Core gains the new operations, the page hash, the zone rule, the undo record, and file extraction. The shared Ask code in `tui/src/ask` gains the diff, the coverage line, the zone label, and result feedback. The TUI and the GUI only draw them. Slices ship in risk order: visibility and safety first, new write power after, shared agent loop changes last.

**Tech Stack:** Rust, the `core`, `tui`, and `gui` crates, `ScriptedLlm` for model-free tests.

**Spec:** `design/specs/2026-12-05-ask-harness-design.md`. Decisions: `design/adr/0073-ask-is-a-harness-that-proposes-every-change-and-can-undo-a-group.md`.

## Global Constraints

- Core owns every filesystem operation on vault content. Put restore and extraction code in `kimun_core::nfs` or `kimun_core::system`. The TUI must not call `rename`, `copy`, `remove_file`, `create_dir*` or a truncating `write` (`.github/scripts/check-host-fs.py`).
- Use `VaultPath` for vault paths in core's public API. Never hardcode `.md` or `/`. Use the existing core functions.
- The agent never writes without a confirmed card. Delete needs its own explicit confirmation inside a group. A group stops at the first failure.
- Turn limits stay as they are: `MAX_TOOL_ROUNDS = 6`, `MAX_READS = 8`, `MAX_TOOL_CHARS = 240_000`, `MAX_PROPOSALS = 15`.
- Every task ends with these commands passing: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `python3 .github/scripts/check-host-fs.py`, and the tests of the task. Run clippy and test through `rtk proxy`.
- The owner commits. No task has a commit step.
- User-facing documentation in `docs/` changes with slices 3, 4, 5, and 6. Update it in the same task.

## Review Focus

- A note is edited by the user between proposal and Confirm. Expect a refusal and a new proposal, never an overwrite of the newer text.
- A group with one failing item and a later undo. Expect undo to restore only what ran.
- A source of exactly 30,000 characters and one of 30,001. Expect no coverage line for the first and a correct line for the second.
- A vault with no wiki declaration. Expect every new action to work and no wiki wording on any card.
- A wiki page edited by hand, then ingested again. Expect small revisions only, and the hand edit still in the page.

---

## Slice 1: Coverage line

### Task 1: Show the cut of a long source

**Files:**
- Modify: `tui/src/agent/context.rs:405-425` (`IngestSource`, `capped`)
- Modify: `tui/src/ask/mod.rs:113` (`Turn`), `tui/src/ask/ingest.rs`
- Modify: `tui/src/components/ask_thread.rs`, `gui/src/workspace/ask.rs` (draw the line)
- Test: `tui/src/agent/context.rs` tests, `tui/src/ask/ingest.rs` tests

**Interfaces:**
- Produces: `IngestSource.original_chars: usize` and `pub fn coverage_line(&self) -> Option<String>`. It returns `Some("Read the first 30,000 of 82,000 characters")` only when `truncated` is true. `Turn.coverage: Option<String>` carries it to both frontends.

- [ ] Write `coverage_line_is_none_at_exactly_the_cap` and `coverage_line_names_both_counts_above_the_cap` in `context.rs`. Assert the exact string above for 82,000 characters, with a thousands separator.
- [ ] Run `rtk proxy cargo test --workspace coverage_line`. Expect FAIL, the method is missing.
- [ ] Add `original_chars` and `coverage_line`. `capped()` sets `original_chars` before it cuts.
- [ ] Set `Turn.coverage` where the ingest follow-up turn starts. Draw it as one muted line under the answer in `render_card`-level code of both frontends. Add one render test in `ask_thread.rs` (`card_panel` helper) and one in `gui/src/workspace/ask_tests.rs`.
- [ ] Run the tests again. Expect PASS.

## Slice 2: Page hash

### Task 2: Store a hash next to `generated`

**Files:**
- Modify: `core/src/vault_wiki.rs:872` (`set_generated`), `core/src/wiki_okf.rs:61` (`read_generated`)
- Test: `core/src/tests/wiki_actions.rs`

**Interfaces:**
- Consumes: `body_hash(text: &str) -> String` from `core/src/wiki.rs:14`.
- Produces: `generated.hash` written by `set_generated`. `pub async fn is_hand_edited(&self, path: &VaultPath) -> Result<bool, VaultError>` on `NoteVault` in `core/src/vault_wiki.rs`. It is false when the page has no `generated.hash`, so old pages stay unflagged.

- [ ] Write `set_generated_writes_the_body_hash`, `is_hand_edited_is_false_right_after_an_action`, `is_hand_edited_is_true_after_a_body_edit`, and `is_hand_edited_is_false_for_a_page_without_a_hash`.
- [ ] Run `rtk proxy cargo test -p kimun_core is_hand_edited`. Expect FAIL.
- [ ] Extend `set_generated` and `read_generated` (`Generated` gets `hash: Option<String>`). Add `is_hand_edited`. A malformed `hash` is an `InvalidProperty` finding in `check_generated`, not a panic.
- [ ] Run the tests. Expect PASS. Run `wiki check` tests too: `rtk proxy cargo test -p kimun_core wiki_check`.

### Task 3: Refuse a whole-page rewrite of a hand-edited page

**Files:**
- Modify: `core/src/vault_actions.rs:211` (`run_action`), `tui/src/agent/proposal.rs` (guidance text of the tool spec in `tui/src/agent/tools/specs.rs`)
- Test: `core/src/tests/wiki_actions.rs`

**Interfaces:**
- Produces: `VaultError::HandEditedPage { path }`. `run_action` returns it for `CreateNote` over an existing page and, after Task 8, for `OverwriteNote`, when `is_hand_edited` is true. `ReviseNote` stays allowed.

- [ ] Write `overwrite_of_a_hand_edited_page_is_refused` (use `AppendNote` plus a manual body edit now, switch to `OverwriteNote` in Task 8) and `revise_of_a_hand_edited_page_is_allowed`.
- [ ] Run, expect FAIL. Implement the guard. Run, expect PASS.
- [ ] Add one sentence to the schema guidance in `core/src/wiki.rs` (the schema note text): "A page you did not write last is the user's page. Revise it in small steps."

## Slice 3: Diff and undo

### Task 4: Diff for every proposed action

**Files:**
- Create: `tui/src/ask/diff.rs`
- Modify: `tui/src/ask/actions.rs:108` (`ActionItem`), `:347` (`revise_previews`)
- Test: `tui/src/ask/diff.rs`

**Interfaces:**
- Produces: `pub enum DiffLine { Same(String), Added(String), Removed(String) }`, `pub fn line_diff(old: &str, new: &str) -> Vec<DiffLine>`, and `ActionItem.diff: Option<Vec<DiffLine>>`. The group builder fills it from the current note text for revise, append (added lines only), and create (all added). Rename shows a path change plus the notes whose links change. Property actions show one changed line.

- [ ] Write `line_diff_marks_added_and_removed_lines`, `line_diff_of_equal_text_is_all_same`, `revise_item_gets_a_diff_of_the_changed_span`, `rename_item_lists_the_notes_with_fixed_links`.
- [ ] Run, expect FAIL. Implement. Keep the diff in the shared Ask code. Run, expect PASS.

### Task 5: Draw the diff in both frontends

**Files:**
- Modify: `tui/src/components/ask_thread.rs:1225` (`render_card`), `gui/src/workspace/ask.rs:1414` (`render_card`)
- Test: `ask_thread.rs` (`card_panel`), `gui/src/workspace/ask_tests.rs`

- [ ] Write a render test in each frontend. Assert that an expanded item shows `-` and `+` lines, and that a collapsed item still shows the label.
- [ ] Run, expect FAIL. Draw added lines and removed lines with the existing theme colors (`Theme::action()` rules in the project notes: no underline, no fancy glyphs). Use the `expanded` flag that `ActionItem` already has. Run, expect PASS.
- [ ] Update the Ask page in `docs/`.

### Task 6: Backup references and restore in core

**Files:**
- Modify: `core/src/nfs/backup.rs:90` (`backup_note`), `core/src/lib.rs:556` (`backup_if_enabled`)
- Create: `core/src/nfs/undo.rs`
- Test: `core/src/nfs/undo.rs`

**Interfaces:**
- Produces: `backup_note` returns `Result<BackupRef, FSError>` where `pub struct BackupRef { pub note: VaultPath, pub file: SystemPath }`. `pub async fn restore_backup(workspace: &SystemPath, backup: &BackupRef) -> Result<(), FSError>`. Callers at `core/src/note_rename.rs:314` and `core/src/vault_wiki_moves.rs:210` ignore the value.

- [ ] Write `backup_note_returns_the_file_it_wrote`, `restore_backup_puts_the_old_text_back`, `restore_survives_a_same_day_second_backup` (two edits, two suffixes).
- [ ] Run, expect FAIL. Implement. Run, expect PASS. Run `check-host-fs.py`.

### Task 7: Group record and undo

**Files:**
- Create: `core/src/vault_undo.rs`
- Modify: `core/src/vault_actions.rs:115,135` (apply functions record what they touched), `tui/src/ask/jobs.rs:294` (`run_actions_with`), `tui/src/ask/session.rs` (undo entry point)
- Test: `core/src/tests/vault_undo.rs`, `tui/src/ask/jobs.rs` tests

**Interfaces:**
- Produces in core: `pub struct UndoRecord { pub changed: Vec<BackupRef>, pub created: Vec<VaultPath>, pub hashes: Vec<(VaultPath, String)> }`, `pub async fn undo(&self, record: &UndoRecord) -> Result<UndoReport, VaultError>`, `pub struct UndoReport { pub restored: Vec<VaultPath>, pub removed: Vec<VaultPath>, pub skipped: Vec<VaultPath> }`. `hashes` holds the hash of each note right after the group wrote it. Undo skips a note whose hash differs now.
- Produces in the app: `GroupState::Undone` and `pub fn undo_group(thread, vault, id, tx)` in `session.rs`. The Thread keeps one record, for the last confirmed group.

- [ ] Write `undo_restores_changed_notes_and_removes_created_ones`, `undo_skips_a_note_edited_after_the_group`, `undo_after_a_failed_item_restores_only_what_ran`, `undo_report_lists_skipped_notes`.
- [ ] Run, expect FAIL. Implement. Hold the record in memory and also write it under `.kimun/` (core, `nfs`) with the 30-day retention of backups, so a restart does not lose it. Run, expect PASS.
- [ ] Add an Undo button to the group card in both frontends after the group finishes. Add one render test each. Update `docs/`.

## Slice 4: New write actions

### Task 8: Overwrite, delete, and journal append

**Files:**
- Modify: `core/src/vault_actions.rs:15` (`VaultAction`), `:68` (`touched`), `:211` (`run_action`), `tui/src/agent/proposal.rs:13` (`Proposal`, `KINDS`), `tui/src/agent/tools/specs.rs`, `tui/src/ask/actions.rs:168,387` (`to_vault_action`, `label`)
- Test: `core/src/tests/vault_actions.rs`, `tui/src/agent/proposal.rs` tests

**Interfaces:**
- Produces: `VaultAction::OverwriteNote { path: VaultPath, text: String, expected_hash: String }`, `VaultAction::DeleteNote { path: VaultPath, expected_hash: String }`, `VaultAction::JournalAppend { date: Option<String>, text: String }`. New `VaultError::NoteChanged { path }`. The hash is `nfs::hash_text` of the note text that the model read.
- `OverwriteNote` refuses empty text, like the MCP `overwrite_note`. `JournalAppend` uses `journal_path().append(note_path_from(date))` with the default heading `"# <date>\n\n"`, as the MCP `journal` tool does.

- [ ] Write `overwrite_refuses_when_the_note_changed`, `overwrite_refuses_empty_text`, `delete_refuses_when_the_note_changed`, `delete_makes_a_backup`, `delete_in_the_sources_folder_is_refused`, `journal_append_creates_todays_entry_with_heading`, `journal_append_adds_to_an_existing_entry`.
- [ ] Run, expect FAIL. Implement the three arms. Every arm runs through `automated()`, so backup and source protection stay on. Run, expect PASS.
- [ ] Add the three kinds to `Proposal` and `KINDS` (now 14). The `read` tool must return the hash with the note text so the model can pass it. Add a `proposal.rs` test that a missing `expected_hash` is dropped and counted in `proposals_dropped`.
- [ ] Mark delete items in the card with their own tick that starts unticked. `begin()` skips an unticked delete. Add a test in `actions.rs`.
- [ ] Run `rtk proxy cargo test --workspace`. Update `docs/`.

## Slice 5: Zones, routing, plain vault

### Task 9: Zone rule in core

**Files:**
- Create: `core/src/vault_zone.rs`
- Test: `core/src/tests/vault_zone.rs`

**Interfaces:**
- Produces: `pub enum Zone { Sources, Wiki, General }` and `pub async fn zone_of(&self, path: &VaultPath) -> Result<Zone, VaultError>` on `NoteVault`. A vault with no wiki declaration returns `General` for every path.

- [ ] Write `zone_of_a_source_page_and_a_free_note` and `zone_of_everything_is_general_without_a_wiki`. Run, expect FAIL. Implement from the wiki declaration (`sources_path()`, `is_page`). Run, expect PASS.

### Task 10: Zone label on the card, and switching

**Files:**
- Modify: `tui/src/ask/actions.rs:108` (`ActionItem.zone: Zone`), both `render_card` functions, `tui/src/agent/proposal.rs` (an optional `zone` hint on create and append)
- Test: `actions.rs`, both frontends' render tests

- [ ] Write `item_names_the_zone_of_its_target`, `a_create_hint_for_the_wiki_moves_the_path_into_the_wiki_folder`, `switching_the_zone_of_a_create_rewrites_its_path`. Run, expect FAIL.
- [ ] Implement. The model says which zone it picked. The card shows it. A Switch control on create items moves the path between the wiki folder and the general vault with `VaultPath` functions only. Run, expect PASS.
- [ ] Add the routing rule to the agent prompt: plain "note" wording goes to General, and ingest wording, lint, and filed answers go to the Wiki. Add a `ScriptedLlm` test that checks the prompt text carries the rule.

### Task 11: Start an ingest from words

**Files:**
- Modify: `tui/src/agent/proposal.rs` (`Proposal::IngestNote { path }`), `tui/src/ask/ingest.rs`, `tui/src/ask/session.rs`
- Test: `tui/src/ask/jobs.rs` tests (`wiki_vault()`, `ScriptedLlm`)

- [ ] Write `add_this_note_to_the_wiki_proposes_an_ingest_card` with a scripted reply that proposes `IngestNote`. Assert that Confirm runs `CopyToSources` and then starts the follow-up turn, like `ingest <path>`, and that the original note is unchanged.
- [ ] Run, expect FAIL. Implement by turning `IngestNote` into the first card of the existing `PendingIngest` flow. Run, expect PASS.

### Task 12: Plain vault parity

**Files:**
- Modify: `tui/src/ask/ingest.rs` and the prompt builders in `tui/src/agent/context.rs` that branch on the wiki declaration
- Test: `tui/src/ask/jobs.rs` tests (`dir_vault()`)

- [ ] Write `plain_vault_gets_every_action_kind` (all 14 kinds are offered when there is no declaration, except the wiki-only ones) and `plain_vault_cards_have_no_wiki_wording`.
- [ ] Run, expect FAIL. Implement. A plain vault keeps its one summary note flow for ingest, and it can also revise, append, and write properties. Run, expect PASS.
- [ ] Add the `source` and date properties on every note made from a source, in every vault (spec Q7). Test: `created_from_a_source_records_source_and_date`.

### Task 12b: Save an answer into the wiki

**Files:**
- Modify: `tui/src/ask/save.rs` (the Saved answer flow), both frontends' save control
- Test: `tui/src/ask/save.rs` tests

**Interfaces:**
- Produces: `pub enum SaveTarget { Note, WikiPage }` and a target argument on the save function. `WikiPage` is offered only in a vault with a wiki declaration. It writes a page with `type`, `description`, `sources`, and `generated`. Citations become `sources` entries, and the page holds no `[[wikilink]]`, because wiki pages must not have them.

- [ ] Write `save_as_wiki_page_writes_the_required_properties_and_no_wikilinks` and `save_target_is_not_offered_without_a_wiki`. Run, expect FAIL. Implement. Run, expect PASS. Run the `wiki check` tests to make sure that the page raises no finding.

## Slice 6: Sources and composer

### Task 13: Read a text file as a source

**Files:**
- Create: `core/src/extract.rs` (uses `nfs` for reads)
- Test: `core/src/tests/extract.rs`

**Interfaces:**
- Produces: `pub async fn read_source_file(&self, file: &SystemPath) -> Result<String, ExtractError>` on `NoteVault`, with `ExtractError::Unsupported { extension: String }` and `ExtractError::NotText`. Plain text and Markdown files return their content. A PDF, an image, or any other binary file gives `Unsupported`. The message is "Ask reads text and Markdown files only. Add the text to a note, or paste it into the message." No PDF crate is added.

- [ ] Write `a_text_file_returns_its_content`, `a_markdown_file_returns_its_content`, `a_pdf_is_unsupported_with_the_clear_message`, `an_image_is_unsupported`, `a_binary_file_with_a_text_extension_is_not_text`. Run, expect FAIL.
- [ ] Implement. Decide text or not from the extension list and from the bytes (valid UTF-8, no NUL). Run, expect PASS. Run `check-host-fs.py`.

### Task 14: File source in Ask

**Files:**
- Modify: `tui/src/ask/ingest.rs` (`IngestArg::File(SystemPath)`), `tui/src/ask/session.rs`, GUI drop handling in `gui/src/workspace/ask.rs`
- Test: `tui/src/ask/jobs.rs` tests

- [ ] Write `ingest_of_a_text_file_reads_its_text_and_reports_coverage` and `ingest_of_a_pdf_shows_the_unsupported_message`. Run, expect FAIL.
- [ ] Implement `ingest <path>` and drop. The text goes through the same `capped()` and coverage line as Task 1. Run, expect PASS.

### Task 15: Multi-line composer and paste chip

**Files:**
- Modify: `tui/src/components/ask_thread.rs:129,329,403` (composer, `handle_paste`, `handle_composer_key`), `tui/src/components/single_line_input.rs`, `gui/src/workspace/ask.rs:514,560,915`
- Test: `ask_thread.rs` tests, `gui/src/workspace/ask_tests.rs`

**Interfaces:**
- Produces: a composer that keeps newlines. Enter sends and Shift+Enter inserts a newline (the project keeps Shift+Enter as a plain newline). A paste over 500 characters shows as the chip `pasted 2,400 characters` and the full text goes with the question.

- [ ] Write `paste_keeps_every_line`, `a_long_paste_shows_a_chip_and_sends_the_full_text`, `enter_sends_and_shift_enter_adds_a_line`. Run, expect FAIL.
- [ ] Implement in both frontends. In the GUI, first read whether `InputState` is already multiline. Run, expect PASS. Update `docs/`.

### Task 16: Pasted-text provenance and the request wording

**Files:**
- Modify: `tui/src/agent/context.rs` (prompt), `tui/src/agent/proposal.rs`
- Test: `tui/src/ask/jobs.rs` tests

- [ ] Write `a_create_from_pasted_text_carries_source_pasted_and_the_date`. Run, expect FAIL. Add the rule to the prompt and make `Proposal::CreateNote` accept `source: "pasted"`. Run, expect PASS.

## Slice 7: Chaining

### Task 17: Feed action results back

**Files:**
- Modify: `tui/src/ask/jobs.rs:124` (`AskJob.results: Option<Vec<ActionResult>>`), `tui/src/ask/session.rs:40`, `tui/src/agent/run/mod.rs:97` (`AskInput.prior_results`), `tui/src/agent/run/mod.rs:538` (`answer`)
- Test: `tui/src/agent/run/tests.rs`, `tui/src/ask/jobs.rs` tests

**Interfaces:**
- Produces: `pub struct ActionResult { pub label: String, pub outcome: ActionOutcome }` and `pub enum ActionOutcome { Done, DoneAlready, Failed(String), NotRun }`. After `ActionsDone`, the app starts a continuation turn that carries these results in `AskInput.prior_results`. The existing ingest follow-up is the pattern (`PendingIngest`). Any new proposal in the continuation is a new group and needs a new Confirm.

- [ ] Write `a_continuation_turn_gets_the_results_of_the_last_group` (a `ScriptedLlm` that proposes a create, then, after results, proposes the links), `a_failed_item_is_reported_to_the_model`, and `a_continuation_never_applies_anything_without_confirm`.
- [ ] Run, expect FAIL. Implement. Cap continuations at 3 per user message so a loop cannot run forever. Run, expect PASS.
- [ ] Run the whole suite twice. The GUI has a known flaky test under load, so re-run before debugging.

## Slice 8: Task mode and duplicates

### Task 18: Duplicate check before a create from a source

**Files:**
- Modify: `tui/src/agent/tools/specs.rs` (guidance in the prompt), `tui/src/agent/proposal.rs` (`Proposal::CreateNote` gets `checked_for_duplicates: bool`)
- Test: `tui/src/ask/jobs.rs` tests

- [ ] Write `a_create_from_a_source_with_no_prior_search_is_dropped_and_counted` and `a_likely_match_is_offered_as_append_merge_or_create_anyway`. Run, expect FAIL.
- [ ] Implement. The runner records whether `search` ran with the source title in this turn. Run, expect PASS.

### Task 18b: Process a long source in parts

**Files:**
- Modify: `tui/src/ask/ingest.rs`, `tui/src/agent/context.rs` (`IngestSource`)
- Test: `tui/src/ask/jobs.rs` tests

**Interfaces:**
- Produces: `pub fn split_source(source: &IngestSource) -> Vec<IngestSource>`. It cuts at paragraph ends into parts of at most `MAX_SOURCE_CHARS`. The ingest follow-up runs once per part, each with its own group card, and the coverage line becomes "Part 2 of 3". When there are more than 5 parts, only the first 5 run, and the line says how many characters were skipped.

- [ ] Write `a_source_of_82000_characters_gives_three_parts`, `parts_cut_at_paragraph_ends`, and `more_than_five_parts_report_the_skipped_characters`. Run, expect FAIL. Implement. Run, expect PASS.

### Task 19: Task mode

**Files:**
- Modify: `tui/src/agent/run/mod.rs:44,48,86` (limits become fields of a `Limits` struct), `tui/src/ask/mod.rs:113` (`Turn.mode`), both frontends (an Approve-cost card)
- Test: `tui/src/agent/run/tests.rs`

**Interfaces:**
- Produces: `pub struct Limits { pub rounds: usize, pub reads: usize, pub tool_chars: usize, pub prompt_tokens: usize }`, `Limits::CHAT` (today's values) and `Limits::TASK` (rounds 24, reads 40, tool chars 960,000, prompt tokens 180,000). A task turn first shows an estimated token cost and waits for Approve.

- [ ] Write `chat_limits_are_unchanged`, `task_mode_does_not_start_before_approve`, and `task_mode_stops_at_its_limits_and_says_so`. Run, expect FAIL.
- [ ] Implement. Start task mode from the words "task:" at the start of a message or from the palette. Run, expect PASS.

## Final task: Record the work

- [ ] Run `python3 .github/scripts/check-design-records.py` and `python3 .github/scripts/check-agent-guidance.py`. Both must pass.
- [ ] Add a release note line in `release-notes/` if the project keeps one for unreleased work. The owner writes the text.
- [ ] Report which checks need a hand test: the GUI diff and undo (headless-tested only), file drop in the GUI, and the live model behavior of zone routing and chaining. A green suite does not prove those.
