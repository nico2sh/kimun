# M7a — D2: properties logic into logic (TUI only; behaviour byte-identical)

Spec: plans/m7/inventory.md §D2 (authoritative; read §0-§5 and "User rulings" too). Source:
tui/src/components/dialogs/properties_dialog.rs (+ dialogs/mod.rs:38-48), existing `logic::properties`.
Move the toolkit-free parts into `tui/src/logic/properties/` (extend the existing module):
`PropertyForm` field model without keys (key, value(s), kind cycle, orig_key, orig_text, was_bare, current_kind,
inferred_kind, input_values), `plan_write(entries, form, forced) -> Result<WritePlan, FormError>` holding EVERY
refusal and no-op rule of `submit` (key required, add-never-overwrites via property_keys_match, unchanged edit
writes nothing, value required, bare-key rename-only), `async fn run_write(vault, path, plan, tx) ->
Result<String, PropertyWriteError>` that sends `NoteReloadFromDisk` when the file changed (the
rename-then-failed-set rule) and `PropertyWritten`, `run_delete`, `load` / `load_keys`, and the store-anyway rule
(`show_write_error`) as a fn. The dialog calls them; its render/keys stay in components.
- Behaviour MUST stay byte-identical: the 36 dialog tests stay unchanged and green. Re-exports at old paths.
- logic names no UI crates nor crate::{components,app,app_screen} (check-logic-layer.sh); FS mutation only via
  core calls (set_property/remove_property etc.); no `.md`/`/` hardcoding.
- Logic tests on a temp vault per rule: add, edit same value = no write, rename only, rename + set fails ->
  changed=true (reload sent), mismatch -> store-anyway kind, malformed frontmatter -> read-only, delete, load/keys.
- Report plans/m7/task-d2-report.md with the exact API G2 (GUI Properties dialog) should call, the messages sent
  (NoteReloadFromDisk, OverlayData::{PropertiesLoaded, PropertyWritten, PropertyKeysLoaded}) and when, the
  busy/refusal rules the GUI must mirror, and the exact wording of the TUI's error/hint strings.
