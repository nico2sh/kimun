# Questions against the wiki: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A model answers from the wiki catalogue first. Catalogue groups and group pages keep the catalogue useful past 200 pages. A regroup moves pages into subfolders after one approval by the user.

**Architecture:** Core owns the catalogue, the groups, the new check rules and the regroup. The command line and the MCP server format the core results. The Kimün server gets the catalogue from the app in the vault context and serves it through a read tool. It also accepts a `regroup` proposal. The shared Ask layer in `tui/src/ask/` converts the proposal, and both frontends draw the card.

**Tech Stack:** Rust workspace: `kimun_core`, `kimun-notes` (terminal app, CLI, MCP and the shared Ask layer), `kimun-gui` (GPUI), `kimun_server`.

**Spec:** `design/specs/2026-12-01-wiki-query-design.md`. Read it before each task. Decision numbers below refer to it.

## Global Constraints

- Catalogue cap: 200 entries (`CATALOGUE_CAP`).
- Summary cut in the catalogue: 200 characters, on a character boundary (`CATALOGUE_SUMMARY_CHARS`).
- A cut list says `<shown> of <total> pages shown`.
- Overview sample titles for a group with no group page: 5 (this plan settles the open item).
- Catalogue entries in the vault context: at most 1,000, summaries already cut (this plan settles the open item).
- Folders never nest under the wiki folder. A group folder is a direct child of the wiki folder.
- A group page has the name of its folder and lives in it: `/wiki/x/x.md`.
- A group page needs `summary` and `updated` only.
- The new check rules are info findings: `catalogue_too_large`, `long_summary`, `missing_group_page`.
- All filesystem work goes through core (`CLAUDE.md`). Vault paths are `VaultPath`. Never write `.md` or `/` by hand.
- Ask keeps its first semantic search and its `[n]` citations. No prompt rule tells the Ask model to read the catalogue first.
- The proposal fixture `server/src/proposal_fixture.json` holds every kind, and the TUI test reads the same file.
- All seven CI gates pass (`cargo fmt --all -- --check`, the module boundary grep, `python3 .github/scripts/check-host-fs.py`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --profile bench --workspace --all-targets`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, `cargo test --workspace`), plus `python3 .github/scripts/check-agent-guidance.py`.
- The user commits. A task ends with green gates and a report, never with a commit.

## Review Focus

1. A group with more than 200 pages: the model sees 200 entries, so its regroup map leaves pages out. The pages that the map leaves out stay where they are, and the regroup still succeeds. Test in Task 4.
2. A regroup that fails halfway, for example a page that another program removed: the moves that ran stay, the card shows the failure, and a second regroup with the same map skips the pages already in place. Test in Task 4.
3. A first regroup of a flat wiki makes group pages that no page links to. The orphan rule must not report them. Test in Task 2.
4. A summary with multi-byte characters at the 200-character cut must not panic. Test in Task 1.
5. A catalogue tool result over the 12,000-character tool cap: the tool pages it with `offset` and never cuts an entry in half. Test in Task 6.

---

### Task 1: Catalogue groups and cuts in core

**Files:**
- Modify: `core/src/wiki.rs` (types near `CatalogueEntry`, line 138)
- Modify: `core/src/vault_wiki.rs:255-281` (`wiki_catalogue`)
- Modify: `core/src/lib.rs` (re-exports)
- Test: `core/src/tests/wiki_catalogue.rs`

**Interfaces:**
- Produces:
  - `pub const CATALOGUE_CAP: usize = 200;` and `pub const CATALOGUE_SUMMARY_CHARS: usize = 200;` and `pub const OVERVIEW_SAMPLE_TITLES: usize = 5;` in `core/src/wiki.rs`, re-exported from the crate root.
  - `CatalogueEntry` gains `pub group: VaultPath`: the folder of its catalogue group. The wiki folder stands for the top group.
  - `pub struct CatalogueGroup { pub folder: VaultPath, pub group_page: Option<VaultPath>, pub summary: Option<String>, pub pages: usize, pub sample_titles: Vec<String> }`. `pages` does not count the group page. If `summary` is `Some`, `sample_titles` is empty.
  - `pub enum CatalogueView { Pages(Catalogue), Overview { groups: Vec<CatalogueGroup>, total: usize } }`, `serde::Serialize` with `#[serde(tag = "view", rename_all = "snake_case")]`.
  - `pub async fn wiki_catalogue(&self, group: Option<&VaultPath>, limit: usize) -> Result<CatalogueView, VaultError>` replaces the old signature.
  - `pub(crate) fn group_page_of(wiki: &VaultPath, page: &VaultPath) -> bool` in `core/src/vault_wiki.rs`. It is true for a page at `<wiki>/<f>/<f>`, where `f` is a direct child folder. It compares with `is_like`.
  - `pub(crate) fn group_folder_of(wiki: &VaultPath, page: &VaultPath) -> VaultPath`: the direct child folder of `wiki` that holds `page`, or `wiki` for a page at the top.

- [ ] **Step 1: Write the failing tests** in `core/src/tests/wiki_catalogue.rs`. Update the existing calls to `wiki_catalogue(None, 10)` and match `CatalogueView::Pages`. Add:

```rust
#[tokio::test]
async fn a_wiki_under_the_cap_gives_one_flat_list() {
    // 3 pages at the top, limit 10.
    // CatalogueView::Pages, total 3, every entry has group == /wiki
}

#[tokio::test]
async fn a_wiki_over_the_cap_gives_an_overview() {
    // /wiki/a.md, /wiki/b.md at the top. /wiki/bees/bees.md (summary "All about bees"),
    // /wiki/bees/hive.md, /wiki/bees/queen.md. limit 3.
    // CatalogueView::Overview, total 5 (the group page counts as a page here)
    // groups[0] = CatalogueGroup { folder: /wiki, group_page: None, summary: None, pages: 2,
    //                              sample_titles: ["A", "B"] }
    // groups[1] = CatalogueGroup { folder: /wiki/bees, group_page: Some(/wiki/bees/bees),
    //                              summary: Some("All about bees"), pages: 2, sample_titles: [] }
}

#[tokio::test]
async fn a_group_call_lists_its_pages_without_the_group_page() {
    // same vault, wiki_catalogue(Some(/wiki/bees), 10)
    // Pages, paths [/wiki/bees/hive, /wiki/bees/queen], total 2
}

#[tokio::test]
async fn a_group_over_the_limit_keeps_the_first_entries_and_the_total() {
    // wiki_catalogue(Some(/wiki/bees), 1): one entry, total 2
}

#[tokio::test]
async fn a_long_summary_is_cut_at_200_characters() {
    // summary of 300 'a': entry summary has 200 chars and ends with "..."
}

#[tokio::test]
async fn a_cut_at_a_multi_byte_character_does_not_panic() {
    // summary of 300 '€': 200 chars, ends with "..."
}

#[tokio::test]
async fn a_nested_folder_belongs_to_its_top_level_group() {
    // /wiki/bees/old/x.md has group /wiki/bees
}
```

- [ ] **Step 2: Run the tests and make sure they fail**

Run: `cargo test -p kimun_core --lib wiki_catalogue`
Expected: compile errors for `CatalogueView` and the new arguments.

- [ ] **Step 3: Implement the types and `wiki_catalogue`.** Sort groups by folder path, with the top group first. A summary over the cap keeps 197 characters and adds `...`. The overview mode starts only with `group == None` and more pages than `limit`. The overview counts every page under a group folder, at any depth.

- [ ] **Step 4: Update the two callers so the crate builds.** `tui/src/cli/commands/mcp/mod.rs:504` and `tui/src/cli/commands/wiki.rs:79` call `wiki_catalogue(None, limit)` and match only `Pages` for now. Task 3 adds the overview output.

- [ ] **Step 5: Run the tests and make sure they pass**

Run: `cargo test -p kimun_core --lib wiki_catalogue && cargo build -p kimun-notes`
Expected: PASS, and the build succeeds.

- [ ] **Step 6: Run the gates and report.** Do not commit.

---

### Task 2: Check rules for groups

**Files:**
- Modify: `core/src/wiki.rs:186-235` (`WikiRule`, `as_str`, `severity`)
- Modify: `core/src/vault_wiki.rs:284-520` (`wiki_check`, `check_links`, `check_page`)
- Modify: `tui/src/ask/wiki_check.rs`. Touch it only for a `match` on `WikiRule` that stops compiling
- Test: `core/src/tests/wiki_check.rs`

**Interfaces:**
- Consumes: `group_page_of`, `group_folder_of`, `CATALOGUE_CAP`, `CATALOGUE_SUMMARY_CHARS` from Task 1.
- Produces: `WikiRule::CatalogueTooLarge`, `WikiRule::LongSummary`, `WikiRule::MissingGroupPage`, with names `catalogue_too_large`, `long_summary`, `missing_group_page`, all `Severity::Info`. They go after `Unstamped` in the enum, so the sort order of the old rules does not change.

- [ ] **Step 1: Write the failing tests** in `core/src/tests/wiki_check.rs`:

```rust
#[tokio::test]
async fn a_flat_wiki_over_the_cap_has_one_catalogue_too_large_finding() {
    // 201 pages at the top. One finding: rule CatalogueTooLarge, severity Info,
    // path = the wiki folder, message names 201 and 200.
}

#[tokio::test]
async fn a_large_group_has_a_catalogue_too_large_finding_on_its_folder() {
    // /wiki/bees/ with 201 pages plus bees.md. Finding path /wiki/bees.
}

#[tokio::test]
async fn a_summary_over_200_characters_is_long_summary() {
    // Info finding on the page. A summary of exactly 200 characters gives none.
}

#[tokio::test]
async fn a_subfolder_without_a_group_page_is_missing_group_page() {
    // /wiki/bees/hive.md only. Finding path /wiki/bees, Info.
}

#[tokio::test]
async fn a_group_page_without_summary_is_missing_group_page() {
    // /wiki/bees/bees.md with only `updated`. Finding path /wiki/bees/bees, Info.
    // No missing_property finding for it.
}

#[tokio::test]
async fn a_group_page_needs_no_sources() {
    // Required properties are the defaults. /wiki/bees/bees.md has summary and updated.
    // No missing_property finding.
}

#[tokio::test]
async fn a_group_page_is_never_an_orphan() {
    // /wiki/bees/bees.md links hive. Nothing links to bees.md. No orphan finding for it.
}

#[tokio::test]
async fn the_new_rules_do_not_count_as_problems() {
    // report.problems() == 0 for a vault with only the three new findings.
}
```

- [ ] **Step 2: Run the tests and make sure they fail**

Run: `cargo test -p kimun_core --lib wiki_check`
Expected: compile errors for the new `WikiRule` variants.

- [ ] **Step 3: Implement the rules.** In `check_page`, a group page checks only `summary` and `updated` among the required properties. A missing `summary` on a group page gives `MissingGroupPage`, not `MissingProperty`. In `check_links`, skip the orphan finding for a group page. In `wiki_check`, after the page loop, count pages for each group folder and add the `CatalogueTooLarge` and `MissingGroupPage` folder findings. The existing serde name test keeps `as_str` equal to the serde name.

- [ ] **Step 4: Run the tests and make sure they pass**

Run: `cargo test -p kimun_core --lib wiki_ && cargo build --workspace`
Expected: PASS. A `match` on `WikiRule` elsewhere in the workspace that stops compiling gets the three variants.

- [ ] **Step 5: Run the gates and report.** Do not commit.

---

### Task 3: Command line and MCP output for groups

**Files:**
- Modify: `tui/src/cli/commands/wiki.rs:18` (`SUMMARY_WIDTH`), `:35-41` (`Catalogue` arguments), `:78-91`, `:204-227` (`catalogue_text`)
- Modify: `tui/src/cli/commands/mcp/mod.rs:101-105` (`WikiCatalogueParams`), `:496-510`
- Test: the tests in `tui/src/cli/commands/wiki.rs` and `tui/src/cli/commands/mcp/mod.rs`

**Interfaces:**
- Consumes: `CatalogueView`, `CatalogueGroup`, `CATALOGUE_CAP`, `CATALOGUE_SUMMARY_CHARS` from Task 1.
- Produces: `pub(crate) fn catalogue_text(view: &CatalogueView) -> String`, and `WikiCatalogueParams { limit: Option<usize>, group: Option<String> }`.

- [ ] **Step 1: Write the failing tests** in `tui/src/cli/commands/wiki.rs`:

```rust
#[test]
fn a_cut_list_says_how_many_pages_it_shows() {
    // Pages, 2 entries, total 340
    // last line: "2 of 340 pages shown"
}

#[test]
fn the_overview_shows_the_summary_or_the_titles_of_each_group() {
    // groups as in Task 1, total 5
    assert_eq!(catalogue_text(&view),
        "group /wiki  2 pages  titles: A, B\n\
         group /wiki/bees  2 pages  All about bees\n\
         5 pages in 2 groups. List one group with the group argument.\n");
}
```

Change `one_line_truncates_a_long_summary_with_a_marker` and the multi-byte test so that they expect 200 characters. In `mcp/mod.rs`, add `wiki_catalogue_lists_one_group` (params `group: Some("wiki/bees")` gives only the two bee pages).

- [ ] **Step 2: Run the tests and make sure they fail**

Run: `cargo test -p kimun-notes --lib cli::commands`
Expected: FAIL on the new tests.

- [ ] **Step 3: Implement.** `SUMMARY_WIDTH` becomes `kimun_core::CATALOGUE_SUMMARY_CHARS`. The command gets `--group <FOLDER>`, parsed with the core path functions. JSON output serializes the `CatalogueView`. `--format paths` prints the group folders in the overview. The MCP description names the `group` argument and the overview.

- [ ] **Step 4: Run the tests and make sure they pass**

Run: `cargo test -p kimun-notes --lib cli::commands`
Expected: PASS.

- [ ] **Step 5: Run the gates and report.** Do not commit.

---

### Task 4: The regroup in core

**Files:**
- Create: `core/src/vault_regroup.rs` (the plan type, the preview and the run)
- Modify: `core/src/lib.rs` (module and re-exports)
- Modify: `core/src/note_rename.rs` (a dry run that lists the notes a rename changes)
- Modify: `core/src/vault_actions.rs:13-50` and `:76-176` (`VaultAction::Regroup`)
- Test: `core/src/tests/wiki_regroup.rs` (new, added to `core/src/tests/mod.rs`)

**Interfaces:**
- Consumes: `group_page_of`, `group_folder_of` from Task 1.
- Produces:
  - `pub struct RegroupFolder { pub folder: VaultPath, pub summary: String, pub pages: Vec<VaultPath> }`
  - `pub struct RegroupParent { pub group_page: VaultPath, pub summary: String }`. It is the old group page of a split.
  - `pub struct RegroupPlan { pub folders: Vec<RegroupFolder>, pub parent: Option<RegroupParent> }`
  - `pub struct RegroupPreview { pub pages: usize, pub folders: usize, pub outside_notes: usize, pub lines: Vec<String> }`. Each line reads `<page> to <folder>`.
  - `pub async fn regroup_preview(&self, plan: &RegroupPlan) -> Result<RegroupPreview, VaultError>`
  - `pub async fn regroup(&self, plan: &RegroupPlan) -> Result<(), VaultError>`
  - `VaultAction::Regroup(RegroupPlan)`
  - `pub(crate) async fn changed_notes(self, from: &VaultPath, to: &VaultPath) -> Result<Vec<VaultPath>, VaultError>` on `NoteRename`: the scout and prepare stages without the commit.

- [ ] **Step 1: Write the failing tests** in `core/src/tests/wiki_regroup.rs`:

```rust
#[tokio::test] async fn a_flat_wiki_moves_pages_and_gets_group_pages() {
    // /wiki/hive.md, /wiki/queen.md, /wiki/compost.md.
    // plan: bees = [hive, queen] "Bees and hives", garden = [compost] "The garden".
    // After: /wiki/bees/hive, /wiki/bees/queen, /wiki/garden/compost exist.
    // /wiki/bees/bees has summary "Bees and hives", updated today, and links [[hive]] and [[queen]].
}
#[tokio::test] async fn a_folder_without_a_summary_is_refused_before_any_move() {}
#[tokio::test] async fn a_nested_folder_is_refused() { /* folder /wiki/bees/old */ }
#[tokio::test] async fn a_page_outside_the_wiki_is_refused() {}
#[tokio::test] async fn a_folder_in_the_sources_folder_is_refused() {}
#[tokio::test] async fn links_to_a_moved_page_keep_working() {
    // /notes/day.md links [[/wiki/hive]]. After the regroup it links the new path.
}
#[tokio::test] async fn the_preview_counts_the_notes_outside_the_wiki_that_change() {
    // /notes/day.md links [[/wiki/hive]], /notes/other.md links [[queen]] (unique name).
    // outside_notes == 1, pages == 2, folders == 1, and lines holds "/wiki/hive to /wiki/bees".
}
#[tokio::test] async fn a_split_moves_the_old_group_page_to_the_top() {
    // /wiki/bees/bees.md, /wiki/bees/hive.md, /wiki/bees/honey.md.
    // plan: bees-biology = [hive], bees-keeping = [honey], parent = bees "Bees, in two groups".
    // After: /wiki/bees.md exists with that summary and links both group pages.
    // The folder /wiki/bees is gone. Nothing was deleted from the old group page text.
}
#[tokio::test] async fn a_split_keeps_a_folder_that_still_holds_a_file() {
    // an attachment stays in /wiki/bees, so the folder stays.
}
#[tokio::test] async fn pages_left_out_of_the_map_stay_where_they_are() {}
#[tokio::test] async fn a_second_run_skips_pages_already_in_place() {
    // run the same plan twice, the second run succeeds and changes nothing.
}
#[tokio::test] async fn an_existing_group_page_gets_the_new_summary() {}
```

- [ ] **Step 2: Run the tests and make sure they fail**

Run: `cargo test -p kimun_core --lib wiki_regroup`
Expected: compile errors for `RegroupPlan`.

- [ ] **Step 3: Implement `changed_notes` in `core/src/note_rename.rs`.** It runs the scout and prepare stages and returns the victims whose text changes. It writes nothing.

- [ ] **Step 4: Implement `regroup_preview` and `regroup` in `core/src/vault_regroup.rs`.** Make sure that the whole plan is valid before the first move. Run as an automated edit (`self.automated()`). Move each page with `rename_note`, and skip a page already at its target. Create or update each group page through the existing note and property functions of core. Its text is a title line and one `[[name]]` list item for each page. In a split, move the old group page to the top of the wiki, set its summary, and append links to the new group pages. If a non-recursive browse finds a folder empty, remove it. Otherwise keep it. Never call `delete_directory` on a folder that holds anything.

- [ ] **Step 5: Add `VaultAction::Regroup(RegroupPlan)`** to `apply_action`. It calls `regroup`.

- [ ] **Step 6: Run the tests and make sure they pass**

Run: `cargo test -p kimun_core --lib wiki_regroup && cargo test -p kimun_core --lib note_rename`
Expected: PASS.

- [ ] **Step 7: Run the gates and report.** Do not commit.

---

### Task 5: The schema template and the server prompts

**Files:**
- Modify: `core/src/wiki.rs:360-447` (`schema_template`)
- Modify: `server/src/agent.rs:738-750` (lint sentences), `:888-893` (`ingest_wiki_actions`)
- Modify: `server/src/prompt_snapshots/*.txt` (regenerated)
- Test: `core/src/tests/wiki_init.rs`, the prompt tests in `server/src/agent.rs`

**Interfaces:**
- Consumes: the rule names from Task 2, the `regroup` kind from Task 6 (only its name, in prompt text).

- [ ] **Step 1: Write the failing tests.** In `core/src/tests/wiki_init.rs`, `the_schema_says_where_a_page_goes` asserts that the template contains these three sentences:

```text
While the wiki has no subfolders, put each page at the top of `{wiki}`.
When the wiki has subfolders, put each page in the subfolder of its topic, and link it from the group page of that subfolder.
A group page has the name of its subfolder, such as `{wiki}/bees/bees`.
```

It also asserts that the "Answer a question" section starts with `1. Read the catalogue (`wiki catalogue`) and pick the pages that fit the question.`

In `server/src/agent.rs`, extend `the_wiki_variant_names_the_schema_the_summary_and_the_log` with `system.contains("Follow the schema note on where a page goes")` and `system.contains("link it from the group page")`. Add `the_lint_kinds_cover_the_group_rules`: the action sentence contains `regroup for catalogue_too_large`, `set_property for long_summary`, and `create_note for missing_group_page`.

- [ ] **Step 2: Run the tests and make sure they fail**

Run: `cargo test -p kimun_core --lib wiki_init && cargo test -p kimun_server agent`
Expected: FAIL on the new assertions.

- [ ] **Step 3: Implement.** Add a `## Folders` section to the template with the three sentences. Rewrite "Answer a question" to read the catalogue first, then search the rest of the vault, then the sources. Add to the ingest rules: "Follow the schema note on where a page goes. When a new page goes into a subfolder, link it from the group page of that subfolder." Add the three lint kinds to `lint_kinds_sentence!`.

- [ ] **Step 4: Regenerate the snapshots and run the tests**

Run: `UPDATE_PROMPT_SNAPSHOTS=1 cargo test -p kimun_server system_prompt_snapshots; cargo test -p kimun_server && cargo test -p kimun_core --lib wiki_init`
Expected: PASS. Read the snapshot diff and make sure only the new sentences changed. If the variable name differs, use the one at `server/src/agent.rs:3102`.

- [ ] **Step 5: Run the gates and report.** Do not commit.

---

### Task 6: The server: regroup proposal, catalogue in the vault context, catalogue tool

**Files:**
- Modify: `server/src/proposal.rs` (`Proposal::Regroup`, `KINDS`, `paths`, `rank`, fixture test)
- Modify: `server/src/proposal_fixture.json`
- Modify: `server/src/vault_context.rs` (catalogue field and its cap)
- Modify: `server/src/tools.rs` (`ToolCall::WikiCatalogue`, spec, runner)
- Modify: `server/src/agent.rs:252-254` (pass the catalogue to the runner and the specs)
- Test: the tests in those files

**Interfaces:**
- Produces:
  - `Proposal::Regroup { folders: Vec<RegroupFolderWire>, #[serde(default)] parent: Option<RegroupParentWire> }`, with `RegroupFolderWire { folder: String, summary: String, pages: Vec<String> }` and `RegroupParentWire { group_page: String, summary: String }`.
  - `VaultContext` gains `#[serde(default)] pub catalogue: Option<ContextCatalogue>`, with `ContextCatalogue { entries: Vec<ContextEntry>, groups: Vec<ContextGroup>, total: usize }`, `ContextEntry { path, title, summary: Option<String>, group: String }`, `ContextGroup { folder, summary: Option<String>, pages: usize, sample_titles: Vec<String> }`. All `String` fields.
  - `pub const MAX_CATALOGUE_ENTRIES: usize = 1000;`
  - `tool_specs(allow_actions: bool, has_catalogue: bool)` and `ToolRunner::with_catalogue(self, catalogue: Option<&'a ContextCatalogue>) -> Self`.
  - Tool `wiki_catalogue` with arguments `group` (string, optional) and `offset` (integer, optional).

- [ ] **Step 1: Write the failing tests.**

```rust
// proposal.rs
#[test] fn a_regroup_counts_as_one_item() { /* 15 creates + 1 regroup: the cap counts the regroup as one item */ }
#[test] fn a_regroup_into_the_sources_folder_is_dropped() {}
#[test] fn a_regroup_is_a_barrier_like_a_rename() {}
// vault_context.rs
#[test] fn capped_keeps_1000_catalogue_entries_and_cuts_each_summary() {}
#[test] fn render_never_puts_the_catalogue_in_the_prompt() {}
// tools.rs
#[test] fn the_catalogue_tool_is_offered_only_with_a_catalogue() {}
#[test] fn the_catalogue_tool_gives_the_overview_over_the_cap() {}
#[test] fn the_catalogue_tool_lists_one_group() {}
#[test] fn a_catalogue_over_the_tool_cap_pages_with_offset() {
    // 200 entries with 200-character summaries. The text stays under TOOL_RESULT_CAP,
    // ends with "Shown 1-<n> of 200. Call wiki_catalogue again with offset <n>.",
    // and never cuts an entry line.
}
```

Add a `regroup` item to `proposal_fixture.json` and raise the fixture test to 9 kinds.

- [ ] **Step 2: Run the tests and make sure they fail**

Run: `cargo test -p kimun_server`
Expected: FAIL on the new tests.

- [ ] **Step 3: Implement.** A regroup ranks like a rename: a barrier that never moves in `by_kind`. The `propose_action` description and schema name the regroup fields: `folders` (each with `folder`, `summary` and `pages`) and the optional `parent` (with `group_page` and `summary`). `paths()` returns every folder and page. The tool text uses the same line format as `catalogue_text` in Task 3. Its trail line is `Read the wiki catalogue` or `Read the wiki catalogue: <group>`.

- [ ] **Step 4: Run the tests and make sure they pass**

Run: `cargo test -p kimun_server`
Expected: PASS.

- [ ] **Step 5: Run the gates and report.** Do not commit.

---

### Task 7: The shared Ask layer

**Files:**
- Modify: `tui/src/server_client/dto.rs` (`ProposedAction::Regroup`, the vault context wire types, fixture test)
- Modify: `tui/src/ask/vault_context.rs:93-120` (`build` adds the catalogue)
- Modify: `tui/src/ask/actions.rs` (conversion, label, details, preview)
- Modify: the caller of `jobs::answer` that holds the vault (find it with `grep -rn "jobs::answer\|answer(" tui/src/ask`)
- Test: the tests in those files

**Interfaces:**
- Consumes: `RegroupPlan`, `regroup_preview`, `VaultAction::Regroup` (Task 4), `CatalogueView` (Task 1), the wire names of Task 6.
- Produces:
  - `pub const MAX_CATALOGUE_ENTRIES: usize = 1000;` in `tui/src/ask/vault_context.rs`, equal to the server constant.
  - The wire types `ContextCatalogue`, `ContextEntry` and `ContextGroup` in `tui/src/server_client/dto.rs`, with the field names of Task 6.
  - `ActionItem` gains `pub details: Vec<String>` and `pub expanded: bool`.
  - `pub async fn prepare_regroups(group: &mut ActionGroup, vault: &NoteVault)`: it fills the label and the details of each regroup item from `regroup_preview`. A preview error marks the item failed with the error text.
  - `impl ActionGroup { pub fn toggle_details(&mut self, index: usize) }`

- [ ] **Step 1: Write the failing tests.**

```rust
// vault_context.rs
#[tokio::test] async fn the_context_carries_the_catalogue_of_a_wiki() {}
#[tokio::test] async fn a_plain_vault_sends_no_catalogue() {}
// dto.rs: the_shared_fixture_parses_every_kind now expects 9 kinds.
// actions.rs
#[tokio::test] async fn a_regroup_item_reads_move_pages_into_folders() {
    // label: "Regroup: move 2 pages into 1 folder. 1 note outside the wiki changes."
    // details: ["/wiki/hive to /wiki/bees", "/wiki/queen to /wiki/bees"]
}
#[test] fn toggle_details_opens_and_closes_one_item() {}
#[test] fn a_regroup_with_a_bad_path_is_dropped_and_counted() {}
```

- [ ] **Step 2: Run the tests and make sure they fail**

Run: `cargo test -p kimun-notes --lib ask::`
Expected: FAIL on the new tests.

- [ ] **Step 3: Implement.** `build` calls `wiki_catalogue(None, MAX_CATALOGUE_ENTRIES)`. For an overview, it calls it again for each group. Then `entries` holds the pages of every group, up to 1,000 in all. A regroup item is a single `VaultAction::Regroup`. Call `prepare_regroups` right after `jobs::answer` returns, before the card shows.

- [ ] **Step 4: Run the tests and make sure they pass**

Run: `cargo test -p kimun-notes --lib ask::`
Expected: PASS.

- [ ] **Step 5: Run the gates and report.** Do not commit.

---

### Task 8: The card details in both frontends

**Files:**
- Modify: `tui/src/components/ask_thread.rs:1180-1200` (rows) and its key handling
- Modify: `gui/src/workspace/ask.rs:1340-1360` (rows) and its click handling
- Test: `tui/src/components/ask_thread.rs` tests, `gui/src/workspace/ask_tests.rs`

**Interfaces:**
- Consumes: `ActionItem::details`, `ActionItem::expanded`, `ActionGroup::toggle_details` from Task 7.

- [ ] **Step 1: Write the failing tests.** Terminal app: `a_regroup_row_opens_its_list_with_the_detail_key`. The rendered card shows the detail lines under the row after the key, and hides them after a second press. GUI: `clicking_a_regroup_row_shows_its_list`, headless, same assertions. Use the key and the click target that the card already uses for a row action. Follow the rule in memory: `Theme::action()` and `clickable::register` for the hover, no underline.

- [ ] **Step 2: Run the tests and make sure they fail**

Run: `cargo test -p kimun-notes --lib ask_thread && cargo test -p kimun-gui --lib ask_tests`
Expected: FAIL.

- [ ] **Step 3: Implement the rows.** A row with details shows a closed or open mark. An open row shows one indented line for each detail.

- [ ] **Step 4: Run the tests and make sure they pass**

Run: `cargo test -p kimun-notes --lib ask_thread && cargo test -p kimun-gui --lib ask_tests`
Expected: PASS. A random GUI test can fail under load. Run it again before you debug it.

- [ ] **Step 5: Run the gates and report.** The hand check of the GUI card stays with the user. Do not commit.

---

### Task 9: The skill and the user docs

**Files:**
- Modify: `skills/kimun-wiki/SKILL.md:61-69` (answer a question) and a new section "Regroup the wiki"
- Modify: `docs/content/using-kimun/wiki.md` (catalogue groups, group pages, the three findings, the regroup card)
- Test: `python3 .github/scripts/check-agent-guidance.py`

- [ ] **Step 1: Rewrite "Answer a question" in the skill** to match spec decisions 2 to 7:

```text
1. For a question about a time, call search_notes with a date range first. If the question also names a topic, read the catalogue too.
2. Call wiki_catalogue. If it gives an overview, pick a group and call it again with group.
3. Read the pages that fit with show_note. Follow their links with get_outlinks.
4. Run one search over the whole vault for what the pages do not cover. If a server is present, use semantic_search. If not, use search_notes.
5. Read the sources that the pages list only to settle a doubt.
6. Cite each page as [[page]]. If the name is not unique, write the full path in the link.
7. Say which part of the answer comes from a source or an ordinary note.
```

- [ ] **Step 2: Add "Regroup the wiki" to the skill.** For a `catalogue_too_large` finding, propose the folders and their summaries to the user. Then call `move_note` for each page and `create_note` for each group page. Folders never nest. Never delete an old group page: move it to the top of the wiki.

- [ ] **Step 3: Update the user docs page.** Describe the overview, the group pages, the three new findings, and the regroup card with its list. Follow the simple-English rules of the docs.

- [ ] **Step 4: Run the guidance check**

Run: `python3 .github/scripts/check-agent-guidance.py`
Expected: exit 0.

- [ ] **Step 5: Run the full gate set and report.** Do not commit.
