# OKF follow-ups: attachment decoding and the index refresh, implementation plan

> For agentic workers: REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: Markdown attachment and image links find files with percent-encoded names. A wiki index refresh rewrites only the index files that a change can affect, and it does no filesystem walk.

Architecture: Task 1 decodes the attachment and image paths of Markdown links with the existing `percent_decode`. Task 7b of the OKF plan did the same for note links. Task 2 splits the index writer into a page collector and a pure renderer for one folder, then adds an incremental refresh. The refresh lists notes from the note index and reads only the pages that the affected index files show. Task 3 runs one refresh per Ask group instead of one per action.

Tech stack: Rust, the existing `kimun_core`, `kimun-notes` and `kimun-gui` crates. No new dependency.

Spec: `design/specs/2026-12-03-okf-wiki-design.md` (decisions 24 to 31 for the index files). The earlier plan is `design/plans/2026-12-03-okf-wiki-plan.md`. The amendment "percent-decoded destinations" in `design/adr/0051-wikilinks-name-markdown-links-path.md` names the attachment gap as a follow-up.

## Decisions this plan adds

1. A Markdown attachment or image destination is percent-decoded with the same rule as a note destination. A destination that does not decode to a valid path stays as written. Wikilink embeds (`![[my%20pic.png]]`) are not decoded, as wikilinks are not.
2. `ImageEmbed` gets a field that says whether the embed is a Markdown image or a wikilink embed, because only the Markdown form is decoded. The struct is public, so the GUI call sites that build it change too.
3. A refresh rewrites the index file of each affected folder: the folder of each touched path, and each folder above it up to the wiki folder. The folders above it are needed for two reasons. A page can add or remove a folder's topic line. A group page gives its parent's topic line its text. A wiki is rarely more than two folders deep, so this is a short list.
4. A refresh lists notes from the note index, not from a filesystem walk. Kimün's own writes update the note index before the refresh runs. A change made outside Kimün is still the job of the full rewrite (`kimun wiki index`, init, configure) and of the `stale_index` rule, as today.
5. The full rewrite and the refresh share one renderer for a folder's index text, so they cannot disagree. A test proves that, after a series of changes, a refresh leaves no `stale_index` finding.
6. `wiki_stamp` changes only sources, so it calls the refresh with the stamped paths, which does nothing, instead of the full rewrite.
7. Ask runs one refresh after the last action of an accepted group. The refresh gets the paths of every action that ran. If an action fails and the group stops, the refresh still runs. `apply_action` keeps its own refresh for every other caller.

## Global constraints

- Core owns every file operation on vault content (CLAUDE.md). Never hardcode `.md` or `/`. Core's public API uses `VaultPath`.
- Links with no `%` behave exactly as before. Wikilinks are never decoded.
- The full rewrite (`wiki_index`) keeps its behavior and its sync walk.
- The index text that the refresh writes is byte-identical to the text the full rewrite writes for the same folder.
- No migration, no new dependency, no change to the note index schema.
- The owner commits. Do not commit, stage or stash. The controller snapshots the tree.
- Run cargo with `TMPDIR=/dev/shm/kimun-tmp`. If the folder is missing, create it.
- After each fix, run the full test suites of every touched crate and report the counts before and after.
- Docs and record prose follow the plain-English style: short sentences, no semicolons, no em-dashes.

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

## Review focus

1. A user's note links an attachment with a raw space, `[d](my doc.pdf)`. It must still open. Test in Task 1: `raw_space_attachment_still_resolves`.
2. A page moves from `/wiki/a` to `/wiki/b`, and `/wiki/a` is left with no pages. `/wiki/a/index.md` must go, and the root index must drop the `a` topic line, without a full rewrite. Test in Task 2: `refresh_after_the_last_page_leaves_a_folder`.
3. A group page's description changes. The root index topic line must change in the same refresh. Test in Task 2: `refresh_after_a_group_page_edit_updates_the_parent_topic`.
4. An Ask group fails at its third action. The two actions that ran must still be in the index. Test in Task 3: `a_failed_group_still_refreshes_what_ran`.
5. A note is added to the wiki folder by another program, and then Kimün writes a page in another folder. The refresh must not pick up the foreign note, because it does no walk, and `wiki check` must still report the stale index. Test in Task 2: `refresh_does_not_walk_the_folder`.

---

### Task 1: Percent-decoded attachment and image destinations

Files:
- Modify: `core/src/note/link_target.rs` (`markdown_attachment`, `markdown_path` callers)
- Modify: `core/src/note/image_embed.rs` (`ImageEmbed`, the constructors, `resolve_image_embed` about line 305)
- Modify: `core/src/note/walk.rs` (`resolve_md_link`, the attachment branch about lines 1195 to 1199)
- Modify: `gui/src/image_core.rs` only where it builds an `ImageEmbed`
- Modify: `design/adr/0051-wikilinks-name-markdown-links-path.md` (a dated amendment), `docs/content/using-kimun/wiki.md` and any docs page that says attachment links are not decoded
- Test: the test modules of `link_target.rs`, `image_embed.rs`, `walk.rs`, and `tui/src/logic/follow.rs`

