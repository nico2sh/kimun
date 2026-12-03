# OKF wiki review fixes: implementation plan

> For agentic workers: REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: Close the findings of the full review of the OKF wiki work (fixed point `699ae87b`). The owner chose to fix every finding tagged "fix" and to document every finding tagged "document". Findings tagged "skip" stay as they are.

Architecture: Most fixes are in `kimun_core`. Two new `VaultPath` methods replace copies of the same path logic in core and the TUI. One shared rule decides what a wiki page is. The move code leaves `vault_wiki.rs` for its own module, and pure helpers move next to the data they use. The user docs and the agent skill get small corrections.

Tech stack: Rust, the `kimun_core`, `kimun-notes` and `kimun-gui` crates. No new dependency.

Spec: `design/specs/2026-12-03-okf-wiki-design.md`. The plans `design/plans/2026-12-03-okf-wiki-plan.md`, `design/plans/2026-12-03-okf-followups-plan.md` and `design/plans/2026-12-03-okf-moves-plan.md`. ADR `design/adr/0068-a-wiki-is-declared-in-the-vault-as-strict-toml-and-a-visible-schema-note.md`.

## Decisions this plan adds

1. A rename or move of a single attachment that lies in the sources folder rewrites the `resource` entries of the wiki pages that cite it. It uses the same scan, rewrite, lock, backup and index rules as a folder move. This matches the folder move, which already follows attachments.
2. Before an index run overwrites or deletes an existing `index.md`, core backs it up. A file with the exact shape that Kimün writes gets no backup. For the root index, that shape starts with frontmatter that holds `okf_version`. A subfolder index has no frontmatter (spec decision 26). It holds only blank lines, the `# Pages` and `# Topics` headings and entry lines in Kimün's format. Corrected 2026-12-03 during Task 1: only the root index carries `okf_version`. The vault's backup switch still applies. This change to plan decision 6 of the OKF wiki plan covers only files that Kimün did not write. That decision says "no backup is made of a generated file".
3. One function decides whether a note is a wiki page. The regroup and the search index's implicit properties call it. The search index then no longer tags the declared log or schema note as `kind = wiki`.
4. `VaultPath` gains two methods. The first tells whether a path is a given folder or lies below it. The second maps a path through a move of a folder or note. It gives `None` for a path that the move does not affect. Every copy of that logic in core and in the TUI calls them.
5. The move code of `vault_wiki.rs` moves to a new module, `core/src/vault_wiki_moves.rs`. Pure helpers move to `wiki.rs` or `wiki_okf.rs`, next to the types they work on. `declaration_after_move` becomes a method of `WikiDeclaration`. Behavior does not change.
6. Names follow `CONTEXT.md`. The wiki index notes are "index notes", never "index files", because "Index file" names the search database. `OkfSource` becomes `SourceEntry`.
7. The text `.kimun/wiki.toml` lives in one public constant in `nfs/wiki_declaration.rs`. Messages and the TUI use it.

## Global constraints

- Core owns every file operation on vault content (CLAUDE.md). Never hardcode `.md` or `/`. Core's public API uses `VaultPath`.
- No behavior change beyond decisions 1 to 3 and the CRLF fix of Task 1. Tasks 2 and 3 are refactors: every existing test passes unchanged, apart from renamed symbols.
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

1. A user renames `/wiki/sources/paper.pdf` in the TUI file tree. Every page that cites it follows. Test in Task 1: `renaming_a_source_attachment_rewrites_the_pages_that_cite_it`.
2. A user has their own `index.md` in a wiki folder. After `kimun wiki index`, a backup of it exists. Test in Task 1: `an_index_run_backs_up_an_index_note_kimun_did_not_write`.
3. Tasks 2 and 3 change no behavior. Their diffs hold no new logic, and the suites keep their counts.

---

### Task 1: Correctness fixes

