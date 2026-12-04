# OKF as the wiki format: implementation plan

> For agentic workers: REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: A Kimün wiki is a conformant Open Knowledge Format (OKF) v0.3 bundle on disk, and every Kimün tool reads, writes, checks and teaches that format.

Architecture: Core gets a reader and a writer for nested YAML values, because `generated` and `sources` are now maps. A pure module, `wiki_okf`, holds the OKF page model. The wiki rules, the catalogue, the cards and a new index writer read pages through it. Kimün code sets `generated`, adds source entries and log entries, so a model never has to write those structures by hand.

Tech stack: Rust, the existing `kimun_core`, `kimun-notes` and `kimun-gui` crates, `yaml-rust2` (already a core dependency). No new dependency.

Spec: `design/specs/2026-12-03-okf-wiki-design.md` (decisions 1 to 34). It amends `design/adr/0068-a-wiki-is-declared-in-the-vault-as-strict-toml-and-a-visible-schema-note.md` and `design/specs/2026-12-01-wiki-query-design.md`. Path rules: `design/adr/0051-wikilinks-name-markdown-links-path.md`. OKF v0.3: `https://github.com/open-knowledge-format/open-knowledge-format` (SPEC.md).

## Decisions this plan adds

The design leaves some choices to the builder, and the code showed four gaps. The plan settles them as follows. The owner can reject any of them at review.

1. Kimün writes the OKF structures. A model never writes `generated` or a `sources` entry as YAML text. Two new actions do it: `cite_source` adds a `sources` entry, and `add_log_entry` adds a log entry under today's heading. Ask stamps `generated` after it applies an action to a wiki page. Reason: a model writes nested YAML badly, and the design's anti-goal says that Kimün must keep the files valid without an LLM.
2. A move keeps `sources` working. When a note with `sources[].resource` entries moves, core rewrites each relative `resource` so that it names the same note from the new folder. Without this, every regroup breaks the sources of every moved page. ADR 0051 already rewrites a moved note's own relative body links, so this extends the same rule to the frontmatter.
3. The `id` of a source entry is the file name of the source note without its extension, for example `2026-12-03-wozniak-supermemo`. The model can then predict the footnote label `[^2026-12-03-wozniak-supermemo]` from the source path.
4. `generated.by` for Ask is `kimun/<model>`, for example `kimun/claude-opus-5-5`. A regroup that the Ask model proposed uses the same actor. `generated.at` is the current UTC time, as `YYYY-MM-DDTHH:MM:SSZ`. OKF requires `generated.by`, so `wiki check` also reports a `generated` with no `by`.
5. Severity of the new rules. `stale_index` and `log_name` are problems, because they break the bundle for other tools. `wikilink_in_wiki` and `sources_outside_wiki` are info, as the design calls them warnings. `invalid_property` is a problem.
6. Every folder under the wiki folder that holds a page at any depth gets an `index.md`. It lists its direct pages and its direct subfolders. The design names the wiki folder and the group folders, and this is the same rule for a wiki with no nested folders. Kimün deletes an `index.md` it finds in a folder with no pages, because OKF reserves the name.
7. A `sources` entry whose `resource` has a URI scheme (`https:`, for example) is a web citation. It is never a `missing_source` finding and is never checked for staleness.
8. The Kimün server crate (`server/`) and its client DTOs keep the old names. Task 17 of `design/plans/2026-12-01-local-retrieval-plan.md` deletes them. Until then, Ask through the server teaches the old format. The tui maps `description` to the DTO field `summary` at the boundary.
9. `wiki init` writes the first root `index.md`, so a new wiki is a conformant bundle at once.

## Global constraints

- Core owns every file operation on vault content (CLAUDE.md). Index files and log entries are written through `NoteVault` methods, never with `std::fs` in a frontend.
- Never hardcode `.md` or `/`. Build paths with `VaultPath` (`note_path_from`, `append`, `get_parent_path`, `relative_link_from_note`, `flatten`).
- Core's public API takes and returns `VaultPath` for vault paths.
- Kimün keeps every frontmatter key it does not use. An edit of one key never changes the text of another key (OKF §11.2).
- Wiki files never use a leading `/` in a path. Every path is relative to the file that holds it (design decision 4).
- Property names, as constants in `core/src/nfs/wiki_declaration.rs`: `type`, `title`, `description`, `tags`, `generated`, `sources`. Map keys: `by`, `at`, `resource`, `id`. Root index keys: `okf_version: "0.3"` and `title`.
- The catalogue cap stays 200 entries, and the description cap stays 200 characters.
- No migration and no reading of the old format. The wiki feature is unreleased.
- The owner commits. Each task ends with green gates and a suggested commit message. Do not commit, stage or stash.
- Run cargo with `TMPDIR=/dev/shm/kimun-tmp`. If the folder is missing, create it.
- After each fix, run the full test suites of every touched crate and report the counts before and after.
- Docs, ADR and plan prose follow the plain-English style: short sentences, no semicolons, no em-dashes. A lint hook flags violations on write.
- The two copies of each skill stay byte-identical: `python3 .github/scripts/check-agent-guidance.py`.

The gates, run from the repository root after `find core tui gui -name '*.rs' -exec touch {} +`:

```bash
cargo fmt --all -- --check
python3 .github/scripts/check-host-fs.py
python3 .github/scripts/check-agent-guidance.py
python3 .github/scripts/check-design-records.py
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p kimun-notes --features embeddings --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test -p kimun_core && cargo test -p kimun-notes && cargo test -p kimun-gui
# plus the module-boundary step of .github/workflows/check.yml
```

A random GUI test fails in about one of three full runs under load. Run it once more before you debug it.

## Review focus

1. A user east of UTC ingests a source in the morning. The agent stamps the page with a UTC time that falls on the day before. The page must not be stale. Test in Task 4: `generated_at_is_compared_as_a_local_day`.
2. A regroup moves a page into a subfolder. Its `sources` must still resolve, and `wiki check` must report no `missing_source`. Test in Task 7: `regroup_keeps_the_sources_of_a_moved_page`.
3. A user edits `description` in the properties dialog of a page that has `generated` and `sources` maps. Both maps must stay as they were, byte for byte. Test in Task 1: `set_keeps_a_nested_entry_byte_for_byte`.
4. A split empties a group folder. Its generated `index.md` must go, and the folder must go with it. Test in Task 7: `split_removes_the_index_of_an_emptied_folder`.
5. A page name with a space is linked from `index.md` and from a `resource`. Another OKF tool must be able to follow the link, and Kimün must read it back. Test in Task 2: `okf_path_round_trips_a_space_and_parentheses`.

