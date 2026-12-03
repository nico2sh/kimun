# OKF sources that follow renames and folder moves: implementation plan

> For agentic workers: REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: A wiki page's `sources` entries keep pointing at the right note after two kinds of change. The first is a rename or move of a source note. The second is a rename or move of a folder that holds pages or sources.

Architecture: One pure function in `core/src/wiki_okf.rs` rewrites the relative `resource` paths of one note, given where the note moved and where each target moved. The note move already uses a narrow form of it. Task 1 makes it general and uses it for a source rename. Task 2 uses it for a folder rename. Both run inside core's existing rename paths, so every frontend gets them.

Tech stack: Rust and the existing `kimun_core` crate. If a `kimun-notes` test asserts the old behavior, it changes too. No new dependency.

Spec: `design/specs/2026-12-03-okf-wiki-design.md` (decisions 4, 9 and 16). `design/plans/2026-12-03-okf-wiki-plan.md`, plan decision 2 (a move keeps `sources` working). The two gaps are recorded in the amendment "OKF as the wiki format" of `design/adr/0068-a-wiki-is-declared-in-the-vault-as-strict-toml-and-a-visible-schema-note.md`.

## Decisions this plan adds

1. One rule covers every case. For each relative `resource` in a note, the new text is the path from the note's new place to the target's new place. A target that did not move keeps its place. A note that did not move keeps its place. A `resource` that already resolves to the right place is left alone, so a note with nothing to change is not written.
2. When a source note is renamed or moved, core rewrites the pages that cite it. A source is a note in the declared sources folder, by its old path. Only the human editor can rename a source, because source protection (ADR 0068, decision 4) refuses automated renames. So this runs on the TUI and GUI rename paths.
3. To find the citing pages, core reads the wiki pages (`wiki_pages`, which leaves out sources, index and log notes). It skips a page whose text does not contain the source's file name, written plain or percent-encoded, before it parses the frontmatter. A source rename is rare, so a scan of the wiki is acceptable. Indexing `resource` entries as links is a larger change and is not part of this plan.
4. When a folder is renamed or moved, core rewrites the `resource` paths of every note inside it, as a note move does. If the folder holds source notes, core also rewrites the wiki pages outside the folder that cite them.
5. Body links on a folder move stay as they are. That gap is older than the wiki, and this plan does not close it. ADR 0051 records it: "Renaming or moving a directory still rewrites no link text".
6. A folder rename does not refresh the wiki index files. The file actions of the TUI and GUI are a documented exception to the refresh, and `wiki check` reports the stale index.
7. The rewrites use the same lock, backup and index rules as the backlink rewrites of a note rename. If one page cannot be rewritten (its frontmatter refuses the edit), the rename still succeeds, and `wiki check` later reports `missing_source` for that page.

## Global constraints

- Core owns every file operation on vault content (CLAUDE.md). Never hardcode `.md` or `/`. Core's public API uses `VaultPath`.
- Kimün keeps every frontmatter key it does not use. A rewrite changes only the `resource` values that need it. Other entry keys, the entry order and every other frontmatter key keep their text. Use `NoteProperties::set_node`, as `move_sources` does.
- A `resource` with a URI scheme, a leading `/`, or an empty value is never changed.
- A vault with no wiki declaration behaves exactly as before.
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

1. A user renames a source in the TUI file tree. Every page that cites it must still pass `wiki check` with no `missing_source`. Test in Task 1: `renaming_a_source_rewrites_the_pages_that_cite_it`.
2. A page cites the source and also has a `title` key on that entry and a comment-free `tags` list. After the source rename, only the `resource` value changes. Test in Task 1: `a_source_rename_keeps_the_other_keys`.
3. A user renames a wiki subfolder, such as `/wiki/bees` to `/wiki/insects/bees`, one level deeper. The pages inside must keep valid `resource` paths. Test in Task 2: `moving_a_page_folder_deeper_keeps_its_sources`.
4. A user moves the whole sources folder, or a subfolder of it. Every citing page must follow. Test in Task 2: `moving_a_sources_subfolder_rewrites_the_citing_pages`.
5. A vault with no wiki declaration renames a note and a folder. No note text changes beyond today's link rewrites. Test in Task 2: `no_declaration_changes_nothing`.