Files:
- Modify: `core/src/vault_entries.rs` (the attachment arm of `rename_entry`, or `rename_attachment`, whichever is simpler)
- Modify: `core/src/vault_wiki.rs` (`source_citing_pages`, which skips attachments today, about line 877, and `is_wiki_page_of`)
- Modify: `core/src/note_rename.rs` (about line 368: the renamed note's text goes through `nfs::to_lf` before `move_sources`, as the victims do)
- Modify: `core/src/vault_wiki_index.rs` (`wiki_refresh_index` about line 327, `write_index_files`, `put_index_file`)
- Modify: `core/src/vault_regroup.rs` (about line 330, the inline copy of the wiki page rule)
- Modify: `core/src/index/implicit.rs` (about line 29, the third copy, which leaves out the log and schema notes)
- Test: `core/src/tests/wiki_moves.rs`, `core/src/tests/wiki_index.rs`, and the tests of `index/implicit.rs`

- [ ] Step 1: Write the failing tests:
  - `renaming_a_source_attachment_rewrites_the_pages_that_cite_it`: a page cites `sources/paper.pdf`. Rename it to `sources/2026/paper.pdf` through `rename_entry`. The page resolves to the new path. A page that does not cite it is not written.
  - `renaming_an_attachment_outside_the_sources_scans_nothing`: an attachment outside the sources folder is renamed as before.
  - `a_crlf_note_keeps_its_sources_after_a_move`: a page with CRLF line endings and a relative `resource` moves to another folder. Its `resource` follows, and its line endings stay CRLF.
  - `an_index_run_backs_up_an_index_note_kimun_did_not_write`: a wiki folder holds a hand-written `index.md` with no `okf_version`. `wiki_index` overwrites it and a backup exists. The same for a folder with no pages, where the run deletes it.
  - `an_index_run_does_not_back_up_its_own_index_note`: an `index.md` with `okf_version` is overwritten with no backup, as today.
  - The implicit properties tag the declared log and schema notes as something other than `kind = wiki`. Read `index/implicit.rs` to find the right value. Use the value that the regroup's rule implies.
- [ ] Step 2: Run them. Expected: they fail.
- [ ] Step 3: Implement. Make `vault_regroup.rs` and `index/implicit.rs` call one wiki page rule. If `index/implicit.rs` cannot call `is_wiki_page_of` as it stands, move the rule to a place both can reach, and say why in the report.
- [ ] Step 4: Run the three suites and the gates. Expected: all green.

### Task 2: Shared path rules and the declaration name

Files:
- Modify: `core/src/nfs/vault_path.rs` or wherever `VaultPath` is defined (two new methods with doc comments and unit tests)
- Modify: `core/src/vault_wiki.rs` (`moved_by_folder` about line 1372, `holds_sources` in `folder_source_candidates`, the sources check in `check_regroup`)
- Modify: `core/src/vault_wiki_index.rs` (the `within` closure of `affected_folders`)
- Modify: `tui/src/logic/file_ops.rs` (`relocated` about line 126, `path_at_or_below`)
- Modify: `core/src/nfs/wiki_declaration.rs` (a public constant for `.kimun/wiki.toml`), and the places that spell it: `vault_wiki.rs` about lines 33 and 1219, `tui/src/logic/file_ops.rs` about line 209

- [ ] Step 1: Write unit tests for the two `VaultPath` methods. Cover a path equal to the folder, a path below it and a sibling with a longer name (`/wiki2`). Also cover a different case, a moved note and a moved folder.
- [ ] Step 2: Run them. Expected: they fail.
- [ ] Step 3: Add the methods. Replace every copy with a call. Grep core and the TUI for other copies of the same two patterns, and replace those too. List each replaced site in the report.
- [ ] Step 4: Run the three suites and the gates. Expected: all green, with the same counts apart from the new unit tests.

### Task 3: Module boundaries and names

Files:
- Create: `core/src/vault_wiki_moves.rs` (the move code of `vault_wiki.rs`: about lines 707 to 895 and 1372 to 1446, including `source_citing_pages`, `folder_source_candidates`, `folder_source_rewrites`, `checked_declaration_move` and `write_moved_declaration`)
- Modify: `core/src/vault_wiki.rs` (its module doc lists what it holds now)
- Modify: `core/src/wiki.rs`, `core/src/wiki_okf.rs`, `core/src/nfs/wiki_declaration.rs` (pure helpers move here: `is_wiki_page_of`, `group_folder_of`, `is_group_page` next to `group_page_path`, `cut_text` and `value_of`. `declaration_after_move` becomes a `WikiDeclaration` method. `WikiDeclarationKey` moves next to `WikiDeclaration`.)
- Modify: `core/src/vault_wiki_index.rs` (renames: `write_index_files`, `check_index_files`, `planned_index_files`, `stray_index_files` use "index note" instead of "index file", in names and doc comments)
- Modify: `core/src/wiki_okf.rs` (`OkfSource` becomes `SourceEntry`)
- Modify, documentation only:
  - `vault_wiki_index.rs`: the doc comment of `wiki_refresh_index` says that it lists pages from the search index, but the check walks the disk. An outside edit can then give a false `stale_index` finding, which `wiki index` clears.
  - `wiki_okf.rs`: the doc comment of `move_sources` says that a note move rewrites `resource` paths in any vault, while a folder move needs a wiki declaration.
  - the place that reads the implicit properties (`lib.rs` or near it): a doc comment says that core reads them at vault open. A declaration that follows a move, or `wiki_configure`, leaves `kind` stale. It stays stale until the vault opens again.
  - `vault_wiki.rs` about line 255: make sure that the comment "An agent writes `updated`" still holds. Correct it where it does not.

- [ ] Step 1: Run the three suites and record the counts.
- [ ] Step 2: Move and rename. Do not change any logic. Keep each moved function's body as it was.
- [ ] Step 3: Run the three suites and the gates. Expected: the same counts as Step 1, all green.

### Task 4: User docs, skill and glossary

Files:
- Modify: `CONTEXT.md` (about line 600: a source rename and a folder move also rewrite `resource` paths, and the declaration follows a move)
- Modify: `skills/kimun-wiki/SKILL.md` and its byte-identical copy `tui/src/cli/commands/skill/kimun-wiki.md` (about line 66: match the entry's line exactly as it is written, quotes included. Kimün writes values in quotes each time it rewrites a `sources` list.)
- Modify: `docs/content/using-kimun/wiki.md`:
  - name wiki files in lower case. Index links and `resource` paths use lower case, and other tools on a case-sensitive disk need the exact name.
  - the init example about line 58 puts the sources outside the wiki folder. Change it to `--sources notes/wiki/raw`, or say that `wiki check` then reports `sources_outside_wiki`.
  - a rename of a source file (a PDF or image) also rewrites the pages that cite it.
  - core backs up an `index.md` that Kimün did not write before an index run replaces or removes it.
- Modify: `design/adr/0068-a-wiki-is-declared-in-the-vault-as-strict-toml-and-a-visible-schema-note.md` (a dated amendment `## Amendment, 2026-12-03: review fixes` with decisions 1 to 3 in short form, pointing to this plan)

- [ ] Step 1: Make the edits. Keep the two skill files byte-identical (`cmp`).
- [ ] Step 2: Run every gate. Report each result and the test counts of each crate.
- [ ] Step 3: Write the hand check for the owner in the final report. Rename a cited PDF in the TUI file tree and run `kimun wiki check`. Put a hand-written `index.md` in a wiki folder, run `kimun wiki index`, and find its backup.
