# The API key and the card switch in Preferences: implementation plan

> For agentic workers: REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: A user sets the API key and turns retrieval cards on or off in Preferences, in the GUI and in the TUI. No hand edit of `llm.toml` or `.kimun/retrieval.toml` is needed.

Architecture: Core gets a writer for `write_cards` in `nfs::retrieval_settings`. The agent configuration in `tui/src/agent/config.rs` gets one save that writes the fields and a key change together. The logic layer gets the rules: `LlmDraft` learns a key edit, and a new `RetrievalDraft` holds the card switch. Each frontend then draws the new rows and saves them with the rest of the draft.

Tech stack: Rust, the `kimun_core`, `kimun-notes` and `kimun-gui` crates. `toml_edit` is already a dependency of core. No new dependency.

Spec: `design/specs/2026-12-04-llm-preferences-design.md`. The decision numbers below refer to that spec.

## Global constraints

- Core owns every file operation on vault content (CLAUDE.md). The write of `.kimun/retrieval.toml` lives in `core/src/nfs/retrieval_settings.rs`. Neither frontend touches the file.
- `llm.toml` is host-scoped configuration. It stays in `tui/src/agent/config.rs` and is written through `kimun_core::system::write_private_file`, as today.
- The key never reaches a log, a `Debug` output, an error message or an accessibility label. The masked GUI input already keeps its value out of the label.
- The owner commits. Do not commit, stage or stash.
- Run cargo with `TMPDIR=/dev/shm/kimun-tmp`. If the folder is missing, create it.
- After each task, run the full test suites of every touched crate, and report the counts before and after.
- Docs and design records use the plain-English style: short sentences, no semicolons, no em-dashes.

## Review focus

1. A vault with `.kimun/retrieval.toml` that holds a comment and another key. Turning cards off keeps both. Test in Task 1.
2. A vault with no `.kimun/retrieval.toml`. Opening and saving Preferences with the checkbox untouched creates no file. Test in Task 1 and Task 3.
3. A first-time user with no `llm.toml` picks a provider, types a model and a key, and saves once. The file holds all three. Test in Task 2 and Task 3.
4. A user changes the provider and types a new key in one Save. The new key is in the file. Test in Task 2.
5. A user changes the provider and types no key. The old key is dropped, as today. Test in Task 2.
6. `ANTHROPIC_API_KEY` is set and the provider is `anthropic`. The override line shows. With a base URL on another host, it does not. Test in Task 3.
7. The typed key never shows in a rendered TUI frame or a GUI accessibility label. Test in Task 4 and Task 5.

---

### Task 1: Core writes the card switch

Files:
- Modify: `core/src/nfs/retrieval_settings.rs`
- Modify: `core/src/lib.rs` (export beside `read_retrieval_settings`)

Both frontends load and save the draft from code that is not async: the TUI `do_save` and the GUI background job. So the new functions are blocking. The async `read_retrieval_settings` stays for the agent.

- [ ] Add `read_retrieval_settings_blocking(workspace_path: &SystemPath) -> Result<RetrievalSettings, FSError>`. It behaves like the async read: a missing file gives the defaults, a file that does not parse gives `FSError::SerializationError` that names the file.
- [ ] Add `write_write_cards(workspace_path: &SystemPath, on: bool) -> Result<(), FSError>`. It reads the file with `toml_edit`, sets only `write_cards`, and writes the file back. It keeps other keys and comments (decision 8). If `.kimun/` or the file is missing, it creates them.
- [ ] If the existing file does not parse, `write_write_cards` returns the error and writes nothing (decision 9).
- [ ] The "write only on change" rule (decision 6) belongs to the caller, not to this function. Document that in its doc comment.
- [ ] Tests: missing file then `write_write_cards(false)` gives a file that `from_toml` reads as `false`. A file with `# note\nfuture = 1\nwrite_cards = true\n` keeps the comment and `future` after a write. A file with `write_cards = 3` is refused and left unchanged. The blocking read gives the defaults for a missing file.

