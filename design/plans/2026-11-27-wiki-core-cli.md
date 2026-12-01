# Wiki core and CLI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add the wiki declaration and the sources protection. Add the `kimun wiki` commands `init`, `check`, `catalogue`, and `stamp`. Build them on new `NoteVault` methods in core.

**Architecture:** A hidden file `.kimun/wiki.toml` declares the wiki. It follows the pattern of `nfs/saved_searches.rs`: file access in `nfs`, a facade of `NoteVault` methods in a new `vault_wiki.rs`. A new `VaultConfig` flag turns on source protection. The CLI and the MCP vault set it. Each guarded write path in core calls one guard function. The check reads the index and the notes through existing `NoteVault` methods and makes no model call.

**Tech Stack:** Rust, `serde` and `toml` (already in core), `clap` (tui crate), `tokio` tests with `tempfile`.

**Spec:** `design/adr/0068-a-wiki-is-declared-in-the-vault-as-strict-toml-and-a-visible-schema-note.md`. The glossary terms are in `CONTEXT.md` (Wiki declaration, Wiki schema note, Proposed action). ADR 0067 covers the Ask slices, which are not part of this plan.

## Global Constraints

- Core's public API takes and returns `VaultPath` for vault paths. The declaration file stores them as strings.
- Never write `.md` or `/` as a literal in logic. Build note paths with `VaultPath::note_path_from`. The default folder constants can be string literals, as `DEFAULT_JOURNAL_PATH` is.
- All filesystem calls in core live in `nfs` or `system`, never in `lib.rs` or `vault_wiki.rs`. `python3 .github/scripts/check-host-fs.py` must pass.
- Paths are case-insensitive and lower case by default. Every folder comparison goes through `VaultPath`.
- The code must work on Windows, macOS, and Linux.
- Test files start with `#![cfg(test)]` and register in `core/src/tests/mod.rs`. They build a vault with `NoteVault::new(VaultConfig::new(crate::system::sys(dir)))`.
- The user commits the work. The plan has no commit steps. After each task, run the targeted tests and the gates named in that task, and report what passed.
- The full gate list is in the last task.

## Review Focus

These cases follow from the spec and no obvious test covers them. Each has a test in the task that owns the code.

1. A malformed `.kimun/wiki.toml` (an unknown key, a bad path). Automated edits fail with an error that names the file. Reads and the human editor still work. The protection never turns off by silence. (Task 2)
2. Source files with CRLF line endings. The body hash ignores line endings, so a Windows checkout does not flag every source. (Task 3)
3. `wiki init` run twice, or run in a vault that has part of the structure. The second run changes nothing and reports "kept". (Task 4)
4. `wiki stamp` run twice. The second run stamps nothing and makes no new backup. (Task 3)
5. Renaming a wiki page that a source links to. The rename is refused and names the source, because the link rewrite edits a protected note. (Task 2)

---

### Task 1: The declaration file

**Files:**
- Create: `core/src/nfs/wiki_declaration.rs`
- Modify: `core/src/nfs/mod.rs` (declare `pub mod wiki_declaration;`), `core/src/lib.rs` (re-export `WikiDeclaration`, as `SavedSearch` is), `core/src/error.rs` (new variant)
- Create: `core/src/vault_wiki.rs` (starts with `wiki_declaration` only), declared in `lib.rs` next to the other `vault_*` modules
- Test: `core/src/tests/wiki_declaration.rs`

**Interfaces:**
- Produces:
  - `pub struct WikiDeclaration { pub sources: String, pub wiki: String, pub log: String, pub schema: String, pub required_properties: Vec<String> }` with `Serialize`, `Deserialize`, `#[serde(deny_unknown_fields)]`. Paths are vault-absolute strings.
  - `impl WikiDeclaration`: `pub fn defaults() -> Self`, `pub fn with_folders(sources: &VaultPath, wiki: &VaultPath) -> Self`, `pub fn sources_path(&self) -> VaultPath`, `wiki_path`, `log_path`, `schema_path` (same shape), `pub fn validate(&self) -> Result<(), String>`.
  - `pub async fn read_wiki_declaration(ws: &SystemPath) -> Result<Option<WikiDeclaration>, FSError>` (a missing file gives `None`).
  - `pub async fn write_wiki_declaration(ws: &SystemPath, d: &WikiDeclaration) -> Result<(), FSError>`.
  - `VaultError::InvalidWikiDeclaration { message: String }`, a user error (add it to the `user_message` list in `error.rs`). Its text names `.kimun/wiki.toml`.
  - `NoteVault::wiki_declaration(&self) -> Result<Option<WikiDeclaration>, VaultError>`. It reads the file and tests the declaration. It maps a parse failure or a rule failure to `InvalidWikiDeclaration`.
