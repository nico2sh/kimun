# Ask actions in the desktop app: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The desktop app gets the Action group card, the Lint run, the Ingest run and the review links. Each works the same way as in the terminal app.

**Architecture:** First, the glue between the Ask jobs and a turn moves out of the terminal app component into the shared `kimun_notes::ask` module. Then the desktop Ask view (`gui/src/workspace/ask.rs`) calls that shared code. It draws the card, adds two header buttons, and opens an Ingest chooser modal. The server, the wire format and core do not change.

**Tech Stack:** Rust workspace (`tui` as the shared `kimun_notes` library, `gui` with GPUI and gpui-kit).

**Spec:** `design/specs/2026-11-29-ask-wiki-actions-design.md`, section "Amendment, 2026-11-30: the GUI slice". It builds on the earlier decisions and amendments in the same file.

## Global Constraints

- The terminal app keys and behavior do not change. Its existing tests must pass unchanged, except for imports and the paths of moved functions.
- Shared code lives in `tui/src/ask/` (the `kimun_notes::ask` module) and has no drawing code and no key types (`KeyCode`, `KeyEvent`, `InputEvent`).
- The desktop card rows use the same line text as the terminal app (`tui/src/ask/actions.rs`, the label function). The state words are the same: done, failed with the reason, not run.
- Desktop card keys on the selected answer: `1` to `9` tick or untick, `c` confirms, `x` dismisses. If the selected answer has no open card, these keys do nothing. They must not clash with the existing Turns keys. Those keys are `j`, `k`, the arrows, `i`, `/`, `s`, `y`, `e`, `r` and `Esc`.
- `Lint wiki` shows only in a vault that declares a wiki. `Ingest` shows in every vault. Both are disabled while a turn runs or an Action group runs.
- The desktop app sends `allow_actions=true`.
- Leader leaves `a l` and `a i` and their palette rows work in the desktop app. They no longer say "only in the terminal app".
- Desktop style: follow the gpui-kit Design Guides and the existing Ask view. Load the skills `gpui-kit` and `gpui-kit-design-guides` before UI work.
- Core owns every vault path operation. Do not hardcode `.md` or `/` (CLAUDE.md). The desktop app calls no filesystem write functions outside core.
- A random GUI test can fail in about one third of full runs under load. Re-run a failing GUI test once, and report both runs.
- Run the seven CI gates before the last commit. They are fmt, the module-boundary grep, host-fs, clippy with `-D warnings`, the bench-profile check, rustdoc with `-D warnings`, and `cargo test --workspace`. A public doc comment must not link to a private item. Touch the sources first with `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +`.

## Review Focus

1. The terminal app after Task 1. Expected: the same behavior, and the moved tests pass unchanged.
2. A card with 1, 9 and 15 items. Expected: rows 10 to 15 are clickable but have no key. A card with no items shows only the hidden count and `Dismiss`.
3. `c` twice, a click on `Confirm` while a run is in progress, and `r` during a run. Expected: one run only, and no regenerate during the run.
4. A finished run that changed an open note. Expected: the note reloads, and unsaved typing is kept with the existing message.
5. `Lint wiki` in a plain vault (no button), and `a l` in a plain vault (the plain message). A wiki declared after the view opened. Expected: a click reads the declaration again.
6. The Ingest chooser: a URL, a note picked from the list, an empty input, and `Esc`. Expected: the URL and the note take the same flow as a typed `ingest`. An empty input does nothing.
7. A review number after a Lint run. Expected: it opens the Sources view at that note.
8. The narrow layout, where Sources replace the Thread. Expected: the card and the buttons stay usable.

---

### Task 1: Shared glue for the card, lint and ingest

**Files:**
- Modify: `tui/src/components/ask_thread.rs` (the glue methods near l.442-810: `toggle_item_of`, `dismiss_group`, `confirm_group`, `submit_lint`, `submit_ingest_start`, `handle_ingest_start`, `continue_ingest`, `submit_ingest`, `spawn_ingest`, and their helpers)
- Modify: `tui/src/app_screen/ask.rs` (`action_notices`, ~l.191)
- Create or modify: a module under `tui/src/ask/` for the moved code (for example `tui/src/ask/session.rs`, or methods on `Thread` in `tui/src/ask/mod.rs`). Say which in the report.

**Interfaces:**
- Consumes: `Thread`, `Turn`, `ActionGroup`, `jobs::{spawn_run_actions, ask, ask_ingest, lint_report}`, `ingest::{plan_start, IngestArg}`, `AppTx`, `AppMessage`.
- Produces:
  - Plain functions or `Thread` methods. They take the thread state, the vault, the client and an `AppTx`, and do what the component did:
    - tick an item of a group by turn id
    - dismiss a group
    - confirm a group, and send the run job once
    - submit a Lint run
    - start an Ingest run from an `IngestArg`
    - handle `AskData::IngestStart`
    - continue an Ingest run after the first card
  - `action_notices` in the shared module, public to the `gui` crate.
  - The TUI component keeps its key handling and calls the shared code. Its tests stay where they are and pass.