---

### Task 1: Nested YAML values in frontmatter

Core reads only scalar and list properties today. A mapping, or a list of mappings, is dropped by `parse` and refused by `set`. That stays, so the properties dialogs never show or overwrite `generated` or `sources`. This task adds a separate reader and writer for one nested entry.

Files:
- Modify: `core/src/note/properties/mod.rs` (new `YamlNode`, `NoteProperties::node`, `NoteProperties::set_node`, `NoteProperties::has_key`)
- Modify: `core/src/note/properties/yaml_formatter.rs` (the conversion from `Yaml`, the rendering, the splice)
- Test: the `tests` modules of both files

Interfaces:
- Produces:
  - `pub(crate) enum YamlNode { Null, Scalar(String), List(Vec<YamlNode>), Map(Vec<(String, YamlNode)>) }`. A map keeps the key order of the file. Integers, reals and booleans become `Scalar` with their written text.
  - `NoteProperties::node(&self, key: &str) -> Option<YamlNode>`: the top-level value of `key` (case-insensitive, like the other readers). It gives `None` for an absent key, a block that is not YAML, and a block that does not parse.
  - `NoteProperties::has_key(&self, key: &str) -> bool`: the key is present with a value that is not `Null` and not an empty scalar. It counts maps and lists of maps.
  - `NoteProperties::set_node(&self, key: &str, node: &YamlNode) -> Result<String, FrontmatterError>`: the text with `key` set to `node`. A text with no block gets a new YAML block. A TOML block gives `FrontmatterError::Refused`.

Rendering rules for `set_node`. Every scalar is written double-quoted, with `\` and `"` escaped. A map whose values are all scalars is one flow line: `generated: { by: "kimun/m", at: "2026-12-03T10:00:00Z" }`. A list of such maps is a block list:

```yaml
sources:
  - resource: "sources/a.md"
    id: "a"
```

An empty list is `key: []`. The splice reuses `entry_ranges`, `append_at` and `verify_others`. After the splice, `node(key)` must equal `node` (compare with scalars as text) and every other key must be unchanged, or the edit is refused.

- [ ] Step 1: Write the failing tests in `yaml_formatter.rs`:
  - `node_reads_a_flow_map`: `generated: { by: a/b, at: "2026-12-03T10:00:00Z" }` gives `Map([("by", Scalar("a/b")), ("at", Scalar("2026-12-03T10:00:00Z"))])`.
  - `node_reads_a_block_list_of_maps`: two entries with `resource` and `id` give `List([Map(..), Map(..)])` in file order.
  - `set_node_replaces_only_its_entry`: a block with `type`, `sources` (two-line block list) and `tags`. Setting `sources` to three entries keeps the `type` and `tags` lines unchanged and in place.
  - `set_node_appends_a_missing_key`.
  - `set_node_refuses_toml`.
  - `set_keeps_a_nested_entry_byte_for_byte`: a block with `description: Old`, a `generated` flow map and a `sources` block list. `NoteProperties::set("description", Text("New"))` changes only the description line. The other lines are equal byte for byte.
  - `has_key_counts_a_map_and_skips_an_empty_value`: `generated: {..}` is true, `generated:` is false, `type: ""` is false.
- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core properties`. Expected: the new tests fail to compile.
- [ ] Step 3: Implement the four items above.
- [ ] Step 4: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core`. Expected: PASS, with the earlier count plus the new tests.
- [ ] Step 5: Run the gates. Suggested message: `feat(core): read and write one nested YAML frontmatter entry`.

### Task 2: The OKF page model

A pure module with no file access. Later tasks read every wiki page through it.

Files:
- Create: `core/src/wiki_okf.rs` (declare it in `core/src/lib.rs`, `pub(crate)`)
- Modify: `core/src/nfs/wiki_declaration.rs` (the property constants)
- Test: unit tests in `core/src/wiki_okf.rs`

Interfaces:
- Produces, in `core/src/nfs/wiki_declaration.rs`: `PROP_TYPE = "type"`, `PROP_TITLE = "title"`, `PROP_DESCRIPTION = "description"`, `PROP_GENERATED = "generated"`, `PROP_SOURCES = "sources"`. `PROP_SUMMARY` and `PROP_UPDATED` are removed. `DEFAULT_REQUIRED_PROPERTIES: [&str; 4] = [PROP_TYPE, PROP_DESCRIPTION, PROP_SOURCES, PROP_GENERATED]`. Callers of the removed names stop compiling here. Fix each one with the new name, and leave rule changes to Tasks 4 and 7.
- Produces, in `core/src/wiki_okf.rs`:
  - `pub(crate) const OKF_VERSION: &str = "0.3";`, `INDEX_NOTE: &str = "index"`, `LOG_NOTE: &str = "log"` (file names without extension, used with `VaultPath::note_path_from`).
  - `pub(crate) fn is_reserved_note(path: &VaultPath) -> bool`: the note's name is `index` or `log`, compared case-insensitively.
  - `pub(crate) enum GeneratedAt { Date(NaiveDate), DateTime(DateTime<FixedOffset>) }` and `pub(crate) fn parse_generated_at(text: &str) -> Option<GeneratedAt>`. It accepts `YYYY-MM-DD` and RFC 3339 with an offset (`Z` or `+hh:mm`). A time with no offset gives `None`.
  - `pub(crate) struct Generated { pub by: Option<String>, pub at: Option<GeneratedAt>, pub at_text: Option<String> }` and `pub(crate) fn read_generated(node: &YamlNode) -> Result<Generated, String>`. A node that is not a map gives `Err` with the text that `wiki check` shows.
  - `pub(crate) struct OkfSource { pub resource: Option<String>, pub id: Option<String> }` and `pub(crate) fn read_sources(node: &YamlNode) -> Result<Vec<OkfSource>, String>`. A node that is not a list gives `Err`. A list item that is not a map gives an `OkfSource` with `resource: None`.
  - `pub(crate) fn sources_node(sources: &[OkfSource]) -> YamlNode` and `pub(crate) fn generated_node(by: &str, at: DateTime<Utc>) -> YamlNode` (the time as `%Y-%m-%dT%H:%M:%SZ`).
  - `pub(crate) fn has_uri_scheme(resource: &str) -> bool`: true for an RFC 3986 scheme before the first `:`. A scheme is a letter, then letters, digits, `+`, `-` or `.`. The `:` comes before any `/`.
  - `pub(crate) fn resolve_resource(page: &VaultPath, resource: &str) -> Option<VaultPath>`: `None` for a URI scheme. Otherwise percent-decode it, append it to the page's folder, flatten it and make it absolute. A bare `a.md` is the note beside the page, never a name lookup (OKF §6). A leading `/` counts from the vault root, as Kimün reads it, and `wiki check` never sees one from Kimün.
  - `pub(crate) fn okf_link_path(target: &VaultPath, from_note: &VaultPath) -> String`: `target.relative_link_from_note(from_note)` as text, with ` `, `(`, `)` and `%` percent-encoded.
  - `pub(crate) fn okf_folder_link(folder: &VaultPath, from_note: &VaultPath) -> String`: the same for a folder, with a trailing `/` (OKF §8.1, `topic/`).
  - `pub(crate) fn page_title(text: &str, path: &VaultPath) -> String`: If the `title` property is non-empty text, it gives that text. Otherwise it gives the note's file name without extension (design decision 27).
  - `pub(crate) fn source_id(source: &VaultPath) -> String`: the file name without extension.
  - `pub(crate) fn is_stale<Tz: TimeZone>(generated_at: &GeneratedAt, ingested_at: &PropertyValue, local: &Tz) -> bool`: a `DateTime` is converted to `local` before its date is taken, and a `Date` is used as written. If its date is before the date part of `ingested_at`, the page is stale. The same day is not stale. Other value types give false. Production passes `chrono::Local`. Delete the old `crate::wiki::is_stale`.