- Defaults: sources `/sources`, wiki `/wiki`, log `/wiki/log.md`, schema `/wiki/schema.md`, `required_properties` `["summary", "sources", "updated"]`.

- [ ] **Step 1: Write the failing tests** in `core/src/tests/wiki_declaration.rs`:
  - `declaration_round_trips`: write `defaults()`, read it back, assert equal.
  - `missing_file_reads_as_none`.
  - `unknown_key_is_an_error`: a file with `colour = "red"` makes `wiki_declaration()` return `InvalidWikiDeclaration` whose message contains `wiki.toml`.
  - `validate_rejects_equal_folders`, `validate_rejects_wiki_inside_sources` (and the reverse), `validate_rejects_a_log_that_is_not_a_note_path`.
  - `folder_comparison_ignores_case_and_trailing_slash`: `with_folders` on `VaultPath::new("/Sources/")` gives `sources_path() == VaultPath::new("/sources")`.
- [ ] **Step 2: Run** `cargo test -p kimun_core wiki_declaration` and make sure the tests fail to compile or fail.
- [ ] **Step 3: Implement** the type and the two nfs functions. Use the read and write shape of `nfs/saved_searches.rs`, flat TOML keys, and `create_dir_all` for `.kimun/`. Then implement `validate` and `NoteVault::wiki_declaration`.
- [ ] **Step 4: Run** the targeted tests again and make sure they pass. Then run `cargo clippy -p kimun_core --all-targets -- -D warnings` and `python3 .github/scripts/check-host-fs.py`.

---

### Task 2: Source protection

**Files:**
- Modify: `core/src/vault_config.rs` (flag), `core/src/lib.rs` (field, guard, `save_note_unlocked` split), `core/src/vault_entries.rs` (guards), `core/src/vault_attachments.rs` (guards), `core/src/error.rs` (variant)
- Modify: `tui/src/cli/helpers.rs:149` and `tui/src/cli/mod.rs:115` (turn the flag on)
- Test: `core/src/tests/wiki_protection.rs`

**Interfaces:**
- Consumes: `NoteVault::wiki_declaration` and `WikiDeclaration::sources_path` from Task 1.
- Produces:
  - `VaultConfig::protect_sources: bool` (default `false`) and `pub fn with_protected_sources(mut self, protect: bool) -> Self`.
  - `VaultError::SourceProtected { path: VaultPath }`, a user error. Message: `{path} is in the sources folder that .kimun/wiki.toml protects. Automated edits cannot change it.`
  - `async fn ensure_not_protected(&self, path: &VaultPath) -> Result<(), VaultError>` (private). If the flag is off or there is no declaration, it returns `Ok`. A malformed declaration is an error (`InvalidWikiDeclaration`), so the guard fails closed.
  - `async fn ensure_directory_not_protected(&self, dir: &VaultPath) -> Result<(), VaultError>` (private). It refuses a directory that is the sources folder, holds it, or lies inside it.
  - `save_note_unlocked` becomes the guard plus `save_note_unchecked(&self, path, text)`. The guard applies only to a path where a file exists. Creating a source stays allowed. `save_note_unchecked` is the old body (backup, write, index). Task 3 calls it.

Guard sites:

- `save_note_unlocked`. It covers `save_note`, `append_to_note` on an existing note, `replace_in_note`, `toggle_task`, and the three property edits.
- `delete_note`, `rename_note`, `delete_directory`, and `rename_directory`.
- The attachment delete, rename, and overwrite methods. Read each method in `vault_attachments.rs` first.

`rename_note` also calls `get_backlinks(from)`. If any backlinking note is protected, it refuses, because the rewrite edits that note. `create_note` and `create_directory` have no guard.

