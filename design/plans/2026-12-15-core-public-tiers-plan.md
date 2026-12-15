# Core has a stable tier and a toolkit: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: the public API of `kimun_core` is a small stable vault library. The code for Kimün's own screens is in `kimun_core::toolkit`, behind the feature `toolkit`. The TUI updater code lives in the TUI. CI stops the stable API from growing by accident.

Architecture: Task 1 hides what no caller needs and fixes three API details. Task 2 moves the updater and installer helpers into the TUI. Task 3 adds the `toolkit` feature and module and moves the screen-shaped items into it. Task 4 adds the API snapshot and the feature checks to CI and updates the docs.

Tech stack: Rust 2021 workspace (`core`, `tui`, `gui`). New tool: `cargo-public-api`, which reads rustdoc JSON and needs a nightly toolchain. Install it locally with `cargo install cargo-public-api --locked`.

Spec: `design/adr/0093-core-has-a-stable-tier-and-a-toolkit.md`. Read it with this plan. The term Toolkit is in `CONTEXT.md`.

## Global constraints

- No behavior changes. Every function keeps its body. Only visibility, module paths, feature gates and the location of the updater code change.
- No stable signature names a toolkit item (ADR rule 7). With the feature off, core builds with no warnings.
- Unused vault operations on `NoteVault` stay public (ADR rule 8).
- All `std::fs` calls in core stay in `nfs` or `system` (CLAUDE.md). In the TUI, only `tui/src/update/` gets the new exemption in `check-host-fs.py`.
- The GUI turns on `toolkit` in `gui/Cargo.toml` itself. It must not rely on the TUI to turn it on.
- Keep `kimun_core` at version 0.13.0. The tests use the existing helpers of each crate.
- The owner commits. Each task ends at a commit point: stop there, report the result, and give the suggested message.
- Run tests as `rtk proxy cargo test …` and clippy as `rtk proxy cargo clippy …`, and read the summary line. TUI tests run with `-p kimun-notes --lib`. GUI tests run with `-p kimun-gui --bin kimun-gui`, never `--lib`.

## Review focus

1. With the feature off, an app sees no toolkit item and no stable signature mentions one. Task 3 pins this with a build of core with `--no-default-features` and clippy `-D warnings`, and Task 4 with the snapshot.
2. A Windows virus scanner holds a new binary open for a moment during a self-update. The TUI swap must still wait out the lock. Task 2 pins this by renaming through `kimun_core::system::move_file`, which retries while the file is locked. The swap tests that make a rename fail move with the code.
3. A frontend match on `VaultError`, `FSError` or `DBError` still handles every variant that it handled before. The catch-all arm that Task 1 adds must not swallow a variant that had its own arm.
4. The GUI builds on its own with the feature on: `rtk proxy cargo build -p kimun-gui` must pass after Task 3.

---

### Task 1: hide what no caller needs

Files:
- Modify: `core/src/lib.rs`, `core/src/wiki.rs`, `core/src/error.rs`, `core/src/note/tag_placement.rs`, the modules under `core/src/nfs/`, `core/src/system/mod.rs`, `core/src/note/mod.rs`
- Modify: the TUI and GUI files that match on the three error enums

Rule (ADR rule 8): if no frontend uses a public item, no public signature names it, and it is not a vault operation, the item becomes `pub(crate)`. Check each candidate with `rg` over `tui/` and `gui/`, and over the public signatures of core, before you change it.

Candidates from the census of 2026-12-15:
- The wiki path helpers `group_page_path`, `regroup_target`, `source_slug` and `split_parent_target` (`core/src/wiki.rs`).
- `MAX_CONFLICT_ATTEMPTS` (`core/src/lib.rs`), `OVERVIEW_SAMPLE_TITLES`, `JOURNAL_DATE_SOURCE`, `ANSWER_PAGE_TYPE`, `DEFAULT_ASSETS_PATH` and `DEFAULT_INBOX_PATH`.
- The free functions that duplicate `NoteVault` methods. In `nfs::pinned_notes`, these are `read_pinned_notes`, `edit`, `toggle`, `move_by` and `move_entry`, and the four `on_*` functions. The others are `read_saved_searches`, `write_saved_searches`, `read_wiki_declaration`, `read_or_create_vault_id` and `restore_backup`. `write_pinned_notes` stays, because the GUI calls it. `write_wiki_declaration` is used only in TUI tests: change those tests to the `NoteVault` method, then hide it.
- The `PROP_*` constants and `DEFAULT_REQUIRED_PROPERTIES` in `nfs::wiki_declaration`.
- The filename internals `has_invalid_leading_dots`, `is_disallowed_char` and `is_windows_reserved`, and `nfs::with_note_extension`.
- `system::app_dir_under`, `system::is_locked_for` and `system::is_cross_device_for`. They take a `Host` only for tests inside core.
- In `note`: `in_view_count_collection`, `normalize_host`, `note_link_targets`, `note_tags` and `wikilink_targets`.
- A public submodule of `nfs` whose items are all re-exported at the crate root, or are now hidden, becomes a private module. An example is `nfs::vault_id`, whose `VaultId` stays at the root.

