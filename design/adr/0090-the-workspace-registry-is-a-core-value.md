# 0090. The Workspace registry is a core value

Date: 2026-12-14

## Status

Accepted on 2026-12-14. This is candidate 2 of the architecture review of 2026-12-14 on the split between core and the frontends. It follows `design/adr/0089-core-opens-a-workspace.md`. Plan: `design/plans/2026-12-14-workspace-registry-plan.md`.

## Context

After ADR-0089, core owns one Workspace entry and opens it. The list of entries and the current-workspace pointer stay in the `kimun-notes` crate, in `WorkspaceConfig` (`tui/src/settings/workspace_config.rs`). The rules for that list are in four places, and the places disagree:

1. `WorkspaceConfig::add_workspace` checks the name with `validate_filename`. It does not trim the name or make it lowercase.
2. `kimun workspace init` and `rename` make the name lowercase but do not trim it.
3. `logic/preferences.rs` trims the name, makes it lowercase, and checks for an empty name and for a name that is in use.
4. `WorkspaceConfig::rename_workspace` replaces an existing workspace that has the new name. Only the CLI and Preferences check for that case before the call.

The rule that the current workspace cannot be removed is in the CLI and in Preferences, each with its own error text. The repair of a current pointer that names a missing workspace is in the configuration migration.

Callers also change the list fields directly. The TUI and the GUI each keep a copy of the configuration in memory and write the whole copy to `config.toml`. So the TUI and the GUI lose each other's workspace changes. ADR-0049 accepts this loss. An nvim plugin that runs beside the TUI makes it common.

A third app that wants the same list rules must link `kimun-notes` or copy them.

## Decision

1. Core owns the **Workspace registry** as a plain value, `kimun_core::workspace::WorkspaceRegistry`. It holds the Workspace entries by name and the current-workspace pointer. It derives serde `Serialize` and `Deserialize`, which are free of any file format.
2. Core never reads or writes the registry to storage. Each app picks the file, the format and the place. Kimün keeps the registry in `config.toml` in the same layout as before: `current_workspace` in `[global]` and the entries in `[workspaces.<name>]`. `WorkspaceRegistry::from_parts` lets an app with its own layout build the value.
3. The registry offers five operations: add, rename, remove, switch and set path. Each operation returns a typed `RegistryError`. The operations enforce these rules:
   - A name is trimmed and made lowercase. It must not be empty, and it must pass `validate_filename`.
   - A new name must not be in use. This applies to add and to rename.
   - The first workspace that is added becomes the current workspace.
   - The current workspace cannot be removed. The app must switch first.
   - Switch and set path refuse a name that is not in the registry.
4. Core makes the file key for a new workspace. The key is twelve hex characters from a random UUID, and core makes sure that no other entry uses it. Existing keys never change, so no file moves.
5. Removal is two steps. `WorkspaceRegistry::remove` changes only the value and returns the removed entry. The app saves the registry first. Then it deletes the Index file through `IndexFile::remove`, and its own History and Session files, from the entry's file key.
6. The cache directory is not part of the registry. As ADR-0089 decides, each app passes it to open a Workspace.
7. `WorkspaceRegistry::repair_current` replaces the configuration migration's repair. If the pointer names a missing workspace, it moves to the first name in order, or it becomes empty when there are no entries.
8. Kimün applies each registry change at once. One helper in the TUI lib reads `config.toml` again, applies the change, and writes the file. The TUI and the GUI both use it. A save of the whole configuration takes the registry from the file on disk, the same way it keeps the `[gui]` table (ADR-0050).
9. TUI Preferences applies a workspace change at once, as GUI Preferences does. A change to the current workspace's folder indexes the new folder first and then writes the change, in the same order as the GUI. Save and Discard no longer cover workspace changes.
10. The CLI and the MCP server keep using the current workspace. A `--workspace` flag is a separate feature. `WorkspaceRegistry::get` makes it easy to add later.

## Considered options

- Core edits its own keys in `config.toml` with `toml_edit`. Rejected: core then owns a file and a format. An nvim plugin or a web app keeps its data in its own store, and core must not decide that store.
- A separate `workspaces.toml` that core owns. Rejected for the same reason. It also needs a migration, and an older kimün sees no workspaces after the move.
- A storage trait that each app implements, with core running the read, change and write loop. Rejected: one trait method pair adds a seam with one real adapter today. A plain value plus one helper in kimün covers the need.
- Keep staging workspace changes in TUI Preferences until Save. Rejected: a registry change is written at once, so staging has no purpose. Staging also causes a bug: Discard brings back a removed entry whose Index file is already gone.
- Keep the SHA-256 file key. Rejected: core needs no new dependency for a random key. The old key explained its own value, but no code uses that.

## Consequences

- CONTEXT.md defines the Workspace registry.
- ADR-0049 is amended: the TUI and the GUI no longer lose each other's workspace changes. Last-writer-wins applies only to the other keys.
- `WorkspaceConfig` keeps its on-disk layout but wraps a `WorkspaceRegistry`. The fields `update_check` and `mouse` stay in kimün. Every caller that changed `workspaces` or `global.current_workspace` directly goes through a registry operation.
- `AppSettings::clear_workspace` goes away. It removed the current entry, against rule 3, and only tests called it.
- `logic::preferences::save_plan` and `SavePlan` stay for the GUI. Another kimün can move the folder of the GUI's open workspace while its Preferences are open. A later Save then indexes the new folder first.
- There is no file lock. Two writes within a few milliseconds of each other can still lose one change.
- New cache files get a different name shape. Old keys stay as they are.
- Core 0.13 gains the registry as an addition, so this is not a second breaking change.
