# 0089. Core opens a workspace

Date: 2026-12-14

## Status

Accepted on 2026-12-14. This is candidate 1 of the architecture review of 2026-12-14 on the split between core and the frontends. The goal of that review is a core that any app can build a note vault on. Examples are an nvim plugin backend and a web server. Plan: `design/plans/2026-12-14-core-opens-a-workspace-plan.md`.

## Context

A **Workspace** was the TUI's unit. Core knew only `VaultConfig`: a root directory, an optional Index file, and two booleans, `backup` and `protect_sources`. Everything else that opening a workspace needs was in the `kimun-notes` crate:

1. The Workspace entry (`WorkspaceEntry` in `tui/src/settings/workspace_config.rs`). It holds the path as written, an optional resolved path, the inbox, the quick-note folder and the file key.
2. The location of a workspace's Index file (`AppSettings::index_for` in `tui/src/settings/mod.rs`). The location is the cache directory plus the entry's file key.
3. The inbox. Core sets `/inbox`, and a caller changes it after the vault opens with `set_inbox_path`.

Seven production call sites in `kimun-notes` repeat these steps: `logic/startup.rs` (used by the TUI and the GUI), `cli/mod.rs`, `cli/helpers.rs`, `cli/commands/workspace.rs` (two), `logic/preferences.rs` (two, through a local `vault_config` helper) and `logic/wiki_settings.rs` (three). Only startup and the CLI set the inbox. The others do not need it, but nothing makes that visible.

A third app must link `kimun-notes`, with ratatui, crossterm and nvim-rs, or copy these steps.

Two more facts shaped the decision:

- If `VaultConfig` names no Index file, core writes `kimun.sqlite` into the notes folder. That folder is often synced or kept in git. In production, only `reindex_target` with an empty workspace name reaches this default.
- In production, `backup` and `protect_sources` are always set together. Both are on for the CLI and MCP and off for the TUI and GUI. The pair encodes one fact, who edits. CONTEXT.md already names one side of it, the **Automated edit**.

## Decision

1. Core owns the Workspace entry, in a new module `workspace`. The entry is the serde form as written in `config.toml`. One step resolves it against a base directory into a resolved Workspace: a name, a `SystemPath` root, an inbox `VaultPath`, a quick-note `VaultPath` and a file key. Only a resolved Workspace can open. The legacy field `last_paths` stays in the TUI's config migration.
2. A resolved Workspace opens into a `NoteVault`, given a cache directory and an **Edit origin**. The cache directory is an argument, because core cannot read it from `config.toml` yet. A third app without a `config.toml` can pass core's App directory. Opening returns `Result<NoteVault, VaultError>`. "No current workspace" stays in the TUI, because it is a question about the list of workspaces.
3. Opening a bare directory stays as `NoteVault::new(VaultConfig)`. The Workspace open is built on it. `VaultConfig` takes the root, a required Index file and a required Edit origin, and it carries the inbox. The legacy in-folder default and `set_inbox_path` go away.
4. An **Edit origin** replaces the two booleans. It has no default:
   - `EditOrigin::Person`: a human edits through an app that shows the note, such as the TUI, the GUI or an nvim plugin. Edits take no backup, because the editor keeps its own undo history. Edits can change the wiki's protected sources.
   - `EditOrigin::Automated`: a program makes the edits without a human looking at each one, such as the CLI, the MCP server or a script. Every overwrite, replace, delete and link rewrite of a rename or move takes a backup first. Edits cannot change an existing note, folder or attachment in the wiki's protected sources.
5. The short-lived vaults also open the Workspace, with `EditOrigin::Person`. This covers Preferences reindex, the load, apply and setup of the Wiki section in Preferences, and `kimun workspace init` and `reindex`. The local `vault_config` helper in `logic/preferences.rs` goes away.
6. The quick-note folder is data on the Workspace. The vault does not use it. Resolving a relative note path against it stays in the CLI until a second caller needs the rule.
7. The list of workspaces, the current-workspace pointer, the cache directory setting and config migration stay in the TUI. They are candidate 2 of the same review.
8. The tests move with the rules. Core tests open a temporary Workspace. They assert where the Index file lands, which inbox the vault uses, and what each Edit origin does. The TUI keeps the tests that `try_open_vault` picks the current workspace and maps a failure to `VaultOpen::Failed`.
9. This ships as one breaking release of core, 0.12 to 0.13. The format of `config.toml` does not change. A release note tells library users what replaced each removed item.

## Considered options

- Core takes a root, an Index file and an inbox, and the entry stays in the TUI. Rejected: that is `VaultConfig` with one more field. The module stays shallow, and a third app still cannot open the user's workspaces.
- Core owns only the resolved Workspace, and the TOML struct stays in the TUI. Rejected: a third app that reads `config.toml` must then copy the schema, and candidate 2 must move the struct anyway.
- Keep `backup` and `protect_sources` as two booleans. Rejected: production never sets them apart. With two booleans, a new frontend can turn on one and forget the other.
- Default the Edit origin to `Person`. Rejected: a script that forgets the argument gets no backups and no warning.
- Keep the Index file inside the notes folder as the default. Rejected: with that default, a third app writes a database into a synced or versioned notes folder by accident.
- Put the open on `NoteVault` as another method. Rejected: `NoteVault` already has 144 public methods. The Workspace rules belong together in one module that is tested on its own.

## Consequences

- CONTEXT.md now calls the Workspace core's unit and defines Edit origin.
- ADR-0049 decision 6 (one `config.toml` read through `AppSettings`) is amended. The file stays one file, but core owns the Workspace entries in it.
- Every caller of `VaultConfig::new` changes, including about 30 tests in `kimun-notes`. Each test now names an Index file and an Edit origin.
- `IndexFile::legacy_in_workspace` has no production caller. If config migration needs it to find old index files, it stays. Otherwise it goes.
- The History file and the Session file stay in the TUI. They keep using the entry's file key, which they now read from the core type.