- [ ] **Step 1: Write the failing tests** in `core/src/tests/wiki_protection.rs`. A helper builds a vault with `with_protected_sources(true)` and a declaration for `/sources` and `/wiki`, plus `/sources/a.md`.
  - `save_note_on_an_existing_source_is_refused`: the error matches `SourceProtected` and the file text is unchanged.
  - `create_note_in_sources_is_allowed`.
  - One refusal test for each of these calls: `append_to_note`, `replace_in_note`, `set_property`, `delete_note`, and `rename_note`.
  - Refusal tests for `delete_directory` on the sources folder, for `rename_directory` on an ancestor of it, and for an attachment in sources.
  - `rename_note_is_refused_when_a_source_links_to_it`: a source holds `[[page]]`, renaming `/wiki/page.md` returns `SourceProtected` naming the source, and nothing moved.
  - `protection_is_off_by_default`: with the flag false, the same operations succeed.
  - `no_declaration_means_no_protection`.
  - `a_malformed_declaration_blocks_automated_writes`: with an unknown key in the file, `save_note` returns `InvalidWikiDeclaration`, and `get_note_text` still works.
  - `source_match_ignores_case`: a note at `VaultPath::new("/Sources/A.md")` is protected.
- [ ] **Step 2: Run** `cargo test -p kimun_core wiki_protection` and make sure the tests fail.
- [ ] **Step 3: Implement** the flag, the variant, the two guards, and the guard calls. Keep the guard in one place (`lib.rs` or a new `vault_guard.rs`), not repeated in each method.
- [ ] **Step 4: Turn the flag on** at the two CLI vault builders. Add a CLI test with the existing CLI integration test pattern (`ls tui/tests`): `kimun note` overwrite of a source exits with code 2 and prints the refusal.
- [ ] **Step 5: Run** `cargo test -p kimun_core`, `cargo test -p kimun-notes --lib`, then clippy and `check-host-fs.py`. The existing backup and rename tests must still pass.

---

### Task 3: The source stamp

**Files:**
- Create: `core/src/wiki.rs` (public types and pure helpers, declared in `lib.rs`)
- Modify: `core/src/vault_wiki.rs`
- Test: `core/src/tests/wiki_stamp.rs`

**Interfaces:**
- Consumes: `save_note_unchecked` (Task 2), `WikiDeclaration` (Task 1).
- Produces:
  - `pub fn body_hash(text: &str) -> String`. It hashes the note text below the frontmatter block, after `nfs::to_lf`, with `nfs::hash_text` (xxhash64, seed 42), and formats it as 16 lower-case hex digits. Frontmatter is excluded so that writing the property does not change the hash. Find the existing frontmatter split in `note/properties` and reuse it.
  - `VaultError::WikiNotDeclared`, a user error. Message: `This vault has no wiki declaration. Run kimun wiki init.`
  - `pub struct StampReport { pub stamped: Vec<VaultPath> }`.
  - `NoteVault::wiki_stamp(&self) -> Result<StampReport, VaultError>`. It acts on each note under the sources folder that has no `content_hash` property. It sets `content_hash` to `body_hash`. If `ingested_at` is absent, it sets it to today (a `PropertyValue::Date`). It uses `save_note_unchecked`, so it bypasses protection. It backs up first. Today's date comes from `core/src/dates.rs`.

- [ ] **Step 1: Write the failing tests** in `core/src/tests/wiki_stamp.rs`:
  - `stamp_writes_both_properties`: after the call, `get_property(path, "content_hash")` equals `body_hash` of the body, and `ingested_at` is a `Date`.
  - `stamp_keeps_an_existing_ingested_at`.
  - `stamp_twice_stamps_nothing_the_second_time`: the second report is empty and the backup folder has no second copy.
  - `body_hash_ignores_frontmatter_changes`, `body_hash_is_the_same_for_lf_and_crlf`.
  - `stamp_works_on_a_protected_vault`: with `with_protected_sources(true)` it succeeds.
  - `stamp_without_a_declaration_is_wiki_not_declared`.
- [ ] **Step 2: Run** `cargo test -p kimun_core wiki_stamp` and make sure the tests fail.
- [ ] **Step 3: Implement** `body_hash`, the error variant, `StampReport`, and `wiki_stamp`. List the sources with the same walk as `browse_vault` (recursive, notes only).
- [ ] **Step 4: Run** the targeted tests, then `cargo test -p kimun_core` and clippy.

---

### Task 4: `wiki_init`

**Files:**
- Modify: `core/src/wiki.rs` (templates), `core/src/vault_wiki.rs`
- Test: `core/src/tests/wiki_init.rs`