---

### Task 1: One resource rule, and source renames rewrite the pages that cite them

Files:
- Modify: `core/src/wiki_okf.rs` (`move_sources`, `moved_resource` about lines 162 to 220)
- Modify: `core/src/note_rename.rs` (the rename stages, about line 314 where `move_sources` is called)
- Modify: `core/src/vault_entries.rs` (`rename_note` doc comment)
- Test: unit tests in `core/src/wiki_okf.rs`, and a test file for vault behavior: create `core/src/tests/wiki_moves.rs` and register it in `core/src/tests/mod.rs`

Interfaces:
- Consumes: `NoteProperties::node`, `NoteProperties::set_node`, `YamlNode`, `resolve_resource(page, resource) -> Option<VaultPath>`, `okf_link_path(target, from_note) -> String`, `has_uri_scheme`, `read_wiki_declaration`, `NoteVault::wiki_pages`.
- Produces:
  - `pub(crate) fn retarget_sources(text: &str, holder_from: &VaultPath, holder_to: &VaultPath, moved: impl Fn(&VaultPath) -> Option<VaultPath>) -> Option<String>`. It reads `sources` as `move_sources` does and refuses the same shapes (`None` for no list, a list with a non-map item, or TOML). For each relative `resource`, it resolves the target from `holder_from` and maps it with `moved`. A `None` from `moved` keeps the target. If the written text resolves elsewhere from `holder_to`, it writes `okf_link_path(new_target, holder_to)`. If nothing changes, it returns `None`.
  - `move_sources(text, from, to)` becomes `retarget_sources(text, from, to, |t| t.is_like(from).then(|| to.clone()))`, so a note's link to itself follows it, as today.
  - A note rename from `from` to `to` can move a source. This needs a valid declaration and a `from` that lies in the sources folder. Then each wiki page that cites `from` gets `retarget_sources(text, page, page, |t| t.is_like(from).then(|| to.clone()))`. The rewrite joins the backlink rewrite of the same rename: same note locks, same backup rule, same index update.

- [ ] Step 1: Write the failing tests:
  - `wiki_okf.rs`, `retarget_follows_a_moved_target`: the holder stays, and the target moves from `/wiki/sources/a.md` to `/wiki/sources/old/a.md`. The text `sources/a.md` becomes `sources/old/a.md`.
  - `wiki_okf.rs`, `retarget_follows_both_moves`: the holder and the target both move.
  - `wiki_okf.rs`, `retarget_leaves_urls_absolute_and_unrelated_entries`: a URL, a `/x.md` and an entry for another source stay as written.
  - `wiki_okf.rs`, `retarget_returns_none_when_nothing_changes`.
  - The existing `move_sources_*` tests pass unchanged.
  - `wiki_moves.rs`, `renaming_a_source_rewrites_the_pages_that_cite_it`: two pages in different folders cite `/wiki/sources/a.md`. Rename it to `/wiki/sources/2026/b.md` through `rename_note`. Both pages resolve to the new path, and `wiki_check` reports no `missing_source`.
  - `wiki_moves.rs`, `a_source_rename_keeps_the_other_keys`: the entry's `id` and `title` and the page's `tags` keep their text.
  - `wiki_moves.rs`, `a_page_that_does_not_cite_the_source_is_not_written`: its file text and modified time stay the same.
  - `wiki_moves.rs`, `renaming_a_note_outside_the_sources_scans_nothing`: a wiki page rename leaves other pages' text alone, as today.
- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core wiki_okf wiki_moves`. Expected: the new tests fail.
- [ ] Step 3: Implement `retarget_sources` first and make `move_sources` call it, then run the existing tests. Then add the citing-page rewrite to the rename.
- [ ] Step 4: Run the kimun_core, kimun-notes and kimun-gui suites and the gates. Expected: all green. Suggested message: `feat(wiki): a source rename rewrites the pages that cite it`.

### Task 2: Folder moves rewrite resource paths

Files:
- Modify: `core/src/vault_entries.rs` (`rename_directory` about lines 76 to 101, and its doc comment)
- Test: `core/src/tests/wiki_moves.rs`

Interfaces:
- Consumes: `retarget_sources` from Task 1, the declaration, `wiki_pages`, the note index after `self.index.rename_directory(&from, &to)` (the notes under `to`).
- Produces: after a folder moves from `from` to `to`, with a valid declaration:
  1. Each note now under `to` gets `retarget_sources(text, old_path, new_path, moved)`, where `moved` maps any path under `from` to the same relative path under `to`.
  2. The folder can hold source notes: the sources folder is `from`, or lies inside it, or contains it. Then each wiki page outside `to` that cites a moved source gets `retarget_sources(text, page, page, moved)`. It uses the same file-name pre-filter as Task 1.
  3. Writes use the vault's own backup rule and update the note index. A note whose edit is refused is left as it is, and the rename still succeeds.
  Without a declaration, `rename_directory` does nothing beyond today.

- [ ] Step 1: Write the failing tests in `core/src/tests/wiki_moves.rs`:
  - `moving_a_page_folder_deeper_keeps_its_sources`: `/wiki/bees/queen.md` cites `../sources/a.md`. Rename `/wiki/bees` to `/wiki/insects/bees`. The page now cites `../../sources/a.md`, and `wiki_check` reports no `missing_source`.
  - `moving_a_page_folder_sideways_writes_nothing`: rename `/wiki/bees` to `/wiki/ants`. The `resource` stays `../sources/a.md`, and the page text is unchanged.
  - `moving_a_sources_subfolder_rewrites_the_citing_pages`: rename `/wiki/sources/2026` to `/wiki/sources/archive/2026`. A page citing `sources/2026/a.md` now cites `sources/archive/2026/a.md`.
  - `moving_the_sources_folder_rewrites_the_citing_pages`: rename `/wiki/sources` to `/wiki/raw`. A citing page follows the source. The declared sources folder is now missing. Assert what `wiki check` reports for that today. If it reports nothing, assert that, and say so in the report, so the owner can decide on a finding later.
  - `no_declaration_changes_nothing`: in a vault with no declaration, a note with a `sources` list of maps is renamed and its folder is renamed. Its text changes only as today (the note rename keeps today's `move_sources` behavior).
- [ ] Step 2: Run them. Expected: they fail.
- [ ] Step 3: Implement.
- [ ] Step 4: Run the kimun_core, kimun-notes and kimun-gui suites and the gates. Expected: all green. Suggested message: `feat(wiki): folder moves keep OKF sources`.

### Task 3: Docs, records and the hand check

Files:
- Modify: `docs/content/using-kimun/wiki.md` (remove the two known gaps, say what now follows a move)
- Modify, only where they name the gaps: `skills/kimun-wiki/SKILL.md` and its byte-identical copy `tui/src/cli/commands/skill/kimun-wiki.md`
- Modify: `design/adr/0068-a-wiki-is-declared-in-the-vault-as-strict-toml-and-a-visible-schema-note.md` (a dated amendment)
- Modify, only where it names the gaps: `CONTEXT.md`

- [ ] Step 1: Run `grep -rn "folder move\|renam" docs/content/using-kimun/wiki.md skills/kimun-wiki CONTEXT.md` and read each hit about `resource` paths.
- [ ] Step 2: Update the docs to say that renaming a source, and moving or renaming a folder, keep the `resource` paths of the pages working. Keep the note that a folder move does not rewrite body links (decision 5), and that it does not refresh the index files (decision 6).
- [ ] Step 3: Add `## Amendment, 2026-12-03: sources follow renames and folder moves` to ADR 0068. It says that the two gaps in the amendment "OKF as the wiki format" are closed. It points to this plan and repeats decisions 5 and 6.
- [ ] Step 4: Run every gate in Global constraints. Report each result and the test counts of each crate. Suggested message: `docs(wiki): sources follow renames and folder moves`.
- [ ] Step 5: Write the hand check for the owner in the final report:
  - In the TUI file tree, rename a source note. Open a page that cites it, and run `kimun wiki check`. No `missing_source`.
  - In the TUI file tree, move a page folder one level deeper. Run `kimun wiki check`. No `missing_source`. A `stale_index` finding is expected, and `kimun wiki index` fixes it.
