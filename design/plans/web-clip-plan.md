# Web clip Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A user clips a web page from the GUI or the TUI. One small prompt saves it as a plain note or as a wiki source.

**Architecture:** Core gets two functions: save a plain clip, and find a note by `source_url`. The `clip` module in `tui/src/clip/` gets one app entry point that wraps the existing fetch and conversion. A new shared module in `tui/src/logic/` holds the prompt rules, so both frontends draw one state. Each frontend adds a leader route, a dialog and a menu row.

**Tech Stack:** Rust, `kimun_core`, `kimun-notes` (the `tui` crate), GPUI (GUI), ratatui (TUI), `page2md`.

**Spec:** `design/specs/web-clip.md`

## Global Constraints

- The fetch policy is `FetchPolicy::strict()`: https only, public addresses only, 20 MB, 60 seconds in all, 15 seconds to connect, 5 redirects. The apps add no override.
- Core stays network-free. Every filesystem call in core lives in `nfs` or `system`. Core's public API takes `VaultPath` for vault paths.
- Never hardcode `.md` or `/`. Use `VaultPath` and the existing name functions.
- The TUI and the GUI must not call `rename`, `copy`, `remove_*`, `create_dir*` or a truncating `write` on vault content. `.github/scripts/check-host-fs.py` enforces this.
- The code in `tui/src/logic/` has no terminal types and no GPUI types. `.github/scripts/check-logic-layer.sh` enforces this.
- A plain note has the property `source_url` and no other property. A source keeps its four ingest properties.
- The action is named "Clip web page". The TUI leaf is `n c`. The GUI palette shows "+note · clip web page". The Files `New` menu row comes after "Quick note".
- `kimun wiki clip` and `wiki_clip` keep their current behavior, including a second note for an address that is already saved.
- User-facing text follows the simple-english style: short sentences, no contractions, no em-dashes.
- The user makes the commits. A task ends after its tests pass and the gates in `.github/workflows/check.yml` are green. No task commits.

## Review Focus

- The clipboard holds text that is not one https address (several lines, `http://`, a bare word, a very long text). No suggestion shows, and nothing is submitted.
- The page title has no letters or digits, or no title exists. The note name falls back to the host, and it is never empty.
- The chosen folder was deleted or renamed after the dialog opened. The clip fails with the vault's message and saves nothing.
- The user switches vault while a fetch runs. The result applies to the vault that started it, and a plain note does not open in the other vault.
- The address has characters that the search syntax reads (`"`, `'`, `%`, `:`, spaces inside quotes). The duplicate lookup neither fails nor matches the wrong note.

---

## File Structure

- `core/src/wiki.rs` (modify): add `SaveClipRequest`.
- `core/src/vault_clip.rs` (create): `NoteVault::save_clip_note` and `NoteVault::note_by_source_url`.
- `core/src/tests/clip_note.rs` (create): core tests.
- `tui/src/clip/app.rs` (create): `ClipDestination`, `ClipResult`, `clip_for_app`.
- `tui/src/clip/mod.rs` (modify): split the fetch-and-convert step out of `clip_url`, export the new items.
- `tui/src/logic/clip_flow.rs` (create): the prompt state and the message text, shared by both apps.
- `tui/src/logic/leader_route.rs`, `tui/src/keys/leader.rs` (modify): the leaf and the route.
- `tui/src/components/dialogs/clip_dialog.rs` (create), `new_menu.rs` (modify): the TUI dialog and menu row.
- `gui/src/workspace/clip_entry.rs` (create), `route.rs`, `files.rs` (modify): the GUI dialog, route and menu row.
- `docs/content/` (modify): one user page entry (Task 6).

## Task 1: Core saves and finds a clip

**Files:**
- Modify: `core/src/wiki.rs`, `core/src/lib.rs` (export)
- Create: `core/src/vault_clip.rs`, `core/src/tests/clip_note.rs`
- Test: `core/src/tests/clip_note.rs` (add `mod clip_note;` in `core/src/tests/mod.rs`)

**Interfaces:**
- Consumes: `source_slug`, `create_note_avoiding_conflicts`, `NoteProperties`, `NoteVault::search_notes`, `NoteVault::get_property`.
- Produces:
  - `pub struct SaveClipRequest { pub url: String, pub title: Option<String>, pub markdown: String }`
  - `NoteVault::save_clip_note(&self, folder: &VaultPath, request: &SaveClipRequest) -> Result<VaultPath, VaultError>`
  - `NoteVault::note_by_source_url(&self, url: &str) -> Result<Option<VaultPath>, VaultError>`