- [ ] **Step 1: Write the tests.** Add tests at the shared level for the moved functions. Do not delete the TUI tests. At least cover:
  - confirm sends one job and refuses a second
  - dismiss closes the group
  - tick by turn id
  - lint without a client does nothing
  - an ingest start with a URL in a wiki vault makes the clip-source card and no server call
  - continue after the card sends the follow-up job
  - `action_notices` for create, rename, revise and add
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun-notes --lib ask` and make sure that the new tests fail.
- [ ] **Step 3: Move the code.** Keep the behavior byte for byte. Change the callers in the TUI component and in `app_screen/ask.rs`.
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun-notes --lib`, `rtk proxy cargo test -p kimun-gui`, and clippy with `-D warnings` on both crates.
- [ ] **Step 5: Commit** `refactor(tui): share the Ask card, lint and ingest glue`

---

### Task 2: The card in the desktop Ask view

**Files:**
- Modify: `gui/src/workspace/ask.rs` (`spawn_ask` ~l.575-592 for `allow_actions`, `render_turn` ~l.757, `turns_key` ~l.728, the handling of `AskData::ActionsDone`)
- Modify: `gui/src/workspace.rs`, where `AskData` messages reach the Ask view. If `ActionsDone` does not reach the view yet, route it there. Send the notices from `action_notices` to the existing `NoteReloadFromDisk` and `FileOp` handling.
- Test: `gui/src/workspace/ask_tests.rs`

**Interfaces:**
- Consumes: Task 1 (confirm, dismiss, tick, `action_notices`), `ActionGroup` and its label function.
- Produces:
  - A card under each answer that has an Action group. It has a checkbox row for each item, and `Confirm` and `Dismiss` buttons. If the server dropped items, it has a hidden-count line. After a run, each row shows its state word.
  - Keys `1` to `9`, `c` and `x` act on the open card of the selected answer.
  - `allow_actions=true` in `spawn_ask`.
  - After a run: the notices reload open notes and update the file tree, as in the terminal app.
  - `r` does not regenerate while a group runs.

- [ ] **Step 1: Write the failing tests** (headless, in the style of `ask_tests.rs`):
  - `an_answer_with_a_group_draws_a_card_with_rows_and_both_buttons`
  - `a_card_with_no_item_shows_the_hidden_count_and_only_dismiss`
  - `a_digit_toggles_its_row_and_c_confirms_only_ticked_rows`
  - `clicking_a_row_toggles_it_and_clicking_confirm_runs_the_group`
  - `a_second_confirm_sends_no_second_job`
  - `x_and_dismiss_close_the_card`
  - `card_keys_do_nothing_without_an_open_card`
  - `a_finished_run_shows_done_failed_and_not_run`
  - `a_finished_run_reloads_the_open_note`
  - `regenerate_is_blocked_while_a_group_runs`
  - `the_ask_job_allows_actions`
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun-gui ask` and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces. Load the `gpui-kit` and `gpui-kit-design-guides` skills first. Use kit components (checkbox, button) and the existing Ask view styles.
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun-gui`, `rtk proxy cargo test -p kimun-notes --lib`, and clippy with `-D warnings`.
- [ ] **Step 5: Commit** `feat(gui): the Action group card in Ask`

---

### Task 3: Lint in the desktop app

**Files:**
- Modify: `gui/src/workspace/ask.rs` (the header row ~l.1037-1063, `ask_block` ~l.1370, `ask_step` ~l.1429, a cached wiki flag)
- Modify: if `ask_block` does not already drive the palette row, the palette code (`gui/src/workspace/palette.rs` ~l.106-141)
- Test: `gui/src/workspace/ask_tests.rs`

**Interfaces:**
- Consumes: Task 1 (submit a Lint run), `kimun_notes::logic::clip_flow::read_declaration` (or `NoteVault::wiki_declaration`).
- Produces:
  - A cached "vault declares a wiki" flag on the Ask view. The view reads it when it opens and when the vault changes.
  - A `Lint wiki` header button. It shows only when the flag is true. While a turn or a group runs, it is disabled. A click reads the declaration again. If the vault has a wiki, the click submits a Lint run. If not, it shows the plain message.
  - `AskStep::Lint` from the leader leaf `a l` and the palette row runs the same code. `ask_block` no longer blocks it.
  - The review numbers work as other citations. A click opens the Sources view at that note.

- [ ] **Step 1: Write the failing tests:**
  - `lint_wiki_shows_only_in_a_wiki_vault`
  - `clicking_lint_wiki_starts_a_lint_turn`
  - `the_lint_leaf_starts_a_lint_turn`
  - `the_lint_leaf_in_a_plain_vault_shows_the_plain_message`
  - `a_wiki_declared_after_opening_is_found_on_click`
  - `lint_wiki_is_disabled_while_a_turn_runs`
  - `a_review_number_opens_the_sources_view_at_that_note`
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun-gui ask` and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces.
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun-gui` and clippy with `-D warnings`.
- [ ] **Step 5: Commit** `feat(gui): lint the wiki from Ask`

