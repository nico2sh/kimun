# Ask add_to_list action: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ask can propose `add_to_list`. It adds one item to a list property such as `sources`. Ingest can then add a new source to an existing wiki page.

**Architecture:** Core gets a new `VaultAction::AddToList` and one `NoteVault` method that reads and writes the property under one note lock. The server gets a new `Proposal::AddToList`, the tool schema entry, and the fixture entry. The TUI parses the new kind, maps it to the core action, and labels its card line. The wiki ingest prompt then uses the new kind for existing pages.

**Tech Stack:** Rust workspace (`core`, `server`, `tui`).

**Spec:** `design/specs/2026-11-29-ask-wiki-actions-design.md`, section "Amendment, 2026-11-30: the add_to_list action".

## Global Constraints

- The wire name is `add_to_list`, with the fields `path`, `key`, and `item`. One item for each action.
- Semantics: a missing key or a key with no value becomes a one-item list. A list gets the item at the end. A text value becomes the list `[old, item]`. A number, a boolean, or a date fails with `VaultError::InvalidProperty` and a clear message. An empty item, or an item with a line break, is refused.
- An item that is already in the list (the match ignores case, after trimming spaces at both ends) gives success with no write. The same holds for a text value that already equals the item.
- The item is stored as written (trimmed). It is never type-inferred, so `[[name]]` is written in quotes and reads back as the text `[[name]]`.
- Same safety as `SetProperty` in `apply_action`: it runs on `automated()` (backup, sources folder protected), and a properties block that does not parse is refused with the file untouched. The read and the write are under the same note lock.
- A note with no properties block gets one in the same format that `SetProperty` uses for a new block in `apply_action` (`FrontmatterFormat::Toml` today: copy what `SetProperty` passes, do not choose a new value).
- Card line: `Add "<item>" to <key> on <path>`, with the item cut by the same `one_line` helper that the `Set` line uses.
- Core owns every vault path operation. Do not hardcode `.md` or `/` (CLAUDE.md).
- Run the seven CI gates before the last commit. They are fmt, the module-boundary grep, host-fs, clippy with `-D warnings`, the bench-profile check, rustdoc with `-D warnings`, and `cargo test --workspace`. A public doc comment must not link to a private item. Touch the sources first so that clippy and rustdoc really re-run.

## Review Focus

1. Each value shape: missing key, `key:` with no value, a list, a text value, a number, a boolean, a date. Expected as in Global Constraints.
2. The item already in the list with a different case or with spaces around it. Expected: success, file not written (the bytes and the modified time stay the same, and no backup is made).
3. `[[name]]` as the item. Expected: written in quotes, the frontmatter still parses, and `property_link_targets` of the value gives `name`.
4. A page inside the sources folder, and a page whose properties block does not parse. Expected: refused, file untouched.
5. The server filter. Expected: it drops an `add_to_list` on a path in the sources folder. A `create_note` that comes after an `add_to_list` on the same path moves in front of it.
6. The prompt: the wiki ingest text asks for `add_to_list` on existing pages and no longer asks the model to name them. The plain-vault ingest text does not mention `add_to_list`.

---

### Task 1: Core action

**Files:**
- Modify: `core/src/vault_actions.rs` (the new variant and its `apply_action` arm)
- Modify: `core/src/vault_properties.rs` (the new `NoteVault` method)
- Test: `core/src/tests/vault_actions.rs`. If `vault_properties.rs` has inline tests, add the method tests there.

**Interfaces:**
- Consumes: `NoteProperties::set`, `NoteDetails::properties_of`, `properties::keys_match`, `Self::property_key`, `Self::lock_note`, `Self::save_note_unlocked`, `Self::frontmatter_error` (all in `core/src/vault_properties.rs` and `core/src/note/properties/`).
- Produces:
  - `VaultAction::AddToList { path: VaultPath, key: String, item: String }`, with a doc comment.
  - `pub async fn add_to_list_property(&self, path: &VaultPath, key: &str, item: &str, new_block_format: FrontmatterFormat) -> Result<bool, VaultError>`: returns whether the note changed. Same locking and refusal rules as `set_property`. Doc comment states the semantics.
  - `apply_action` runs it on the automated vault and ignores the `bool`.