- [ ] Step 1: Write the failing tests in `core/src/wiki_okf.rs`:
  - `reserved_notes_are_index_and_log`: `/wiki/index.md`, `/wiki/bees/log.md` and `/wiki/Index.md` are reserved. `/wiki/logbook.md` is not.
  - `generated_at_takes_a_date_or_an_offset_time`: `2026-12-03`, `2026-12-03T10:00:00Z` and `2026-12-03T10:00:00+09:00` parse. `2026-12-03T10:00:00` and `soon` give `None`.
  - `read_generated_refuses_a_scalar` and `read_sources_keeps_an_item_with_no_resource`.
  - `resolve_resource_counts_from_the_page_folder`: from `/wiki/bees/a.md`, `../sources/x.md` gives `/wiki/sources/x.md`, and `x.md` gives `/wiki/bees/x.md`. `https://e.com/x` gives `None`.
  - `okf_path_round_trips_a_space_and_parentheses`: for `/wiki/my page (2).md` linked from `/wiki/index.md`, `okf_link_path` gives `my%20page%20%282%29.md`, and `resolve_resource` of that text from `/wiki/index.md` gives the same `VaultPath`.
  - `folder_link_ends_with_a_slash`: `okf_folder_link(/wiki/bees, /wiki/index.md)` is `bees/`.
  - `page_title_falls_back_to_the_file_name`.
  - `generated_at_is_compared_as_a_local_day`: with `FixedOffset::east_opt(9 * 3600)`, `at = 2026-12-02T23:30:00Z` against `ingested_at = 2026-12-03` is not stale. With `FixedOffset::west_opt(5 * 3600)` and `at = 2026-12-03T02:00:00Z` it is stale.
- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core wiki_okf`. Expected: fail to compile.
- [ ] Step 3: Implement the module. Make the code compile again where the removed constants were used, with no rule change.
- [ ] Step 4: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core`. Expected: the new tests pass. Tests that assert the old names (`wiki_declaration.rs:217`, the regroup tests) fail, and Tasks 3, 4 and 7 fix them. List the failing test names in the task report.
- [ ] Step 5: Suggested message: `feat(core): the OKF page model`.

### Task 3: Declaration, layout and folder roles

Files:
- Modify: `core/src/nfs/wiki_declaration.rs` (`defaults`, `validate`)
- Modify: `core/src/index/implicit.rs`, `core/src/lib.rs:242` (the sources folder in `ImplicitProps`)
- Modify: `core/src/vault_wiki.rs` (`wiki_pages`, `ensure_wiki_layout`)
- Modify: `core/src/wiki.rs` (`log_template`)
- Modify: `tui/src/logic/wiki_settings.rs`, `tui/src/components/preferences/wiki_section.rs`, `gui/src/workspace/preferences/wiki.rs` only where a test or a text names `/sources` as the default
- Test: `core/src/tests/wiki_declaration.rs`, `core/src/tests/wiki_init.rs`, `core/src/tests/wiki_configure.rs`, the index tests for implicit properties, `tui/src/components/preferences/wiki_section.rs:1017,1043`, `gui/src/workspace/preferences_wiki_tests.rs:234,241,326,547`

Interfaces:
- Consumes: `is_reserved_note` (Task 2).
- Produces:
  - `WikiDeclaration::defaults()` gives `wiki = "/wiki"`, `sources = "/wiki/sources"`, `log = "/wiki/log.md"`, `schema = "/wiki/schema.md"`, and the four default required properties.
  - `validate` allows the sources folder inside the wiki folder. It still refuses the same folder, the wiki folder inside the sources folder, and a log or schema note inside the sources folder.
  - `ImplicitProps { journal, wiki: Option<VaultPath>, sources: Option<VaultPath> }`. `is_wiki_page` is false for a note under `sources` and for a reserved note. The fingerprint includes the sources folder, so a changed layout rebuilds the index.
  - `NoteVault::wiki_pages` leaves out the sources subtree and every reserved note, as well as the declared log and schema notes.
  - `pub fn log_template(today: NaiveDate) -> String` gives this text:

```markdown
# Wiki log

## 2026-12-03

* **Creation**: Set up the wiki.
```