---

### Task 4: Ingest in the desktop app

**Files:**
- Create: `gui/src/workspace/ingest_entry.rs` (the chooser modal, in the style of `clip_entry.rs`, with a `NotePicker` list from `picker.rs`)
- Modify: `gui/src/workspace/modal.rs` (a new `ModalKind`)
- Modify: `gui/src/workspace/ask.rs` (the `Ingest` header button, `ask_block` and `ask_step` for `AskStep::Ingest`, the handling of `AskData::IngestStart`, and the follow-up after the first card)
- Test: a new `gui/src/workspace/ingest_entry_tests.rs`, and `gui/src/workspace/ask_tests.rs`

**Interfaces:**
- Consumes: Task 1 (start an Ingest run from an `IngestArg`, handle `IngestStart`, continue after the card), `kimun_notes::ask::ingest::IngestArg` and its parser, `NotePicker`.
- Produces:
  - One modal with one input and a note list filtered by the input.
  - If the input parses as a URL, Enter starts an Ingest run with that URL.
  - Otherwise, Enter on the highlighted note starts an Ingest run with that note.
  - An empty input does nothing, and `Esc` closes the modal.
  - The modal closes when the run starts, and focus goes to the Ask view.
  - An `Ingest` header button in every vault, disabled while a turn or a group runs. The leader leaf `a i` and the palette row open the same modal. `ask_block` no longer blocks it.
  - The first card (save the source) and the follow-up turn behave as in the terminal app, including `done (already saved)`.

- [ ] **Step 1: Write the failing tests:**
  - `the_ingest_button_shows_in_a_plain_vault_and_in_a_wiki_vault`
  - `the_ingest_leaf_opens_the_chooser`
  - `a_url_in_the_chooser_starts_an_ingest_with_a_save_card`
  - `a_picked_note_starts_an_ingest_of_that_note`
  - `typing_filters_the_note_list`
  - `an_empty_input_does_nothing_and_esc_closes`
  - `confirming_the_save_card_starts_the_follow_up_turn`
  - `ingest_is_disabled_while_a_turn_runs`
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun-gui ingest` and `rtk proxy cargo test -p kimun-gui ask`. Make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces. Load the `gpui-kit` and `gpui-kit-design-guides` skills first.
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun-gui`, `rtk proxy cargo test -p kimun-notes --lib`, and clippy with `-D warnings`.
- [ ] **Step 5: Commit** `feat(gui): ingest a source from Ask`

---

### Task 5: Docs

**Files:**
- Modify: `docs/content/using-kimun/server.md` (l.65, "The desktop app does not show the card yet", and the card key text)
- Modify: `docs/content/using-kimun/wiki.md` (l.364, "The desktop app has no lint yet", and l.406, "The desktop app has no ingest yet")
- Modify: `docs/content/using-kimun/desktop-app.md` (the Ask section)

- [ ] **Step 1: Update the docs.**
  - Describe the card in the desktop app: checkbox rows, `Confirm` and `Dismiss`, and the keys `1` to `9`, `c` and `x`.
  - Describe the `Lint wiki` button (wiki vaults only) and the `Ingest` button (every vault) with its chooser.
  - Describe the leader leaves `a l` and `a i`.
  - Remove the three "not yet" sentences.
  - Say that both apps keep unsaved typing when a run changes the open note.
  - Use no internal names.
- [ ] **Step 2: Run** `cd docs && zola build && zola check` and make sure that they pass.
- [ ] **Step 3: Commit** `docs: Ask actions in the desktop app`

---

## Self-review

- Spec coverage:
  - Decisions 3 and 10 of the GUI amendment are in Task 1 and the docs.
  - Decision 4 is Task 2.
  - Decisions 1, 5, 6 and 8 are Task 3, with decisions 1 and 5 also in Task 4.
  - Decision 7 is Task 4.
  - Decision 9 needs no code.
  - Decision 2 is the task order.
- Unknowns that the implementer settles in code:
  - The name and shape of the shared module in Task 1.
  - How `ActionsDone` and `IngestStart` reach the desktop Ask view.
  - Which gpui-kit checkbox component to use.
- Known weak spot: the desktop tests run headless. The owner's hand test at the end covers these checks:
  1. Ask for a change in a plain vault, then tick, untick and confirm.
  2. Lint the beekeeping wiki in `~/kimun-notes` with the button.
  3. Ingest a URL and a note with the chooser.
  4. Click a review number.
  5. Use the narrow layout.
- ADR 0067 gets a short amendment after the build (the paste box decision). It lives outside this tree.