Interfaces:
- Consumes: `pub(crate) fn percent_decode(text: &str) -> String` in `core/src/note/link_target.rs`. It decodes each `%XX` with two hex digits and keeps an invalid sequence as written. If the bytes are not UTF-8, it keeps the whole text.
- Produces:
  - `markdown_attachment(dest, from_note)` returns the decoded path. A destination that does not decode to a valid path keeps the path as written.
  - `ImageEmbed { row, alt, target, exact, markdown: bool }`. `markdown` is true for `![alt](path)` and false for `![[name]]`. `target` stays as written.
  - If `markdown` is true, `resolve_image_embed` decodes `target`. Otherwise it reads `target` as written.
  - `resolve_md_link` renders an attachment link with the decoded path, and `NoteLink::attachment` carries it. The raw `dest` stays in the link, as for note links.

- [ ] Step 1: Write the failing tests:
  - `link_target.rs`: `attachment_destination_is_percent_decoded` (`markdown_attachment("my%20doc.pdf", /wiki/index.md)` is `/wiki/my doc.pdf`), `raw_space_attachment_still_resolves` (`<my doc.pdf>` and `my doc.pdf` both give `/wiki/my doc.pdf`), `invalid_attachment_escape_is_kept` (`50%zz.pdf`).
  - `image_embed.rs`: `markdown_image_is_percent_decoded` (`![p](my%20pic.png)` finds the attachment `/wiki/my pic.png`), `wikilink_embed_is_not_decoded` (`![[my%20pic.png]]` does not find `/wiki/my pic.png`).
  - `walk.rs`: change the pin in `links_that_need_no_decoding_read_as_before` so that `markdown_attachment("my%20doc.pdf", ..)` is `/wiki/my doc.pdf`. Add `rendered_attachment_link_is_decoded`.
  - `follow.rs`: `following_an_encoded_attachment_opens_the_file`. If the module has no test vault for follows, say in the report why the core tests cover it.
- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core link_target image_embed walk`. Expected: the new tests fail.
- [ ] Step 3: Implement. Share one helper between `from_markdown` and the attachment paths. It decodes the text. If the result is not a valid path, it keeps the written text. Do not copy the logic.
- [ ] Step 4: Add a dated section `## Amendment, 2026-12-03: attachment and image destinations` to ADR 0051. It says that Markdown attachment and image destinations are now decoded with the note rule, and that wikilink embeds are not. Remove "not decoded yet" from the docs.
- [ ] Step 5: Run the kimun_core, kimun-notes and kimun-gui suites and the gates. Expected: all green. Suggested message: `fix(core): percent-decode attachment and image destinations`.

### Task 2: An incremental index refresh

Files:
- Modify: `core/src/vault_wiki_index.rs`
- Modify: `core/src/index/mod.rs`. Add a query for the notes under a folder, from `basePath`, with no walk. The existing `basePath` queries are about lines 851 to 885 and 979. If one fits, reuse it.
- Modify: `core/src/vault_wiki.rs` (`wiki_stamp_on` calls the refresh)
- Test: `core/src/tests/wiki_index.rs`

Interfaces:
- Consumes: `NoteVault::wiki_pages`, `title_and_properties`, `group_page_path`, `okf_link_path`, `okf_folder_link`, `is_reserved_note`, and the declaration paths. `planned_index_files` is used by `wiki_index` and by `check_index_files`.
- Produces:
  - A private page record `PageInfo { path: VaultPath, title: String, description: Option<String> }`, read with one file read per page.
  - `fn render_index(folder: &VaultPath, wiki: &VaultPath, pages: &[PageInfo], topics: &[TopicInfo]) -> String`. It is pure, with no I/O. `pages` are the direct pages of `folder`, without its own group page. `topics` are its direct subfolders that hold a page at any depth, each with its label and description from its group page. It gives exactly the text that `planned_index_files` gives today. If `folder` is the wiki folder, it adds the root frontmatter.
  - `planned_index_files` builds its plan from `render_index`. It groups pages by folder once, so the work is linear in the number of pages.
  - `wiki_refresh_index(&self, touched: &[VaultPath])` keeps its signature and its early return. It then:
    1. Takes the affected folders: for each touched path inside the wiki folder and outside the sources folder, its folder and every folder above it up to the wiki folder.
    2. Lists the notes of each affected folder and of each direct subfolder from the note index, with no walk. A note in the sources subtree, a reserved note, and the declared log and schema notes are not pages, as in `wiki_pages`.
    3. Reads only the pages that the affected index files show: the direct pages of each affected folder, and the group page of each direct subfolder.
    4. Writes each affected index file whose text changes. It deletes the `index.md` of an affected folder that no longer holds a page at any depth. The wiki folder always keeps its index file.
  - `wiki_index` (the full rewrite) keeps its sync walk and its report.