A type that a public signature returns or takes stays public, even when no frontend names it. Examples are `DirectoryDetails`, `FusedHit`, `QueryTokenSpan` and `AppliedAction`.

- [ ] Step 1: Hide each candidate that passes the rule. Run `rtk proxy cargo build --workspace` and `rtk proxy cargo clippy -p kimun_core --all-targets -- -D warnings`. A `dead_code` warning means that the item was only public, not used. If nothing in core uses it, delete it and report it.
- [ ] Step 2: Add `pub use chrono;` at the crate root, with a doc line that says that the dates in the API are chrono types.
- [ ] Step 3: Make `TagPlacement::step` `pub(crate)`. Check that no frontend calls it.
- [ ] Step 4: Add `#[non_exhaustive]` to `VaultError`, `FSError` and `DBError`. Build the workspace. Some matches in `tui/` and `gui/` now fail. Give each one a catch-all arm that does what the match did for unknown errors before, for example show the message. Keep every arm that existed.
- [ ] Step 5: Run the core, TUI and GUI tests and clippy on the workspace with `-D warnings`.

Commit point. Suggested message: `refactor(core)!: hide public items that no caller needs`.

---

### Task 2: the TUI updater leaves core

Files:
- Move: `core/src/system/file_swap.rs` to `tui/src/update/file_swap.rs`
- Move: `core/src/system/folder_install.rs` to the TUI, next to `tui/src/cli/commands/skill.rs`
- Modify: `core/src/system/mod.rs` (remove `make_executable`, `exe_name_for`, the re-exports of `file_swap` and `folder_install`, and their tests in `core/src/system/tests.rs`)
- Modify: `tui/src/update/` (add `make_executable` and `exe_name_for`), the call sites in `tui/src/update/apply.rs`, `owned.rs`, `channel.rs`, `package.rs`, `platform.rs`, and `tui/src/cli/commands/skill.rs`
- Modify: `.github/scripts/check-host-fs.py`

- [ ] Step 1: Move `make_executable` and `exe_name_for` into `tui/src/update/`. `exe_name_for` keeps its `Host` argument and reads `kimun_core::system::HOST` at the call sites. Move the test `make_executable_is_ok_on_every_host` with it.
- [ ] Step 2: Move `file_swap.rs` into `tui/src/update/`. Replace the private `rename_waiting` with a rename through `kimun_core::system::move_file`. Every swap rename stays inside one folder, so the cross-volume fallback of `move_file` never runs. Use `kimun_core::system::remove_file` and `replace_atomically` as before. Map errors to the error type that the TUI updater already uses. If the constructors of `SystemError` are public, you can keep `SystemError`. Do not make a private core constructor public just for this move. Move the tests, including the ones that use the `swap_files_with` seam to make a rename fail.
- [ ] Step 3: Move `folder_install.rs` next to the `skill` command, with its tests. It uses only `replace_atomically`, `symlink_metadata` and reads, so it passes `check-host-fs.py` without an exemption.
- [ ] Step 4: In `check-host-fs.py`, add `TUI_EXEMPT = ("tui/src/update/",)`, applied the way `GUI_EXEMPT` is. Give it a comment that names ADR 0093 and says why: the TUI replaces its own binaries, host-scoped and with no vault content. Run `python3 .github/scripts/check-host-fs.py` and the script tests in `.github/scripts/`.
- [ ] Step 5: Run the core and TUI tests, `rtk proxy cargo build --workspace`, and clippy on the workspace with `-D warnings`.

Commit point. Suggested message: `refactor!: the TUI owns its updater and skill installer`.

---

### Task 3: the toolkit feature and module