- [ ] **Step 1: Write the failing tests** in `core/src/tests/clip_note.rs`:
  - `plain_clip_has_only_source_url`: save with folder `projects`, then read the properties. The only key is `source_url`, and it equals the request address.
  - `plain_clip_name_is_the_title_slug_without_a_date`: title "How Rust handles lifetimes" gives `projects/how-rust-handles-lifetimes`.
  - `plain_clip_name_clash_gets_the_conflict_ending`: the second save of the same title ends with `_0`.
  - `plain_clip_without_title_or_letters_uses_the_host`: title `"???"` and address `https://example.com/a` gives a name that starts with `example-com`.
  - `plain_clip_works_without_a_wiki_declaration`: the vault has no `.kimun/wiki.toml`, and the save succeeds.
  - `note_by_source_url_finds_a_source_and_a_plain_note`: one of each, both found by their address.
  - `note_by_source_url_is_exact`: a note with `https://a.com/x/` is not found by `https://a.com/x`, and the reverse.
  - `note_by_source_url_survives_search_syntax_characters`: addresses with `"`, `'`, `%` and `:` find their own note and no other.
- [ ] **Step 2: Run** `cargo test -p kimun_core clip_note` and see them fail (functions undefined).
- [ ] **Step 3: Implement `save_clip_note`** in `core/src/vault_clip.rs`. Build the text like `save_source_on` does: heading from the title unless the markdown starts with `# `, then one `source_url` property through `NoteProperties`. Name with `source_slug(&title, &request.url)` appended to `folder`, saved with `create_note_avoiding_conflicts`.
- [ ] **Step 4: Implement `note_by_source_url`.** Query with `prop:source_url=` and a quoted, escaped value. Then read `source_url` of each hit and return the first hit whose value equals the trimmed argument exactly. The exact check is the guard, because the index match can be looser than equality. If the quoting cannot carry a `"`, fall back to a `%source_url` has-property search and filter by equality.
- [ ] **Step 5: Run** `cargo test -p kimun_core` and see all pass. Run `cargo fmt --all` and `cargo clippy -p kimun_core --all-targets`.

## Task 2: One app entry point in the clip module

**Files:**
- Modify: `tui/src/clip/mod.rs`
- Create: `tui/src/clip/app.rs`
- Test: `tui/src/clip/app.rs` (in-file tests, using the `test_server` helper and `FetchPolicy::for_tests()`)

**Interfaces:**
- Consumes: Task 1, `fetch`, `extract_markdown`, `clip_url`.
- Produces:
  - `pub enum ClipDestination { Source, Note { folder: VaultPath } }`
  - `pub enum ClipResult { Saved(ClipOutcome), AlreadyClipped(VaultPath) }`
  - `pub async fn clip_for_app(vault: &NoteVault, url: &str, policy: &FetchPolicy, destination: &ClipDestination) -> Result<ClipResult, ClipFailure>`
  - `clip_url` keeps its signature and behavior.

- [ ] **Step 1: Write the failing tests** against the local test server:
  - `plain_destination_saves_a_plain_note_with_only_source_url`.
  - `source_destination_saves_a_source_with_ingest_properties`.
  - `source_destination_without_a_declaration_fails_before_any_request`: the test server counts zero requests.
  - `a_second_clip_of_the_same_address_returns_already_clipped_and_makes_no_request`: the server counts one request after two calls, for both destinations.
  - `address_is_trimmed_before_the_lookup`.
  - `a_bad_address_fails_with_the_clip_error_and_saves_nothing`.
  - `clip_url_still_makes_a_second_note_for_a_saved_address` (the CLI keeps its behavior).
- [ ] **Step 2: Run** `cargo test -p kimun-notes clip::` and see them fail.
- [ ] **Step 3: Extract** the fetch and convert steps of `clip_url` into a private `async fn fetch_article(url, policy) -> Result<(Article, Option<String>, String), ClipError>` in `mod.rs`, and make `clip_url` call it. Do not change any other behavior of `clip_url`.
- [ ] **Step 4: Implement `clip_for_app`** in `app.rs`: trim the address. For `Source` only, check the declaration. Look up `note_by_source_url` and return `AlreadyClipped` on a hit. Otherwise call `fetch_article`, then `save_source` or `save_clip_note`. Build `ClipOutcome` as `clip_url` does.
- [ ] **Step 5: Run** `cargo test -p kimun-notes clip::` and see all pass, including the existing `strict_policy_values` test.

## Task 3: The shared prompt rules

**Files:**
- Create: `tui/src/logic/clip_flow.rs`
- Modify: `tui/src/logic/mod.rs`
- Test: in-file tests