### Task 2: One save for the fields and the key

Files:
- Modify: `tui/src/agent/config.rs`

- [ ] Add `pub enum KeyChange { Keep, Set(String), Remove }`. Its `Debug` redacts the key, as `LlmFile` does.
- [ ] Add `save_fields_and_key_at(path, fields, key: &KeyChange)`. With `Keep`, it behaves as `save_fields_at` does today, including the drop rule for a new endpoint. With `Set`, it writes the trimmed key whatever the endpoint (decision 20). With `Remove`, it writes no key. If the file does not exist yet, it creates it (decision 19). A file that does not parse is an error and is not written over.
- [ ] Make `save_fields_at` call `save_fields_and_key_at` with `KeyChange::Keep`, so the two cannot drift.
- [ ] `set_key_at` and `kimun llm key` do not change.
- [ ] Tests: the review focus items 3, 4 and 5. `Remove` on a file with a key leaves no `api_key`. The reasoning effort and `embedding_model_path` stay in every case. A `Set` with only spaces counts as no key typed and behaves as `Keep`.

### Task 3: The rules in the logic layer

Files:
- Modify: `tui/src/logic/preferences.rs`
- Test: `tui/src/logic/preferences/tests.rs`

`LlmDraft` gets the key edit:

- [ ] Add a private `key: KeyChange` to `LlmDraft`, with `Keep` after load and after a save that worked.
- [ ] Add `set_key_text(&str)`: empty or spaces give `Keep`, other text gives `Set`. Add `remove_key()` and `undo_remove_key()` (the TUI toggles the row, the GUI button reads "Undo remove" while marked).
- [ ] `dirty()` is also true for a key change, but only with a model (decision 21). A broken file stays never dirty.
- [ ] `save_to` calls `save_fields_and_key_at`. If the key changed, it returns `true`, so both frontends reopen the workspace (decision 22). After the save, `has_file_key` follows the change and `key` goes back to `Keep`.
- [ ] Replace `key_line` and its `LLM_KEY_COMMAND` text. The key line shows the source label, and "key: will be removed" while removal is marked (decision 17). If nothing else uses `LLM_KEY_COMMAND`, remove it.
- [ ] Add `override_line_with(env) -> Option<String>`: if `key_source_with(env)` is `KeySource::Env`, the decision 23 text, else `None`. Decision 24 then follows from `key_source_with`.
- [ ] Add `key_placeholder()` (decision 14) and `key_hint()`: "Type a model first." while the model is empty, "Optional for a local server." for `openai` on another host, else `None` (decisions 18 and 21).

The new `RetrievalDraft` holds the card switch:

- [ ] Fields: the workspace path (`Option<SystemPath>`), the value in effect, the edited value, and `load_error: Option<String>`.
- [ ] `load_for(workspace: Option<&SystemPath>)` uses the blocking read of Task 1. `None` gives a draft whose row is disabled (decision 11).
- [ ] `dirty()` is true if the edited value differs from the value in effect and there is no load error (decision 6). Otherwise it is false.
- [ ] If the draft is dirty, `save()` calls `write_write_cards`. Then the new value becomes the value in effect.
- [ ] Add constants for the checkbox label, the hint of decision 4 and the text of decision 11. Both apps then show the same words.
- [ ] Tests: the review focus items 2 and 6. Key dirty without a model is false. A key typed then cleared is not dirty. The key line never contains the typed key.

### Task 4: The TUI section

Files:
- Modify: `tui/src/components/single_line_input.rs` (masked mode)
- Modify: `tui/src/components/preferences/llm_section.rs`
- Modify: `tui/src/app_screen/preferences.rs`