Files:
- Modify: `core/Cargo.toml` (feature `toolkit`, docs.rs metadata), `tui/Cargo.toml`, `gui/Cargo.toml`
- Create: `core/src/toolkit.rs`
- Modify: `core/src/lib.rs`, `core/src/note/mod.rs`, `core/src/index/mod.rs` or wherever the query re-exports live, and the modules of the facet family and the image embeds
- Modify: the TUI and GUI imports of every item that moves

- [ ] Step 1: Add `toolkit = []` to `[features]` in `core/Cargo.toml`, with a comment that names ADR 0093. Add `features = ["toolkit"]` to `kimun_core` in `tui/Cargo.toml` and in `gui/Cargo.toml`. Add this metadata to `core/Cargo.toml`:

```toml
[package.metadata.docs.rs]
features = ["toolkit"]
rustdoc-args = ["--cfg", "docsrs"]
```

And add `#![cfg_attr(docsrs, feature(doc_cfg))]` to `core/src/lib.rs`.

- [ ] Step 2: Create `core/src/toolkit.rs`, declared in `lib.rs` as `#[cfg(feature = "toolkit")] pub mod toolkit;` with `#[cfg_attr(docsrs, doc(cfg(feature = "toolkit")))]`. The module docs say: the toolkit is for Kimün's own apps, it is not part of the stable API, and it can change in any release. The module re-exports the members of ADR rule 5. `note::scan` is re-exported as `toolkit::scan`. The other members are flat in `toolkit`.
- [ ] Step 3: Remove the members from their stable paths. `note::scan` becomes `pub(crate) mod scan`. The editor helpers, the query lexer items and the other members become `pub(crate)` at their old place and leave the root re-exports.
- [ ] Step 4: Gate the frontend-only code with `#[cfg(feature = "toolkit")]` on the module or item: the facet view and facet family modules, the image embed module and `ImageCache`, and `query_token_spans`, `query_token_at` and `query_has_unterminated_quote`. Before you gate a module, check with `rg` that no stable code in core uses it. If stable code uses part of it, gate only the parts that only the frontends use, and report the split.
- [ ] Step 5: Check ADR rule 7. `rtk proxy cargo clippy -p kimun_core --no-default-features --all-targets -- -D warnings` must pass. Then run the same with `--all-features`. A `dead_code` warning with the feature off means that the item is used only by the toolkit: gate it too.
- [ ] Step 6: Update the imports in `tui/` and `gui/` to `kimun_core::toolkit::…`. Run `rtk proxy cargo build -p kimun-gui` on its own. Then run the core tests in both feature sets, the TUI tests and the GUI tests. Then run the workspace clippy with `-D warnings`.

Commit point. Suggested message: `feat(core)!: screen helpers move into the toolkit feature`.

---

### Task 4: the API snapshot, the feature checks, and the docs

Files:
- Create: `core/public-api.txt`
- Modify: `.github/workflows/check.yml`
- Modify: `core/README.md`, the crate docs in `core/src/lib.rs`

- [ ] Step 1: Generate the snapshot of the stable tier with `cargo +nightly public-api -p kimun_core --simplified > core/public-api.txt`, with no features. Read it. It must contain no toolkit item. If it does, go back to Task 3.
- [ ] Step 2: Add a CI job that installs a nightly toolchain and `cargo-public-api` and generates the snapshot the same way. If the result differs from `core/public-api.txt`, the job shows the diff and fails. The failure message says: if the change is wanted, run the command and commit the new snapshot. Read `check.yml` first and follow how the other jobs install tools and cache.
- [ ] Step 3: Add CI steps that run `cargo clippy -p kimun_core --no-default-features --all-targets -- -D warnings` and `cargo test -p kimun_core --no-default-features`. Keep the existing all-features runs.
- [ ] Step 4: In `core/README.md`, add a section "Stable API and toolkit". It says that the stable tier is the vault library. It says that the toolkit is behind the `toolkit` feature for Kimün's own apps and can change in any release. Give the line to turn it on. If the README mentions the updater or installer helpers, remove the mention.
- [ ] Step 5: Group the crate docs in `lib.rs` by topic: opening a vault, notes, search, links and labels, wiki, cards, errors, and paths. Mention the toolkit feature there too.
- [ ] Step 6: Run every CI check script. Run the core tests with no features and with all features, then the TUI and GUI tests. Run the workspace clippy, `cargo doc -p kimun_core --no-deps` and `cargo fmt --all --check`.

Commit point. Suggested message: `ci(core): snapshot the stable API and check both feature sets`.