- [ ] Step 1: Write the failing tests:
  - `wiki_declaration.rs`: `defaults_put_the_sources_inside_the_wiki`, `validate_allows_sources_inside_the_wiki`, `validate_refuses_the_wiki_inside_the_sources`. Change `:217` to the four new names.
  - `wiki_init.rs`: `init_creates_the_sources_folder_inside_the_wiki`, `init_log_has_a_dated_heading`. If the test needs a fixed day, add `wiki_init_on(today)` in the style of `wiki_stamp_on`.
  - The implicit tests: `a_source_inside_the_wiki_is_not_a_wiki_page` and `index_and_log_are_not_wiki_pages`. A source under `/wiki/sources` gets `kind = free` and no frontmatter card.
- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core wiki_`. Expected: the new tests fail.
- [ ] Step 3: Implement. Update the default folder in the preferences texts and tests of both apps.
- [ ] Step 4: Run the core, tui and gui suites. Expected: PASS except the rule tests that Task 4 rewrites. List them.
- [ ] Step 5: Suggested message: `feat(wiki): sources live inside the wiki folder`.

### Task 4: The wiki check rules on OKF pages

Files:
- Modify: `core/src/wiki.rs` (`WikiRule`, `as_str`, `severity`)
- Modify: `core/src/vault_wiki.rs` (`wiki_check`, `check_links`, `check_page`, the source loop)
- Modify: `core/src/note/content_extractor.rs` (a wikilink lister, as the `wikilink_in_wiki` rule below says)
- Test: `core/src/tests/wiki_check.rs` (rewrite the `page` helper and every test that builds a page)

Interfaces:
- Consumes: Task 1 (`node`, `has_key`) and Task 2 (`read_generated`, `read_sources`, `resolve_resource`, `has_uri_scheme`, `is_stale`, `is_reserved_note`).
- Produces new `WikiRule` values, in this order after `MissingGroupPage`:
  - `LongDescription` (`long_description`), renamed from `LongSummary`.
  - `InvalidProperty` (`invalid_property`), a problem.
  - `WikilinkInWiki` (`wikilink_in_wiki`), info.
  - `SourcesOutsideWiki` (`sources_outside_wiki`), info.
  - `LogName` (`log_name`), a problem.
  - `StaleIndex` (`stale_index`), a problem. Task 6 adds it.

The rules for a wiki page:
- Required properties. If `has_key` is true, the key counts as present. A plain page needs every declared name. A group page and a parent page skip `sources`. A group page with no `description` gets `missing_group_page` as today. Every page needs a non-empty `type`, whatever the declaration lists (design decision 34). An absent `type` is `missing_property`, and an empty `type` is `invalid_property`.
- `generated`. When present, `read_generated` must succeed, `by` must be non-empty and `at` must parse. Each failure is one `invalid_property` finding that names the problem, for example `generated.at "soon" is not a date or a time with an offset, such as 2026-12-03T10:00:00Z.`
- `sources`. When present, `read_sources` must succeed, or one `missing_source` finding says that `sources` must be a list of entries with a `resource`. Each entry with no `resource` is a `missing_source` finding. An entry with a URI scheme is skipped. Every other entry resolves with `resolve_resource`. When no note exists there, it is a `missing_source` finding that quotes the `resource`. A resolved source is checked for staleness against `generated.at`. Two entries that resolve to the same note give one check.
- `description` over 200 characters is `long_description`.
- `wikilink_in_wiki`: one finding for each distinct `[[...]]` link in the body of a wiki page. Message: `The link "[[x]]" is a wikilink. Other OKF tools cannot follow it. Write it as a Markdown link with a relative path.` Read the wikilinks from the same link walk that `check_links` uses. `NoteLink` can have no way to tell a wikilink from a Markdown link. In that case, add a `pub(crate)` lister in `content_extractor.rs`. It returns the raw target of each wikilink that the walker finds.
- The orphan, unresolved and ambiguous link rules stay. They already read Markdown links (ADR 0051).

The declaration rules, run once per check:
- `sources_outside_wiki`: the sources folder is not inside the wiki folder. The path of the finding is the sources folder.
- `log_name`: the log note has another name than `log`. The path is the log note. Message: `OKF reserves the name log.md for the log. Rename the log note to log.md and change "log" in .kimun/wiki.toml.`

The old `has_non_scalar_items(PROP_SOURCES)` finding goes. A wikilink item in `sources` is now a list item that is not a map, and it gives `missing_source`.

- [ ] Step 1: Rewrite the `page` helper in `wiki_check.rs` as `page(sources: &str, at: &str, body: &str)`. It writes `type: Concept`, `description: A page.`, a `generated: { by: "test/1", at: "<at>" }` line and a `sources:` block from `sources` (for example `"  - resource: ../sources/a.md\n"`, or `" []"`). Change the existing tests to Markdown links (`[b](b.md)`). Then write the failing tests:
  - `missing_type_is_reported_even_when_not_declared` and `empty_type_is_an_invalid_property`.
  - `generated_without_by_is_an_invalid_property` and `generated_at_that_does_not_parse_is_an_invalid_property`.
  - `generated_as_a_map_counts_as_present` (no `missing_property` for `generated`).
  - `source_resource_that_names_no_note_is_reported`, `source_entry_without_resource_is_reported`, `wikilink_source_item_is_reported`.
  - `url_source_is_not_a_finding`.
  - `stale_page_is_reported_when_a_cited_source_is_newer` and `same_day_is_not_stale`, rewritten on `generated.at` and `resource`.
  - `group_page_needs_type_description_and_generated`.
  - `long_description_is_reported`.
  - `wikilink_in_a_wiki_page_is_info` and `markdown_link_in_a_wiki_page_is_not_reported`.
  - `sources_outside_the_wiki_is_info` and `log_with_another_name_is_reported`.
  - `index_and_log_files_are_not_pages`: a `/wiki/index.md` and a `/wiki/bees/log.md` with no frontmatter give no `missing_property` and no `orphan`.
  - `a_source_inside_the_wiki_is_not_a_page`: `/wiki/sources/a.md` gives no page finding and no `missing_group_page` for `/wiki/sources`.
  - `rule_names_match_serde` stays and covers the new values.
- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core wiki_check`. Expected: the new tests fail.
- [ ] Step 3: Implement.
- [ ] Step 4: Run the core suite. Expected: PASS except the regroup tests (Task 7).
- [ ] Step 5: Suggested message: `feat(wiki): check OKF pages`.

