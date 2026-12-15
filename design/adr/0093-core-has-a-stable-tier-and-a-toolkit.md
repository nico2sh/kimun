# 0093. Core has a stable tier and a toolkit

Date: 2026-12-15

## Status

Accepted on 2026-12-15. This is candidate 5 of the architecture review of 2026-12-14 on the split between core and the frontends. Plan: `design/plans/2026-12-15-core-public-tiers-plan.md`. Amends `design/adr/0044-filesystem-operations-live-in-nfs-and-system.md`.

## Context

The goal of core is a standalone library. An nvim plugin, a web app or any other program can build a note vault on it. Core is published on crates.io, so each public item is a promise to callers outside Kimün.

A census of the public API on 2026-12-15 found these facts:

1. Core has 324 public items and 130 public `NoteVault` methods. About 70 items are never named by the TUI or the GUI. Some of them still appear in public signatures.
2. A large part of the surface is shaped for Kimün's own screens, not for a vault library. Examples are the editor line scanner `note::scan` and the char spans of links. Others are the query token spans for syntax coloring, the facet view layout, and the image embeds with their cache.
3. `system` holds the TUI's updater and installer helpers: `make_executable`, `exe_name_for`, `swap_files` and `install_files`. None of them touches vault content.
4. Few outside crates appear in signatures. chrono dates appear in about ten places, and `TagPlacement::step` takes a `pulldown_cmark::Event`. About 40 types derive serde traits.
5. All 55 public enums are exhaustive, so a new variant breaks every caller that matches on the enum. 80 structs have only public fields.
6. Several free functions duplicate `NoteVault` methods, for example `read_pinned_notes`, `read_saved_searches` and `read_wiki_declaration`. No frontend calls most of them.

Most of the screen-shaped code is also used by stable code inside core. For example, the search parser runs on the query lexer, the indexer uses the `scan` helpers, and `NoteVault::toggle_task` calls `note::toggle_task`.

## Decision

1. Core has two tiers. The stable tier is the vault library. The toolkit tier holds what Kimün's own apps need to draw and edit note text.
2. The toolkit is the public module `kimun_core::toolkit`, behind the cargo feature `toolkit`. The feature is off by default. The TUI and the GUI each turn it on in their own `Cargo.toml`. The docs of the module say that it can change in any release.
3. docs.rs builds core with the `toolkit` feature and labels each toolkit item with the feature it needs.
4. Where only the frontends use a module, the feature removes the module from the build. This applies to the facet view and the facet family, the image embeds and `ImageCache`, and `query_token_spans`, `query_token_at` and `query_has_unterminated_quote`. All other toolkit code compiles always, and the feature only adds its public re-exports.
5. The toolkit holds these items:
   - The `note::scan` module, as `toolkit::scan`.
   - The editor helpers in `note`: `toggle_task`, the link and wikilink char spans, `wikilink_target_spans`, `footnote_marker_spans` and `heading_display_text`.
   - The query lexer for coloring and the cursor: `lex_query`, `QueryToken`, `QueryField`, `query_token_at`, `query_token_spans`, `query_has_unterminated_quote` and `expand_bare_note_prefixes`.
   - The facet view and the facet family, with `NoteFacets` and `note_facets`.
   - The image embed functions and `ImageCache`.
   - `markdown_attachment` and `NoteTarget::from_span`.