- [ ] Step 1: Write the failing tests in `core/src/tests/wiki_index.rs`:
  - `refresh_rewrites_only_the_affected_folders`: hand-edit `/wiki/other/index.md`, then add a page in `/wiki/bees` with `create_note` and refresh with its path. `/wiki/bees/index.md` and `/wiki/index.md` are current. `/wiki/other/index.md` keeps the hand edit.
  - `refresh_after_the_last_page_leaves_a_folder`: move the only page of `/wiki/a` to `/wiki/b` and refresh with both paths. `/wiki/a/index.md` is gone, `/wiki/b/index.md` lists the page, and the root has a `b` topic line and no `a` topic line.
  - `refresh_after_a_group_page_edit_updates_the_parent_topic`: change the description of `/wiki/bees/bees.md` and refresh with its path. The root topic line shows the new description.
  - `refresh_does_not_walk_the_folder`: write a note into `/wiki/other` with `std::fs` (behind Kimün's back), then create a page in `/wiki/bees` and refresh. `/wiki/other/index.md` does not list the foreign note, and `wiki_check` reports `stale_index` for it.
  - `refresh_and_full_rewrite_agree`: run a fixed series of creates, moves, deletes and description edits through vault methods, with a refresh after each. Then `wiki_check` reports no `stale_index`, and `wiki_index` reports nothing written.
  - `stamp_writes_no_index`: a stamp of a new source leaves every index file unchanged. A later `wiki_index` reports `written` and `removed` empty.
- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core wiki_index`. Expected: the new tests fail.
- [ ] Step 3: Split the renderer out first, with no behavior change, and run the existing `wiki_index` tests. They must pass unchanged. Then add the incremental refresh.
- [ ] Step 4: Run the kimun_core, kimun-notes and kimun-gui suites and the gates. Expected: all green. Suggested message: `perf(wiki): refresh only the index files a change affects`.

### Task 3: One refresh per Ask group

Files:
- Modify: `core/src/vault_actions.rs` (a variant of `apply_action` that defers the refresh)
- Modify: `tui/src/ask/jobs.rs` (`run_actions_with`, `run_item`)
- Test: `core/src/tests/wiki_actions.rs`, the tests in `tui/src/ask/jobs.rs`

Interfaces:
- Consumes: `NoteVault::apply_action(&self, action: &VaultAction, actor: &str)` and its private after-action helper, which stamps `generated` and then refreshes. `wiki_refresh_index` from Task 2.
- Produces:
  - `pub async fn apply_action_deferring_index(&self, action: &VaultAction, actor: &str) -> Result<Vec<VaultPath>, VaultError>`. It does everything that `apply_action` does except the index refresh. It returns the touched paths that `apply_action` gives to the refresh. An action that changed nothing returns an empty list.
  - `apply_action` calls it and then refreshes, so its behavior does not change.
  - `run_actions_with` collects the touched paths of every vault action that ran, and calls `wiki_refresh_index` once after the loop. If an action failed and the loop stopped, it still makes that call. A refresh error is logged with `log::warn!` and does not change the results sent to the app.

- [ ] Step 1: Write the failing tests:
  - `wiki_actions.rs`: `deferring_apply_returns_the_touched_paths_and_writes_no_index` (a `CreateNote` of a wiki page returns its path, and `/wiki/index.md` does not list the page until `wiki_refresh_index` runs).
  - `jobs.rs`: `a_group_refreshes_the_index_once`. A group of three wiki edits leaves the index current. If the code already has a test hook, count the refreshes with it. If it has none, assert the end state, and say in the report how you made sure of the single call.
  - `jobs.rs`: `a_failed_group_still_refreshes_what_ran`. The third action fails, and the pages of the first two are in the index.
- [ ] Step 2: Run them. Expected: they fail.
- [ ] Step 3: Implement.
- [ ] Step 4: Run the kimun_core, kimun-notes and kimun-gui suites and the gates. Expected: all green. Suggested message: `perf(ask): refresh the wiki index once per action group`.

### Task 4: Whole-branch gates

- [ ] Step 1: Run every gate in Global constraints. Report each result and the test counts of each crate.
- [ ] Step 2: Write the hand check for the owner in the final report:
  - In the TUI, follow `[d](my%20doc.pdf)` to a file named `my doc.pdf`. It opens.
  - In the GUI, a note with `![p](my%20pic.png)` shows the image `my pic.png`.
  - Ask ingests a source into a wiki with several folders. Only the touched folders' `index.md` files change on disk (compare file times), and `kimun wiki check` reports no `stale_index`.