### Task 5: Catalogue, cards and the description field everywhere it is read

Files:
- Modify: `core/src/wiki.rs` (`CatalogueEntry::summary` and `CatalogueGroup::summary` become `description`, `CATALOGUE_SUMMARY_CHARS` becomes `CATALOGUE_DESCRIPTION_CHARS`)
- Modify: `core/src/vault_wiki.rs` (`wiki_catalogue`, `catalogue_overview`, `title_and_properties` uses `page_title`)
- Modify: `core/src/card.rs:194-220` (`from_frontmatter` reads `description`)
- Modify: `tui/src/agent/tools/runner.rs:193-208` (`card_summary` reads `description`)
- Modify: `tui/src/agent/catalogue.rs`, `tui/src/agent/context.rs`, `tui/src/ask/vault_context.rs` (rename the in-process `summary` fields to `description`)
- Modify: `tui/src/ask/server_request.rs` (map `description` to the DTO `summary`, see plan decision 8)
- Modify: `tui/src/cli/commands/wiki.rs` (`SUMMARY_WIDTH`, help text, output), `tui/src/cli/commands/mcp/mod.rs:439` (tool description), `tui/src/logic/query/find.rs` tests
- Test: `core/src/tests/wiki_catalogue.rs`, `core/src/card.rs` tests, and the tui tests that the rename touches (see the list below)

Interfaces:
- Consumes: `page_title`, `is_reserved_note` (Task 2), `wiki_pages` (Task 3).
- Produces: `CatalogueEntry { path, group, title, description: Option<String>, page_type: Option<String> }` and `CatalogueGroup { folder, group_page, description: Option<String>, pages, sample_titles }`. The JSON of `kimun wiki catalogue --format json` and the MCP output name the key `description`.

The tui tests that build frontmatter with `summary:` or assert the field: `tui/src/ask/vault_context.rs:384,396`, `tui/src/cli/commands/mcp/mod.rs:2072-2088`, `tui/src/logic/query/find.rs:478,484`, `tui/src/agent/catalogue.rs:211,264`, `tui/src/agent/context.rs:496-544`, `tui/src/ask/server_request.rs` (the DTO keeps `summary`), `tui/src/cli/commands/wiki.rs:417-556`, `tui/src/agent/tools/runner.rs:1447`.

- [ ] Step 1: Write the failing tests:
  - `wiki_catalogue.rs`: `catalogue_reads_description`, `catalogue_title_is_the_title_property_or_the_file_name`, `catalogue_skips_sources_index_and_log`.
  - `card.rs`: `wiki_card_reads_description`. A `summary` key no longer makes a card.
  - `runner.rs`: `card_summary_reads_a_wiki_description`.
- [ ] Step 2: Run them. Expected: FAIL.
- [ ] Step 3: Implement and rename. Change the tests in the list above from `summary:` to `description:`.
- [ ] Step 4: Run the core, tui and gui suites. Expected: PASS except the regroup tests.
- [ ] Step 5: Suggested message: `feat(wiki): description replaces summary`.

### Task 6: The index writer and the stale_index rule

Files:
- Create: `core/src/vault_wiki_index.rs` (declare it in `core/src/lib.rs`)
- Modify: `core/src/wiki.rs` (`WikiIndexReport`, `WikiRule::StaleIndex`)
- Modify: `core/src/vault_wiki.rs` (`wiki_check` runs the stale rule, `wiki_init` writes the first index, `wiki_stamp` refreshes the index)
- Test: create `core/src/tests/wiki_index.rs` (register it in `core/src/tests/mod.rs`)

Interfaces:
- Consumes: Tasks 2, 3 and 5 (`page_title`, `okf_link_path`, `okf_folder_link`, `wiki_pages`, `group_page_path`).
- Produces:
  - `pub struct WikiIndexReport { pub written: Vec<VaultPath>, pub removed: Vec<VaultPath>, pub unchanged: usize }` (serde `Serialize`).
  - `pub async fn wiki_index(&self) -> Result<WikiIndexReport, VaultError>`: writes every index file whose text changes and deletes each `index.md` in a folder under the wiki folder that holds no page. Without a declaration it gives `WikiNotDeclared`.
  - `pub async fn wiki_refresh_index(&self, touched: &[VaultPath]) -> Result<(), VaultError>`: a filter in front of `wiki_index`. It needs two things before it runs `wiki_index`. The vault has a valid declaration. A path in `touched` lies inside the wiki folder and outside the sources folder. A deleted or moved note counts by its path.
  - `pub(crate) async fn planned_index_files(&self, d: &WikiDeclaration) -> Result<BTreeMap<VaultPath, String>, VaultError>`: the index path and text for each folder. The writer and the stale rule both use it.

The text of one index file:
- The root index (in the wiki folder) starts with this block, where the title is the wiki folder's name: `---\nokf_version: "0.3"\ntitle: "wiki"\n---\n\n`. No other index file has frontmatter.
- `# Pages`: one line per page directly in the folder, sorted by title (case-insensitive, then by path): `* [Title](page.md) - description`. With no description the line ends after `)`. A group page is not listed in its own folder.
- `# Topics`: one line per direct subfolder that holds a page at any depth, sorted the same way: `* [Label](topic/) - description`. The label is the title of the folder's group page, else the folder name. The description is the group page's `description`, else nothing.
- A section with no lines is left out. One empty line separates the sections. The text ends with one `\n`.
- The sources folder and its subfolders get no index file, and their notes are never listed.

Writing goes through `create_note` and `save_note` on the non-automated vault, so no backup is made of a generated file. A run compares each planned text with the file on disk and writes only changed files.

If the vault has a declaration, `wiki_check` runs the `stale_index` rule. It gives one finding for each of these files:

- An index file whose text differs from the plan.
- A missing index file.
- An `index.md` in a folder with no pages.

Message: `The index does not match the pages. Run kimun wiki index to rewrite it.`