**Interfaces:**
- Consumes: `ClipDestination`, `ClipResult`, `ClipFailure`, `THIN_PAGE_WORDS`.
- Produces:
  - `pub fn suggest_address(clipboard: &str) -> Option<String>`: `None` unless the text is one https address with a host and no whitespace. Then it returns the trimmed text.
  - `pub struct ClipPrompt` with `ClipPrompt::new(wiki_declared: bool, folder: VaultPath) -> Self`, `field`, `suggestion`, `set_clipboard(&mut self, text: Option<&str>)`, `accept_suggestion(&mut self)`, `toggle_destination(&mut self)`, `set_folder(&mut self, VaultPath)`, `destination(&self) -> ClipDestination`, `can_toggle(&self) -> bool`, `submit(&self) -> Option<ClipRequest>`.
  - `pub struct ClipRequest { pub address: String, pub destination: ClipDestination }`
  - `pub fn result_message(result: &Result<ClipResult, ClipFailure>) -> String`
  - `pub fn should_open(result: &ClipResult) -> bool`: `true` for a plain note, `false` for a source and for `AlreadyClipped`.

- [ ] **Step 1: Write the failing tests:**
  - `suggest_address` returns `Some` for `https://example.com/a`, trimmed from `  https://example.com/a\n`. It returns `None` for `http://x.com`, `two words`, `https://a.com\nhttps://b.com`, `example.com`, an empty text and a 5,000 character text.
  - `a_vault_without_a_declaration_cannot_toggle_and_defaults_to_a_plain_note`.
  - `a_wiki_vault_defaults_to_source_and_the_toggle_switches_to_a_plain_note_and_back`.
  - `the_field_starts_empty_and_accept_suggestion_fills_it`.
  - `submit_on_an_empty_field_is_none`.
  - `submit_trims_the_field`.
  - `result_message_shows_the_title_and_word_count_of_a_plain_note`.
  - `result_message_adds_the_thin_page_warning`: the text equals the warning in `clip_text` in `tui/src/cli/commands/wiki.rs`.
  - `result_message_for_already_clipped_reads_already_clipped_as_path`.
  - `result_message_shows_the_clip_error_display_text`.
  - `result_message_for_status_401_suggests_pasting_the_text_into_a_new_note`.
  - `should_open` for the three results.
- [ ] **Step 2: Run** `cargo test -p kimun-notes logic::clip_flow` and see them fail.
- [ ] **Step 3: Implement** the items. Reuse the thin-page wording from `wiki.rs` by moving it to one shared function that both call, so the two cannot differ.
- [ ] **Step 4: Run** the tests, then `.github/scripts/check-logic-layer.sh`, and see both pass.

## Task 4: The TUI

**Files:**
- Modify: `tui/src/keys/leader.rs` (leaf `n c`), `tui/src/logic/leader_route.rs` (`LeaderRoute::ClipWebPage`), `tui/src/logic/message.rs` (`FileOp::ShowClip { base: VaultPath }`), `tui/src/components/dialogs/new_menu.rs` (row), `tui/src/app_screen/editor.rs` (route handling), `tui/src/components/dialogs/mod.rs`
- Create: `tui/src/components/dialogs/clip_dialog.rs`
- Test: `tui/src/logic/leader_route/tests.rs`, `tui/src/keys/leader.rs` tests, and a headless dialog test file next to `clip_dialog.rs`

**Interfaces:**
- Consumes: `ClipPrompt`, `clip_for_app`, `result_message`, `should_open`, `logic::clipboard::read_text`.
- Produces: the leaf `('c', leaf("clip web page", A::NoteClip))` in `+note`, and `LeaderAction::NoteClip`.

- [ ] **Step 1: Write the failing tests:**
  - The leader table test maps `A::NoteClip` to `R::ClipWebPage`, and the `+note` group has `c` with the label "clip web page".
  - A headless dialog test with the test clipboard set to `https://example.com/a`. The dialog shows the suggestion line and the field is empty. `Tab` fills the field. `Enter` on an empty field sends nothing.
  - A headless test: in a vault with no declaration the dialog shows no destination toggle and no word "wiki".
  - A headless test: the dialog reads the clipboard once, at open (the test clipboard counts reads).
  - A test that the FILES `[+]` menu lists "Clip web page" after the existing rows. Its key opens the dialog on the same folder.