6. These items stay stable: `BREADCRUMB_SEP`, `CATALOGUE_DESCRIPTION_CHARS`, `path_to_string`, `home_relative`, `HOST`, `Host`, and the query building helpers `strip_order_directive`, `with_order_directive`, `label_query_term` and `quote_query_term`.
7. No stable signature names a toolkit item.
8. If no frontend uses a public item, no public signature names it, and it is not a vault operation, the item becomes `pub(crate)`. Unused vault operations, for example `rename_directory`, `delete_directory`, `rename_attachment`, `browse_vault` and `vault_id`, stay public, because a new app needs them.
9. chrono stays in the API. Core re-exports it as `kimun_core::chrono`, so a caller can use the same version. `TagPlacement::step` becomes `pub(crate)`. The serde derives stay, because apps store core values such as `WorkspaceRegistry` in their own files.
10. `VaultError`, `FSError` and `DBError` get `#[non_exhaustive]`. The data enums and the structs with public fields stay as they are.
11. The crate root stays flat. Only the toolkit items move into their module. The root docs group the items by topic.
12. `make_executable`, `exe_name_for`, `swap_files`, `FileSwap` and `SwapContent` move into the TUI, in `tui/src/update/`. The TUI swap renames through `kimun_core::system::move_file`, which already waits out a Windows file lock, so the lock rule stays private to core. `check-host-fs.py` exempts `tui/src/update/`, as it exempts `gui/src/bundle/`, because `make_executable` calls `std::fs::set_permissions`.
13. `install_files` and `FolderInstall` move into the TUI, next to the `skill` command, which is their only caller.
14. CI keeps a checked-in snapshot of the stable public API, which is core with no features. The snapshot is made with `cargo public-api`. If the code and the snapshot differ, the check fails, so each change to the stable API shows in the diff of the pull request.
15. CI builds, tests and runs clippy on core with no features and with all features.
16. The change ships in 0.13, which is already a breaking release.

## Considered options

- Hide the toolkit only behind a module, with no feature. Rejected by the owner: an app on the stable tier still compiles the frontend-only code and sees it in its docs.
- Move the toolkit into the TUI crate. Rejected: a third app then has to link the TUI crate, which candidates 1 to 3 of the review removed.
- Keep the updater helpers in core, in the toolkit. Rejected by the owner: they are TUI work and not vault management. The `CLAUDE.md` rule on frontend-specific file work places them in the frontend.
- Wrap chrono in our own date types. Rejected: it costs a lot and gives a caller nothing.
- `#[non_exhaustive]` on every public enum. Rejected: the frontends lose the compile error that tells them to handle a new note type, action or wiki rule. Core is at 0.x, so a minor release can break callers anyway.
- Sort the root re-exports into public domain modules such as `search`, `wiki` and `cards`. Rejected: hundreds of import lines change in the TUI and the GUI, and good root docs give the same help.
- `cargo semver-checks` in place of the snapshot. Rejected: it finds breaking changes against the last release, but it does not find growth of the API, which is the problem here.

## Consequences

- An app on the stable tier compiles less code, and its docs show only the vault library.
- The TUI and the GUI change import paths for the toolkit items. They add a catch-all arm where they match on the three error enums.
- A new public item in the stable tier needs a deliberate update of the snapshot.
- The TUI owns its updater code again, with an exemption in `check-host-fs.py` for one folder.
- The snapshot job needs a nightly toolchain, because `cargo public-api` reads rustdoc JSON.
- `CONTEXT.md` gets the term Toolkit.

## Amendment, 2026-12-15: facts found during the build

The decision stands. The build found these facts, which change the details of some rules.

1. Rule 4: the feature removes more code than the rule lists. With the feature off, much of the toolkit code had no caller in core and was dead code. So that code is gated too. Examples are `expand_bare_note_prefixes`, the `container_prefix` module, the link spans, `Footnotes` and `PlacedTags`. Code that stable code uses still compiles always.
2. Rules 5 and 9: the TUI calls `TagPlacement::step`, so `step` stays public. Instead, `TagPlacement` moves into the toolkit, at `toolkit::TagPlacement` and `toolkit::scan::TagPlacement`. So `pulldown_cmark` still leaves the stable tier.
3. Rule 8: `write_wiki_declaration` stays public, because a TUI integration test writes a declaration with no open vault. `NoteVault::wiki_configure` needs an open vault and creates folders.
4. Rule 8: items that only core tests use become `#[cfg(test)] pub(crate)` and are not deleted. Examples are `restore_backup`, `note_tags` and `wikilink_targets`.
5. Rule 8: `PropertyOp::sql` becomes `pub(crate)`. It returns an SQL operator, and no frontend calls it.
6. Rule 12: a failed swap rename now names the file that `move_file` moves, for example `<target>.new`, and not the target.
7. Rule 14: the snapshot command is `cargo +nightly-2026-11-21 public-api -p kimun_core --no-default-features -ss`, with cargo-public-api 0.53.0. CI pins both versions, because a newer version can print the list differently. A dependency update can also change the paths in the snapshot. In both cases, you run the command again and commit the new file.
8. Rule 15: CI also runs the core doctests with the feature on, because the test runner of the workspace skips doctests.