- [ ] Step 1: Write the failing tests in `wiki_index.rs`:
  - `root_index_has_the_okf_frontmatter_and_sorted_pages`: three pages, two with a description. Assert the exact text.
  - `group_folder_lists_its_pages_and_the_root_lists_the_topic`: `/wiki/bees/bees.md` (title `Bees`, description `All about bees.`) and `/wiki/bees/queen.md`. The root has `# Topics` with `* [Bees](bees/) - All about bees.` The bees index lists `queen.md` and not `bees.md`.
  - `folder_with_no_group_page_has_a_topic_line_with_no_description`.
  - `sources_get_no_index_and_are_not_listed`.
  - `second_run_writes_nothing`: `written` is empty and `unchanged` counts every file.
  - `index_in_a_folder_with_no_pages_is_removed`.
  - `refresh_ignores_a_path_outside_the_wiki` and `refresh_ignores_a_source`.
  - `stale_index_is_reported_after_a_hand_edit` and `fresh_index_gives_no_finding`.
  - `init_writes_the_root_index`.
- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core wiki_index`. Expected: fail to compile.
- [ ] Step 3: Implement.
- [ ] Step 4: Run the core suite. Expected: PASS except the regroup tests. Some existing `wiki_check` tests count findings and never write an index. They now see `stale_index`. Call `wiki_index` in their setup, or filter by rule, and list each test you change.
- [ ] Step 5: Suggested message: `feat(wiki): generate OKF index files`.

### Task 7: Moves keep sources, and the regroup writes OKF pages

Files:
- Modify: `core/src/note_rename.rs` (or the `NoteVault::rename_note` path that already rewrites a moved note's own relative links)
- Modify: `core/src/vault_regroup.rs` (`RegroupFolder::summary` and `RegroupParent::summary` become `description`, `set_group_properties`, `write_group_page`, `regroup` takes an actor, the folder checks, the index refresh)
- Modify: `core/src/vault_actions.rs` (the `Regroup` arm passes the actor, see Task 8)
- Test: `core/src/tests/wiki_regroup.rs`, `core/src/tests/vault_actions.rs`, a new test in the rename tests

Interfaces:
- Consumes: Tasks 1, 2 and 6 (`set_node`, `read_sources`, `sources_node`, `generated_node`, `has_uri_scheme`, `resolve_resource`, `okf_link_path`, `wiki_index`).
- Produces:
  - `pub async fn regroup(&self, plan: &RegroupPlan, actor: &str) -> Result<(), VaultError>`. `regroup_preview` keeps its signature.
  - After a note moves, core rewrites each `sources` entry with a relative `resource`. A relative `resource` has no URI scheme and no leading `/`. The new text resolves to the same note from the new folder. Other entry keys and the order stay. A note whose `sources` is not a list of maps is left alone. The rewrite is part of the same save as the body link rewrite, so one backup covers both.

The group page that a regroup writes:
- `type: Topic`. An existing `type` stays as it is.
- `description` (from the plan) and `generated` (`generated_node(actor, now)`).
- One list item per page it does not link yet: `* [Title](page.md)`, built with `page_title` and `okf_link_path`. No wikilinks.
- A blank description is still refused, and the error names `description`.

The regroup also refuses a plan folder that is the sources folder, inside it, or named `index` or `log`. After the last move it runs `wiki_index` before it removes the empty folders, so a generated `index.md` does not keep an emptied folder alive.

- [ ] Step 1: Write the failing tests:
  - Rename tests: `move_rewrites_the_relative_resources_of_the_moved_note`. A page `/wiki/a.md` with `resource: sources/x.md` and `resource: https://e.com` moves to `/wiki/bees/a.md`. The first becomes `../sources/x.md`, and the URL stays.
  - `wiki_regroup.rs`: `regroup_keeps_the_sources_of_a_moved_page` (after the regroup, `wiki_check` has no `missing_source`), `group_page_gets_type_description_and_generated`, `group_page_links_pages_with_markdown_links`, `regroup_refuses_the_sources_folder`, `split_removes_the_index_of_an_emptied_folder`, `regroup_rewrites_the_index`. Change the existing tests from `summary`/`updated` to `description`/`generated`.
- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core regroup rename`. Expected: the new tests fail.
- [ ] Step 3: Implement.
- [ ] Step 4: Run the core suite. Expected: PASS, with no test still listed as failing from earlier tasks.
- [ ] Step 5: Suggested message: `feat(wiki): moves keep OKF sources, regroup writes OKF pages`.

### Task 8: Core actions that stamp, cite and log

Files:
- Modify: `core/src/vault_actions.rs` (`VaultAction::CiteSource`, `VaultAction::AddLogEntry`, `apply_action` takes an actor, stamps `generated` and refreshes the index)
- Modify: `core/src/vault_wiki.rs` (`wiki_cite_source`, `wiki_add_log_entry`, `set_generated`)
- Test: `core/src/tests/vault_actions.rs`, create `core/src/tests/wiki_actions.rs`

Interfaces:
- Consumes: Tasks 1, 2, 6 and 7.
- Produces:
  - `VaultAction::CiteSource { page: VaultPath, source: VaultPath }` and `VaultAction::AddLogEntry { text: String }`.
  - `pub async fn apply_action(&self, action: &VaultAction, actor: &str) -> Result<(), VaultError>`.
  - `pub async fn wiki_cite_source(&self, page: &VaultPath, source: &VaultPath) -> Result<(), VaultError>`: it refuses a source outside the sources folder and a page that is not a wiki page. The error names the rule. An entry that already resolves to the source leaves the note unwritten. Otherwise it appends `{ resource: okf_link_path(source, page), id: source_id(source) }`. If another entry has that `id`, it adds `-2`, `-3` and so on to the new `id`.
  - `pub async fn wiki_add_log_entry(&self, text: &str) -> Result<(), VaultError>` and a `pub(crate)` `_on(today)` variant. It inserts `* <text>` as the first bullet under `## <today>`. If that heading is missing, it inserts the heading and the bullet above the first `## ` heading. If the log has no `## ` heading, it adds them at the end. A missing log note is created from `log_template`. The text is one line. A newline in `text` becomes a space.
  - `pub(crate) async fn set_generated(&self, page: &VaultPath, by: &str, at: DateTime<Utc>) -> Result<(), VaultError>`: sets `generated` with `set_node`. A TOML block is left alone with a `log::warn!`.