- [ ] Add a masked mode to `SingleLineInput` that draws one `•` per character and keeps the cursor math right (decision 15). Editing stays the same.
- [ ] Add rows after the base URL row: the key field (masked), "Remove key", and the card checkbox. Reuse the toggle keys of the other sections (`Enter` or `Space` in `display_section.rs`). In the key field, `Enter` bubbles up to save, as in the other fields.
- [ ] Draw the key line, the field hint and the card hint. If an override line is present, draw it too. A disabled card row (no workspace or a broken file) shows its reason and takes no toggle.
- [ ] If the screen opens, `app_screen/preferences.rs` loads `RetrievalDraft` for the current workspace. Count it in the dirty check, and save it in `do_save` after the AI provider. A failed card write reports through `IndexOutcome::Failed`, like a failed `llm.toml` write.
- [ ] Update the section's doc comment: the key is now edited here, never shown.
- [ ] Tests: typing a key renders only `•`. "Remove key" changes the key line. The checkbox toggles and makes the screen dirty. A broken `retrieval.toml` disables the row. Save writes both files. Replace `renders_the_key_source_and_the_command_never_a_key`.

### Task 5: The GUI section

Files:
- Modify: `gui/src/workspace/preferences/llm.rs`
- Modify: `gui/src/workspace/preferences.rs`
- Test: `gui/src/workspace/preferences_tests.rs`

- [ ] Add the key input: `InputState::new(...).masked(true)` with `Input::mask_toggle()` (decision 15). Its change event calls `set_key_text`. Add it to `llm_field_focused`.
- [ ] Add the "Remove key" button. It reads "Undo remove" while removal is marked. Follow the clickable style of the other buttons in the section.
- [ ] Add the card checkbox with the kit `Checkbox`, as `preferences.rs` already uses one, and its hint.
- [ ] Load `RetrievalDraft` with the LLM draft, off the UI thread. If the window names another vault, read it again. Drop a result for a folder that the window no longer names, as `preferences/wiki.rs` does.
- [ ] Save: the card write runs in the same background job as the `llm.toml` write. A key change already makes `llm_save_job` return a job, so the workspace reopens. A card-only change does not reopen.
- [ ] After a save that worked, clear the key input.
- [ ] Update the module doc comment, which says that the key is never edited here.
- [ ] Tests: the key input's accessibility label never holds the typed key (review focus 7). A typed key with a model makes the view dirty and Save writes it to a temporary `llm.toml`. The checkbox writes a temporary vault's `retrieval.toml`. No workspace disables the checkbox.

### Task 6: Docs and records

Files:
- Modify: `docs/content/using-kimun/ai.md`
- Modify: `docs/content/getting-started/configuration.md`
- Modify: `docs/content/using-kimun/cli.md` (if it says that the CLI is the only way to set the key)
- Modify: `design/specs/2026-12-01-local-retrieval-design.md` (dated amendment)

- [ ] In `ai.md`, set the key in Preferences first, with `kimun llm key` as the other way. Explain the override line and the `base_url` exception (decisions 23 and 24). Say that the next question uses a saved key change.
- [ ] In `ai.md`, describe the card checkbox with the explanation of decision 4. Say that each card adds output tokens to a question. Keep the `retrieval.toml` example for people who edit the file.
- [ ] In `configuration.md`, change "Set the key with `kimun llm key`. Preferences never shows the key." to name Preferences first. Keep the statement that Preferences never shows a stored key. Name the card checkbox next to `write_cards`.
- [ ] Add `## Amendment, 2026-12-04: Preferences sets the key and the card switch` to the local-retrieval spec, with a pointer to the new spec.
- [ ] Build the docs site, as the CI docs gate does, and fix any broken link.

## Release note text

The release PR scaffolds `release-notes/<version>.md`. Put this text into that file (decision 29):

> You can now set the API key for Ask in Preferences, under AI provider. You no longer need `kimun llm key` or a hand edit of `llm.toml`. The same section has a new checkbox that turns retrieval cards on or off for the open vault.