**Interfaces:**
- Consumes: `write_wiki_declaration`, `WikiDeclaration::with_folders`, `NoteVault::create_directory`, `NoteVault::create_note`.
- Produces:
  - `pub struct WikiInitOptions { pub sources: Option<VaultPath>, pub wiki: Option<VaultPath> }` with `Default`.
  - `pub struct WikiInitEntry { pub what: String, pub created: bool }` and `pub struct WikiInitReport { pub entries: Vec<WikiInitEntry> }`. `what` reads like `.kimun/wiki.toml`, `folder /sources`, `note /wiki/schema.md`.
  - `pub fn schema_template(d: &WikiDeclaration) -> String` and `pub fn log_template() -> String`.
  - `NoteVault::wiki_init(&self, options: WikiInitOptions) -> Result<WikiInitReport, VaultError>`. It never overwrites. If a declaration exists, it keeps it and creates only the missing folders and notes named in it, ignoring the options. Otherwise it tests the new declaration and writes it. Then it creates the two folders, the schema note, and the log note. An existing folder or note counts as `created: false`.

The schema template is a normal note. It has the declared folder names filled in. It carries these sections:

- The three layers.
- The page format. The frontmatter has `summary`, `sources`, `updated`, and `type`.
- Naming, in kebab-case.
- Linking. Link each concept page from a parent. Cite sources by wikilink in `sources`.
- The ingest steps, how to answer a question, and the lint steps.
- The log entry format: date, source, pages touched, and main finding.

It tells the agent to write only under the wiki folder and never to edit the sources folder. Write it in plain English with short sentences.

- [ ] **Step 1: Write the failing tests** in `core/src/tests/wiki_init.rs`:
  - `init_creates_the_structure`: both folders, the declaration, the schema note, and the log note exist. The schema note text contains the declared sources folder name.
  - `init_twice_changes_nothing`: the second report has every entry with `created: false`, and the file contents are equal.
  - `init_keeps_an_edited_schema_note`.
  - `init_in_a_vault_with_notes_leaves_them_alone`.
  - `init_with_custom_folders_writes_them_to_the_declaration`.
  - `init_refuses_overlapping_folders` with `InvalidWikiDeclaration`.
  - `init_with_an_existing_declaration_ignores_the_options`.
- [ ] **Step 2: Run** `cargo test -p kimun_core wiki_init` and make sure the tests fail.
- [ ] **Step 3: Implement** the templates and `wiki_init`.
- [ ] **Step 4: Run** the targeted tests, then `cargo test -p kimun_core` and clippy.

---

### Task 5: `wiki_catalogue`

**Files:**
- Modify: `core/src/wiki.rs` (types), `core/src/vault_wiki.rs`
- Test: `core/src/tests/wiki_catalogue.rs`

**Interfaces:**
- Produces:
  - `pub struct CatalogueEntry { pub path: VaultPath, pub title: String, pub summary: Option<String>, pub page_type: Option<String> }`.
  - `pub struct Catalogue { pub entries: Vec<CatalogueEntry>, pub total: usize }`. `total` counts the pages before the cap.
  - `NoteVault::wiki_catalogue(&self, limit: usize) -> Result<Catalogue, VaultError>`. It lists the notes under the wiki folder, leaves out the declared log and schema notes, sorts by path, and keeps the first `limit`. `summary` and `page_type` come from the `summary` and `type` properties. A page without them has `None`. Without a declaration it returns `WikiNotDeclared`.
  - A shared helper `async fn wiki_pages(&self, d: &WikiDeclaration) -> Result<Vec<VaultPath>, VaultError>` (private, in `vault_wiki.rs`). Task 6 reuses it.

- [ ] **Step 1: Write the failing tests** in `core/src/tests/wiki_catalogue.rs`:
  - `catalogue_lists_pages_sorted_with_summary_and_type`.
  - `catalogue_leaves_out_log_and_schema`.
  - `catalogue_cap_keeps_total`: five pages, `limit` 2 gives two entries and `total` 5.
  - `catalogue_counts_a_page_with_no_properties`.
  - `catalogue_without_a_declaration_is_wiki_not_declared`.
  - `catalogue_ignores_notes_outside_the_wiki_folder`.