- [ ] **Step 2: Run** the new tests and see them fail.
- [ ] **Step 3: Implement** the leaf, the route and `FileOp::ShowClip`. The dialog copies the structure of `new_entry_dialog.rs`. It has a field, the suggestion line, the destination line with the folder, and the hint row. When it opens, it reads `wiki_declaration` once and builds `ClipPrompt::new`.
- [ ] **Step 4: On Enter**, close the dialog, flash "Clipping HOST…", and spawn `clip_for_app` with `FetchPolicy::strict()` on the vault that opened the dialog. Send the flash from `result_message`. If `should_open` is true, open the note through the existing open-note message.
- [ ] **Step 5: Run** `cargo test -p kimun-notes` and `.github/scripts/check-host-fs.py`, and see both pass.

## Task 5: The GUI

**Files:**
- Modify: `gui/src/workspace/route.rs`, `gui/src/workspace/mod.rs`
- Modify: `gui/src/workspace/files.rs` (the `New` menu row, its label and its tooltip)
- Modify: `gui/src/workspace/palette.rs` (a test hook for the palette row)
- Create: `gui/src/workspace/clip_entry.rs`
- Test: `gui/src/workspace/palette_tests.rs`, and a new `clip_entry_tests.rs` (headless, same style as the `new_entry` tests)

**Interfaces:**
- Consumes: `ClipPrompt`, `clip_for_app`, `result_message`, `should_open`, `LeaderRoute::ClipWebPage`.
- Produces: `Workspace::open_clip_entry(&mut self, window, cx)`, and the element ids `CLIP_ENTRY_ID`, `CLIP_ENTRY_INPUT_ID`, `CLIP_ENTRY_SUGGESTION_ID`, `CLIP_ENTRY_TOGGLE_ID`, `FILES_NEW_CLIP_ID`.

- [ ] **Step 1: Write the failing tests:**
  - The palette lists "+note · clip web page", and running it opens the dialog.
  - The Files `New` menu has a "Clip web page" row after "Quick note", and `NEW_MENU_LABEL` names it.
  - When the system clipboard holds an https address, the dialog shows the suggestion and the field starts empty. A click or `Tab` fills the field. `Enter` on an empty field does nothing.
  - A vault with no declaration shows no toggle and no word "wiki".
  - A plain note result opens the note in the editor. A source result leaves the open note as it was and flashes the message.
  - A result that arrives after a vault switch does not open anything in the new vault.
- [ ] **Step 2: Run** `cargo test -p kimun-gui clip` and see them fail.
- [ ] **Step 3: Implement** the route arm (gated like `NewNote`, on `self.files.is_some()`, else `NO_WORKSPACE`), the dialog, and the menu row. When the dialog opens, read the clipboard once with `cx.read_from_clipboard()`. Run the clip with `cx.spawn_in`, as `run_wiki_setup` does in `palette.rs`. Carry the vault identity into the result, so a switched vault drops it.
- [ ] **Step 4: Run** `cargo test -p kimun-gui` and see all pass. A random GUI test can fail under load, so run a failure again before you debug it.

## Task 6: Documentation

**Files:**
- Modify: the user pages in `docs/content/using-kimun/` that list note actions and the wiki page `docs/content/using-kimun/wiki.md`
- Test: the docs build and `.github/scripts/check-agent-guidance.py`

- [ ] **Step 1: Add** a short section "Clip a web page" to the note-actions page. It names the leaf `n c`, the palette entry, the Files `New` menu row and the clipboard suggestion. It explains the two destinations. It states the limits: https only, public addresses, text only, and images stay remote links.
- [ ] **Step 2: Add** two sentences to `wiki.md`: in a wiki vault the clip defaults to a source, and one toggle makes it a plain note.
- [ ] **Step 3: Run** the zola build as `.github/workflows/docs.yml` does, and `python3 .github/scripts/check-agent-guidance.py`, and see both pass.
- [ ] **Step 4: Run** all gates in `.github/workflows/check.yml`, with `cargo fmt --all -- --check` last, and report the result.

## Self-Review

- **Spec coverage:** Tasks 3 to 5 cover the action, the prompt, the clipboard suggestion and the result behavior. Tasks 1 and 2 cover the destination, the properties and duplicates. Task 2 covers the strict fetch and the unchanged CLI and MCP. The glossary is done, and each task has its tests. Tasks 4 and 5 cover the places in the UI.
- **Deviations from the spec:** two. The spec lists the TUI leader leaf and the GUI `New` menu row. This plan also adds a row to the TUI FILES `[+]` menu, so the two apps match. The spec said a plain note has `created`. The new-note flow writes none, so the spec and this plan drop it.
- **Type consistency:** The names `ClipDestination`, `ClipResult`, `ClipRequest` and `ClipPrompt` appear with the same names in Tasks 2 to 5.