After a successful action, `apply_action` does two more things:
- It calls `set_generated(page, actor, Utc::now())` after these actions on a wiki page: `CreateNote`, `AppendNote`, `SetProperty`, `RemoveProperty`, `AddToList`, `ReviseNote` and `CiteSource`. A wiki page is a note for which `is_wiki_page` is true, so not a source, an index or the log.
- It calls `wiki_refresh_index` with the touched paths. A refresh error is logged with `log::warn!` and does not fail the action, because `wiki check` reports the stale index.

`AddLogEntry` stamps nothing. `StampSources` refreshes the index through `wiki_stamp`. `Regroup` passes `actor` to `regroup`.

- [ ] Step 1: Write the failing tests in `wiki_actions.rs`:
  - `cite_source_adds_a_relative_resource_and_an_id`: page `/wiki/bees/a.md`, source `/wiki/sources/2026-12-03-x.md`. The entry is `resource: "../sources/2026-12-03-x.md"`, `id: "2026-12-03-x"`.
  - `cite_source_twice_writes_once`, `cite_source_refuses_a_note_outside_the_sources`, `cite_source_makes_a_taken_id_unique`.
  - `log_entry_goes_under_today_at_the_top`: a log with `## 2026-12-02` gets a new `## 2026-12-03` heading above it.
  - `log_entry_joins_an_existing_heading`: the new bullet is the first under `## 2026-12-03`.
  - `action_on_a_wiki_page_stamps_generated` (the actor is in `generated.by`), `action_on_a_plain_note_stamps_nothing`, `action_on_a_wiki_page_refreshes_the_index`.
  - In `vault_actions.rs`, pass an actor in every existing call.
- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core wiki_actions vault_actions`. Expected: fail to compile.
- [ ] Step 3: Implement. Fix the tui callers of `apply_action` and `regroup` with a placeholder actor `kimun` only to compile. Task 9 threads the real one.
- [ ] Step 4: Run the core and tui suites. Expected: PASS.
- [ ] Step 5: Suggested message: `feat(wiki): actions that stamp generated, cite sources and add log entries`.

### Task 9: Ask proposes OKF edits

Files:
- Modify: `tui/src/agent/proposal.rs` (kinds `cite_source` and `add_log_entry`, the order rule, the sources-folder filter)
- Modify: `tui/src/agent/tools/specs.rs` (the `propose_action` schema and text, the regroup `summary` key becomes `description`, the `wiki_catalogue` text)
- Modify: `tui/src/agent/prompt.rs` and `tui/src/agent/prompt_snapshots/*.txt` (the ingest, lint and declaration text)
- Modify: `tui/src/agent/context.rs:264-268,432,447` (folder roles and the source line)
- Modify: `tui/src/ask/actions.rs` (proposal to `VaultAction`, card labels), `tui/src/ask/agent_output.rs`, `tui/src/ask/jobs.rs` and `tui/src/ask/session.rs` (thread the actor)
- Test: the tests in those files

Interfaces:
- Consumes: Task 8 (`VaultAction::CiteSource`, `VaultAction::AddLogEntry`, `apply_action(action, actor)`).
- Produces:
  - `Proposal::CiteSource { path, source }` (wire kind `cite_source`, fields `path` and `source`) and `Proposal::AddLogEntry { text }` (wire kind `add_log_entry`).
  - The action group of a turn carries `generated_by: String`. The agent engine sets `kimun/<model>`, and the server engine sets `kimun/server`. `spawn_run_actions(vault, turn_id, items, generated_by, tx)` passes it to `apply_action`.
  - Card labels: `Cite <source> on <page>` and `Add to the log: <text>`.

The prompt text must say, in the existing plain style:
- A wiki page has `type`, `title`, `description` and `tags` in its frontmatter. Write `description` as one sentence.
- Never write `generated` or `sources`. Kimün sets `generated`. Use `cite_source` to cite a source. Then cite it in the text with the footnote `[^<id>]`. The `<id>` is the source note's file name without the extension. The context line for a source gives the id.
- Link wiki pages with Markdown links and paths relative to the page, for example `[forgetting curve](forgetting-curve.md)`. Never write `[[wikilinks]]` in a wiki page. `REVISE_RULE` changes the same way for wiki pages and keeps `[[name]]` for a plain vault.
- Add one log entry with `add_log_entry` for each piece of work. Never append to the log note.
- Kimün writes the `index.md` files. Never create or edit one. This replaces the sentence "The wiki has no index note".
- Lint: `long_summary` becomes `long_description`. "Never set updated to clear stale_page" becomes "Never write generated to clear stale_page".
- `context.rs:264-268`: say that a note under the sources folder is a source. Every other note under the wiki folder is a wiki page, except `index.md` and `log.md`. Check the sources folder first, as `tui/src/ask/role.rs:36-43` does.

- [ ] Step 1: Write the failing tests:
  - `proposal.rs`: `cite_source_parses_and_runs_after_the_create_of_its_page`, `filter_drops_a_cite_source_whose_page_is_in_the_sources`.
  - `actions.rs`: `cite_source_becomes_a_vault_action_with_a_label`, `add_log_entry_becomes_a_vault_action_with_a_label`.
  - `jobs.rs`: `run_actions_stamps_generated_with_the_model`. A `create_note` of a wiki page with model `test-model` gives `generated.by = "kimun/test-model"`.
  - Update the prompt snapshot tests to the new text. Read the new snapshots in full, and keep only the intended changes.
- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun-notes agent ask`. Expected: the new tests fail.
- [ ] Step 3: Implement.
- [ ] Step 4: Run the tui and gui suites. Expected: PASS.
- [ ] Step 5: Suggested message: `feat(ask): propose OKF wiki edits`.

### Task 10: `kimun wiki index`, `wiki_index` and the MCP write hook

Files:
- Modify: `tui/src/cli/commands/wiki.rs` (`WikiSubcommand::Index`, its text renderer `index_text`, `--format json`)
- Modify: `tui/src/cli/commands/mcp/mod.rs` (the `wiki_index` tool beside `wiki_stamp`, the hook, the `wiki_init` defaults text at `:84-87` and `:406`)
- Modify: `tui/src/cli/commands/mcp/info.rs` (no change of keys, only tests that assert the defaults)
- Test: `tui/tests/mcp_smoke.rs:108-127` (add `wiki_index`, fix the header count), `tui/tests/wiki_commands_test.rs`, `tui/src/cli/commands/mcp/mod.rs:3148-3181`, `info.rs:149,153`

Interfaces:
- Consumes: `wiki_index`, `wiki_refresh_index` (Task 6).
- Produces:
  - `kimun wiki index [--format json]` prints the written and removed files, or `The index files are up to date.`
  - MCP tool `wiki_index` with the description `Rewrite the index.md files of the wiki from its pages. Needs a wiki declaration.`
  - One helper in the MCP server, `async fn after_write(&self, paths: &[VaultPath])`, that calls `wiki_refresh_index` and logs an error with `log::warn!`. The handlers call it after each successful write: `create_note`, `append_note`, `overwrite_note`, `replace_in_note` (not the preview), `delete_note`, `rename_note` and `move_note` (both paths), `set_property`, `remove_property`, `quick_note` and `journal`.

- [ ] Step 1: Write the failing tests:
  - `wiki_commands_test.rs`: `wiki_index_writes_and_then_reports_up_to_date`.
  - `mcp/mod.rs`: `wiki_index_tool_writes_the_index`, `create_note_in_the_wiki_refreshes_the_index`, `create_note_outside_the_wiki_writes_no_index`.
  - `mcp_smoke.rs`: the expected tool list has `wiki_index`.
- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun-notes wiki mcp`. Expected: the new tests fail.
- [ ] Step 3: Implement.
- [ ] Step 4: Run the tui suite. Expected: PASS.
- [ ] Step 5: Suggested message: `feat(wiki): the wiki index command and MCP tool`.

### Task 11: The texts that teach the format, and the records

Files:
- Modify: `core/src/wiki.rs` (`schema_template`, `known_property`, `page_format_parts`)
- Modify: `skills/kimun-wiki/SKILL.md` and its copy `tui/src/cli/commands/skill/kimun-wiki.md`
- Modify: `skills/kimun-cli/SKILL.md` and its copy `tui/src/cli/commands/skill/kimun-cli.md` (`kimun wiki index`, the default folders)
- Modify: `tui/src/cli/commands/mcp/guidance.md` only where it names a wiki field. Today it names none, so make sure that this is still true and leave it.
- Modify: `docs/content/using-kimun/wiki.md`, `docs/content/using-kimun/ai-mcp-server.md:52`, `docs/content/using-kimun/ai.md:20`, `docs/content/using-kimun/cli.md:101-110`, `README.md:132`, `CONTEXT.md:564,571,575,689`
- Modify: `design/adr/0068-a-wiki-is-declared-in-the-vault-as-strict-toml-and-a-visible-schema-note.md` (amendment), `design/specs/2026-12-01-wiki-query-design.md` (amendment)
- Test: `core/src/tests/wiki_init.rs` (the schema note text)

The schema note teaches an agent with no Kimün code to write a valid page (design constraint 3). It fills in the declared folders and has these sections:

- The bundle and its layers.
- The page format, with the full example of design decision 5. The example page sits in the wiki folder, and its `resource` is relative to it.
- The meaning of each key, with `type` values such as `Concept`, `Person`, `Project` and `Topic`.
- `generated`, which the agent writes each time it creates or changes a page. `by` is `<producer>/<version>` or `human:<id>`. `at` is an ISO 8601 time with an offset.
- `sources` entries and the footnote citation.
- Markdown links with relative paths, and no wikilinks.
- Folders and group pages.
- The log: `## YYYY-MM-DD` headings, newest first, one `*` bullet per entry. If today's heading is missing, the agent adds it at the top.
- `index.md`, which Kimün writes (`kimun wiki index` or the `wiki_index` tool).
- The ingest, answer and lint steps.

A custom required property still gets the `<name>: <value>` example line.

The skill teaches the same rules for an agent that uses the MCP tools. An MCP agent has no `cite_source` or `add_log_entry` tool. So the skill tells it to write the `sources` block and the `generated` line in the frontmatter itself. It adds a log entry with `replace_in_note` under today's heading.

The ADR 0068 amendment is a section `## Amendment, 2026-12-03: OKF as the wiki format`. It points to the design and to this plan, and it records these changes:

- The default layout, `/wiki` and `/wiki/sources`.
- The required properties.
- The `sources` entries and the `generated` stamp. They replace the `sources` and `updated` of decision 6.
- The index files. They replace "No `index.md` exists" in decision 10.
- The log format, which replaces decision 11.
- The new rules, and `wiki index` and `wiki_index` added to decision 14.
- Plan decisions 1 and 2. The query design amendment records the `description` field, the `long_description` rule, and that a group or parent page needs `type`, `description` and `generated`.

- [ ] Step 1: Write the failing test in `wiki_init.rs`: `schema_note_teaches_the_okf_page`. The schema note text contains `type:`, `description:`, `generated:`, `resource:`, `## YYYY-MM-DD` and `index.md`, and contains no `[[` and no `updated`.
- [ ] Step 2: Run it. Expected: FAIL.
- [ ] Step 3: Rewrite the template, the skill (both copies), the docs, `CONTEXT.md`, `README.md` and the two amendments.
- [ ] Step 4: Run `python3 .github/scripts/check-agent-guidance.py` and the core and tui suites. Expected: PASS. Run `grep -rn 'summary\|updated\|\[\[' skills/kimun-wiki docs/content/using-kimun/wiki.md` and read each hit. Expected: no hit that teaches the old format.
- [ ] Step 5: Suggested message: `docs(wiki): teach the OKF format`.

### Task 12: Whole-branch gates and the hand check

- [ ] Step 1: Run every gate in Global constraints. Report each result and the test counts of each crate.
- [ ] Step 2: Run `grep -rn 'PROP_SUMMARY\|PROP_UPDATED\|long_summary' core tui gui skills docs`. Expected: no hit.
- [ ] Step 3: Write the hand check for the owner in the final report:
  - `kimun wiki init` in an empty vault, then `kimun wiki check`. Expected: no finding.
  - Clip a page, ingest it with Ask, and accept the cards. The page has `generated.by = kimun/<model>`, a `sources` entry, a footnote, and a log entry under today's heading. `index.md` lists the page.
  - Open the wiki folder in another Markdown tool and follow the links of `index.md`.
  - Edit a page's description in the TUI properties dialog. `generated` and `sources` stay. `kimun wiki check` reports `stale_index`, and `kimun wiki index` fixes it.