- [ ] **Step 2: Run** `cargo test -p kimun_core wiki_catalogue` and make sure the tests fail.
- [ ] **Step 3: Implement** the types, `wiki_pages`, and `wiki_catalogue`. Take the title from the index entry that `note_entry` or `load_note` gives.
- [ ] **Step 4: Run** the targeted tests, then clippy.

---

### Task 6: `wiki_check`

**Files:**
- Modify: `core/src/wiki.rs` (types and pure helpers), `core/src/vault_wiki.rs`
- Test: `core/src/tests/wiki_check.rs`

**Interfaces:**
- Consumes: `wiki_pages` (Task 5), `body_hash` (Task 3), `NoteVault::resolve_note_target`, `get_backlinks`, `get_properties`, `load_note`.
- Produces (all `Serialize`, rule names in `snake_case` in JSON):
  - `pub enum WikiRule { Orphan, UnresolvedLink, AmbiguousLink, MissingProperty, MissingSource, SourceModified, StalePage, Unstamped }`
  - `pub enum Severity { Problem, Info }`. Every rule is `Problem` except `Unstamped`, which is `Info`.
  - `pub struct WikiFinding { pub rule: WikiRule, pub severity: Severity, pub path: VaultPath, pub message: String }`
  - `pub struct WikiReport { pub declared: bool, pub notes_checked: usize, pub findings: Vec<WikiFinding> }` with `pub fn problems(&self) -> usize` (count of `Problem` findings).
  - `pub fn is_stale(page_updated: &PropertyValue, source_ingested: &PropertyValue) -> bool`. It compares the date parts of `Date` and `DateTime` values. The result is true only for a page date that is strictly earlier. Any other value type gives false.
  - `NoteVault::wiki_check(&self) -> Result<WikiReport, VaultError>`.
- Scope:
  - With a declaration, the notes under the wiki folder get six rules. The log and schema notes are left out. The rules are orphan, unresolved link, ambiguous link, missing property, missing source, and stale page.
  - With a declaration, the notes under the sources folder get only `SourceModified` and `Unstamped`.
  - Without a declaration, the three generic rules run on every note. Notes under the journal and inbox folders are left out. Use the vault's own `journal_path` and `inbox_path` fields.
- Rules:
  - Orphan: no backlink from another note. A link from the note to itself does not count.
  - Unresolved and ambiguous link: each `LinkType::Note` link from `load_note(path)?.get_markdown_and_links()` goes through `resolve_note_target`. Count each distinct raw link once for each note.
  - Missing property: one finding for each name in `required_properties` that the page lacks.
  - Missing source: each item of the `sources` list property loses its `[[` and `]]`, then goes through `NoteTarget::from_wikilink` in the page's folder. An item that is no note link, or that resolves to nothing, is a finding. An item that resolves to several notes is an `AmbiguousLink` finding.
  - Stale page: for each source that resolves, `is_stale(page.updated, source.ingested_at)`. A missing `updated` or `ingested_at` gives no finding here, because `MissingProperty` and `Unstamped` cover it.
  - Source modified: a source that has `content_hash` and whose `body_hash` differs.
  - Unstamped: a source with no `content_hash`.
- Findings sort by rule order, then by path, so the output is stable.

- [ ] **Step 1: Write the failing tests** in `core/src/tests/wiki_check.rs`, one for each rule and each scope case:
  - `orphan_page_is_reported_and_linked_page_is_not`, `self_link_does_not_save_an_orphan`.
  - `unresolved_wikilink_is_reported_with_the_missing_name`, `ambiguous_wikilink_is_reported`.
  - `missing_required_property_is_reported_once_for_each_name`.
  - `source_that_does_not_exist_is_reported`, `source_item_that_is_not_a_note_link_is_reported`.
  - `stale_page_is_reported_when_a_cited_source_is_newer`, `same_day_is_not_stale`, plus unit tests for `is_stale` on `Date` and `DateTime`.
  - `edited_source_is_reported_as_modified`, `unstamped_source_is_info`, `crlf_source_is_not_modified_after_stamp`.
  - `links_inside_sources_are_not_checked_when_declared`.
  - `log_and_schema_are_not_orphans`.
  - `without_a_declaration_only_the_generic_rules_run_and_journal_is_skipped`.
  - `empty_wiki_gives_no_findings`.
  - `problems_ignores_info_findings`.