- [ ] **Step 1: Write the failing tests.** Use the helpers that the existing `SetProperty` tests in `core/src/tests/vault_actions.rs` use for the backup and the sources refusal. The tests:
  - `add_to_list_creates_a_one_item_list_for_a_missing_key`
  - `add_to_list_fills_a_key_with_no_value`
  - `add_to_list_appends_to_a_list`
  - `add_to_list_turns_a_text_value_into_a_list`
  - `add_to_list_refuses_a_number_a_bool_and_a_date`
  - `add_to_list_skips_an_item_already_there_ignoring_case_and_spaces`: the file text is unchanged, and no backup is made.
  - `add_to_list_writes_a_wikilink_item_in_quotes`: the frontmatter parses, the value reads back as the text `[[name]]`, and `property_link_targets` gives `name`.
  - `add_to_list_refuses_an_empty_item_and_a_line_break`
  - `add_to_list_refuses_a_page_in_the_sources_folder`
  - `add_to_list_refuses_a_block_that_does_not_parse`
  - `add_to_list_gives_a_note_without_a_block_a_new_one`
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun_core add_to_list` and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces.
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun_core`, `cargo clippy -p kimun_core --all-targets -- -D warnings`, and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p kimun_core`. If the TUI matches `VaultAction` exhaustively, it does not compile until Task 2. That is expected. Say so in the report, and do not change the TUI in this task.
- [ ] **Step 5: Commit** `feat(core): the add_to_list action`

---

### Task 2: The wire, end to end (server proposal, fixture, TUI card)

**Files:**
- Modify: `server/src/proposal.rs` (variant, `paths`, `needs_existing`, the fixture test that counts the kinds)
- Modify: `server/src/proposal_fixture.json`
- Modify: `server/src/tools.rs` (the `propose_action` description and its `kind` enum, the `item` property, the parse arm, the parse tests)
- Modify: `tui/src/server_client/dto.rs` (`ProposedAction::AddToList`, the fixture test)
- Modify: `tui/src/ask/actions.rs` (the map to `VaultAction::AddToList`, the card label)
- Modify: `tui/src/app_screen/ask.rs` and any other exhaustive match that the compiler names (`tui/src/ask/mod.rs`, `tui/src/ask/jobs.rs`, `tui/src/components/ask_thread.rs`)

**Interfaces:**
- Consumes: Task 1 (`VaultAction::AddToList`).
- Produces:
  - `Proposal::AddToList { path, key, item }`, serialized as `{"kind": "add_to_list", "path": ..., "key": ..., "item": ...}`.
  - `needs_existing` returns the path, so a later `create_note` on the same path moves in front of it. `paths` returns the path, so the sources filter drops it.
  - The tool description names `add_to_list`. It says that the kind takes path, key, and item. It says that the kind adds one item to a list property and does not replace the list. The schema gets `item` (a string). A call without `path`, `key`, or `item` is refused, with the same kind of message as the other kinds.
  - `ProposedAction::AddToList` in the TUI, mapped to `VaultAction::AddToList` through the same path parsing as `SetProperty`.
  - Card line: `Add "<item>" to <key> on <path>`, the item through `one_line`.
  - The TUI lists the path that each action touches, for example to reload an open note after a run. `AddToList` gives its path there, the same as `SetProperty`.

- [ ] **Step 1: Write the failing tests.**
  - Server: the fixture test counts 8 kinds.
  - Server: `a_create_moves_before_an_earlier_add_to_list_of_the_same_page`.
  - Server: `filter_drops_an_add_to_list_inside_the_sources_folder`.
  - Server: a parse test for a full `add_to_list` call, and one for a call without `item`.
  - TUI: the shared fixture test parses every kind, `add_to_list` included.
  - TUI: `the_add_to_list_label_names_the_item_the_key_and_the_page`.
  - TUI: the map from the proposal to `VaultAction::AddToList`.
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun_server proposal tools` and `rtk proxy cargo test -p kimun-notes --lib ask` and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces.
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun_server`, `rtk proxy cargo test -p kimun-notes --lib`, `rtk proxy cargo test -p kimun-gui` (it shares the TUI Ask types), and clippy with `-D warnings` on the three crates.
- [ ] **Step 5: Commit** `feat: the add_to_list proposal from the server to the TUI card`

---

### Task 3: The wiki ingest prompt

**Files:**
- Modify: `server/src/agent.rs` (`ingest_wiki_actions` and its tests near `the_wiki_ingest_sets_sources_only_on_a_new_page_and_names_the_rest`)

**Interfaces:**
- Consumes: Task 2 (the kind exists in the tool).
- Produces: in the wiki ingest text, the two sentences "On an existing page, do not call propose_action with kind set_property for sources, because it replaces the whole list." and "Say in the answer which existing pages need the new source added to sources, so that the user can add it." are replaced by: "On an existing page that the source touches, call propose_action with kind add_to_list, key sources, and the quoted link as the item. Never call propose_action with kind set_property for sources, because it replaces the whole list." Keep "Write sources only on a page that you create, with the new source in it." only if it still reads correctly next to the new sentence. If it does not, change it to "On a page that you create, write sources in the text of the page, with the new source in it." Keep every other sentence.

- [ ] **Step 1: Write the failing tests.** Rename the test to `the_wiki_ingest_adds_the_source_to_existing_pages_with_add_to_list` and pin the new sentences word for word. Assert that the old "Say in the answer which existing pages" sentence is gone. Assert that the plain-vault ingest text does not contain `add_to_list`.
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun_server ingest` and make sure that the new tests fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun_server` and clippy with `-D warnings`.
- [ ] **Step 5: Commit** `feat(server): ingest adds a source to an existing page`

---

### Task 4: Docs and the seven gates

**Files:**
- Modify: `docs/content/using-kimun/server.md` (l.36, the list of changes Ask can propose)
- Modify: `docs/content/using-kimun/wiki.md` (the ingest list near l.385, and the sentence near l.391 that says an existing page does not get the source)

- [ ] **Step 1: Update `server.md`.** Add "add an item to a list property" to the list of changes, and describe its card line in the same style as the other lines.
- [ ] **Step 2: Update `wiki.md`.** Add a bullet: an existing page that the source touches gets the source added to its `sources` list, with the card `Add "[[name]]" to sources on <page>`. Replace the sentence that says an existing page does not get the source. Say that a source that is already in the list is not added twice. No internal names in `docs/`.
- [ ] **Step 3: Run** `cd docs && zola build && zola check` and make sure that they pass.
- [ ] **Step 4: Run the seven gates** (see Global Constraints), with the sources touched first.
- [ ] **Step 5: Commit** `docs: Ask adds a source to an existing page`

---

## Self-review

- Spec coverage: decisions 1 to 5 are Task 1 and Task 2. Decision 6 is Task 3 (prompt) and Task 2 (card line). Decision 7 is the file lists: no task touches `gui/`.
- The TUI cannot compile between Task 1 and Task 2 if it matches `VaultAction` exhaustively. Task 1 says so, and Task 2 fixes it. The workspace gates run only at the end.
- Unknowns that the implementer settles in code: the exact helper names for backups in the core tests, and which TUI matches need the new arm (the compiler lists them).
- Names are the same across tasks: `add_to_list`, `AddToList`, `add_to_list_property`, `item`.
- Known weak spot: the prompt change is tested by its text only. Whether the model really calls `add_to_list` needs a live ingest: ingest a second source that touches a page that already has a `sources` list, and confirm the card.
- ADR 0067 needs a short amendment for the new action. It lives outside this tree, so the controller writes it after the plan.