- [ ] **Step 2: Run** `cargo test -p kimun_core wiki_check` and make sure the tests fail.
- [ ] **Step 3: Implement** the types, `is_stale`, and `wiki_check`. Start with one pass over the notes that calls the existing per-note methods. Do not add index queries in this slice.
- [ ] **Step 4: Run** the targeted tests, then `cargo test -p kimun_core` and clippy.

---

### Task 7: The `kimun wiki` command group

**Files:**
- Create: `tui/src/cli/commands/wiki.rs`
- Modify: `tui/src/cli/commands/mod.rs`, `tui/src/cli/mod.rs` (new `CliCommand::Wiki`, `CheckFailed` error), `tui/src/app/mod.rs` (map `CheckFailed` to exit code 1)
- Test: next to the existing CLI tests (`ls tui/tests` and `tui/src/cli`)

**Interfaces:**
- Consumes: the four `NoteVault` methods, `OutputFormat` from `tui/src/cli/output.rs`, `create_and_init_vault`.
- Produces:
  - `pub enum WikiSubcommand { Init { sources: Option<String>, wiki: Option<String> }, Check { format }, Catalogue { limit: usize, format }, Stamp }`. `--limit` defaults to 200. The folder flags are `--sources` and `--wiki`.
  - `pub async fn run(subcommand: WikiSubcommand, vault: &NoteVault) -> color_eyre::eyre::Result<()>` in `wiki.rs`.
  - `pub struct CheckFailed;` in `cli/mod.rs`, an error type that prints nothing. `run_cli_command` maps it to `ExitCode::from(1)`.
- Output:
  - `check`, text: one line for each finding as `problem|info  <rule>  <path>  <message>`, then a summary line. JSON: the serialized `WikiReport`. The command prints first. If `problems() > 0`, it then returns `Err(CheckFailed)`, so the vault closes first and the exit code is 1. Findings of `Info` severity alone give exit code 0.
  - `catalogue`, text: one line for each page `<path>  <title>  <summary>`. If `total` exceeds the entries, a last line says `N more pages`. JSON: the serialized `Catalogue`.
  - `init`, text: one line for each entry, `created` or `kept`, then the item. `stamp`, text: one line for each stamped path, or `Nothing to stamp.`
  - A vault with no declaration gives exit code 2 and the `WikiNotDeclared` message for `catalogue` and `stamp`.
  - A `check` run without a declaration is valid. It runs the generic rules.

- [ ] **Step 1: Write the failing tests**:
  - `wiki_init_then_check_exits_zero_on_a_fresh_vault`.
  - `wiki_check_exits_one_when_a_problem_exists_and_prints_the_report_first`.
  - `wiki_check_json_has_rule_names_in_snake_case`.
  - `wiki_catalogue_prints_the_more_line_when_capped`.
  - `wiki_stamp_without_a_declaration_exits_two_with_the_message`.
  - `wiki_check_with_only_info_findings_exits_zero`.
- [ ] **Step 2: Run** the new tests and make sure they fail.
- [ ] **Step 3: Implement** the subcommands and the exit code mapping. Register `Wiki` in `CliCommand` and in `run_cli`.
- [ ] **Step 4: Run** `cargo test -p kimun-notes --lib` and the CLI integration tests. Try the commands by hand on a scratch workspace, and report what you saw for `init`, `check`, `catalogue`, and `stamp`.

---

### Task 8: Gates and wrap-up

- [ ] **Step 1:** Touch the sources so that clippy and rustdoc run cold: `rtk proxy find core server tui -name '*.rs' -exec touch {} +`.
- [ ] **Step 2:** Run the seven gates in this order and report each result:

```bash
cargo fmt --all -- --check
grep -rn --include='*.rs' -E '\bcrate::' tui/src/ropetext tui/src/server_client | grep -vE '^[^:]+:[0-9]+: *//' | grep -vE '\bcrate::(ropetext|server_client)::'
python3 .github/scripts/check-host-fs.py
cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test --workspace
```

- [ ] **Step 3:** If `cargo fmt` reflowed anything after an earlier gate, run `cargo fmt --all -- --check` last. Public doc comments must not link to private items.
- [ ] **Step 4:** Run `python3 .github/scripts/check-agent-guidance.py` and read the result. If it fails, read what it compares before changing anything.
- [ ] **Step 5:** The user docs and the skill are slice 3. Do not add them here. List in the report any command text that slice 3 must describe.
