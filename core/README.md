# kimun_core

[![crates.io](https://img.shields.io/crates/v/kimun_core.svg)](https://crates.io/crates/kimun_core)
[![docs.rs](https://img.shields.io/docsrs/kimun_core)](https://docs.rs/kimun_core)

Core library for [Kimün](https://github.com/nico2sh/kimun) for indexing and managing Obsidian-like Markdown vaults — note vault management, cross-platform filesystem abstraction, and SQLite-based indexing and search.

[API documentation on docs.rs](https://docs.rs/kimun_core)

## Usage

```toml
[dependencies]
kimun_core = "0.13"
```

## Overview

The library revolves around `NoteVault`, the main entry point. A vault is a directory of Markdown files. `kimun_core` maintains a SQLite index for fast search and metadata queries. The index uses SQLite through rusqlite, and no SQLite type appears in the API. The index lives in a file that the caller names. There is no default location. A good choice is a cache directory outside the notes folder, such as one under `kimun_core::system::app_dir()`.

```rust
use kimun_core::{EditOrigin, IndexFile, NoteVault, SystemPath, VaultConfig};
use kimun_core::nfs::VaultPath;

// Open a vault edited by a person. The index goes in a cache directory
// outside the notes folder.
let root = SystemPath::try_absolute("/path/to/notes")?;
let cache_dir = SystemPath::try_absolute("/path/to/cache")?;
let index = IndexFile::in_dir(&cache_dir, "notes");
let vault = NoteVault::new(VaultConfig::new(root, index, EditOrigin::Person)).await?;

// Or place the index outside the vault and open it for a script or an agent.
// `Automated` backs up a note before a destructive edit and refuses to change
// the sources folder that `.kimun/wiki.toml` declares.
let root = SystemPath::try_absolute("/path/to/notes")?;
let index = IndexFile::at(SystemPath::try_absolute("/path/to/cache/notes.kimuncache")?);
let vault = NoteVault::new(VaultConfig::new(root, index, EditOrigin::Automated)).await?;

// Validate and sync the index with the filesystem
vault.validate_and_init().await?;

// Work with notes
let path = VaultPath::new("/projects/ideas.md");
vault.create_note(&path, "# Ideas\n").await?;
let results = vault.search_notes("ideas").await?;
```

Two principles shape the API:

- **The filesystem is the source of truth.** The index is a rebuildable cache; search, backlinks, and suggestions are served from SQLite, but the Markdown files always win.
- **`VaultPath` everywhere.** All vault-internal paths use `VaultPath` — lowercase, `/`-separated, OS-agnostic. Raw `PathBuf` appears only for configuration values such as the workspace root.

### Any executor

Core runs on any async executor. It needs no tokio runtime: tokio, smol, gpui's own executor or a plain `futures_executor::block_on` all work. Core does its file and SQLite work on its own thread pool.

The threads of that pool end with the process. If your app exits during a save, the save can stop halfway. Await every save before the app exits.

### Stable API and toolkit

The stable tier is the vault library: opening a vault, notes, search, links and labels, the wiki, cards, errors and paths. It follows normal semver rules. The file `public-api.txt` in this folder lists every item of it, and CI fails when the public API of the code no longer matches that file.

The toolkit is a second tier for Kimün's own apps. It holds what an app needs to draw and edit note text. It lives behind the `toolkit` feature, which is off by default, and it can change in any release. Most callers do not need it. To turn it on:

```toml
kimun_core = { version = "0.13", features = ["toolkit"] }
```

### Open a Workspace

An app that keeps a `config.toml` of named workspaces does not build a `VaultConfig` itself. It reads a `WorkspaceEntry`, resolves it, and opens it.

```rust
use kimun_core::workspace::WorkspaceEntry;
use kimun_core::{EditOrigin, SystemPath};

let entry_toml = r#"
path = "notes"
created = "2026-01-01T00:00:00Z"
"#;
let mut entry: WorkspaceEntry = toml::from_str(entry_toml)?;

// Resolve a relative or `~` path against the folder of the config file.
let config_dir = SystemPath::try_absolute("/path/to/config")?;
entry.resolve_against(&config_dir);

// The name must be a valid filename: it names the index file.
let workspace = entry.workspace("notes")?;
let cache_dir = SystemPath::try_absolute("/path/to/cache")?;
let vault = workspace.open(&cache_dir, EditOrigin::Person).await?;
vault.validate_and_init().await?;
```

### Keep the Workspace registry

An app keeps a `WorkspaceRegistry` in its own store, in any format. The registry holds the names, the file keys and the current pointer, and refuses bad names.

```rust,ignore
let mut registry = WorkspaceRegistry::new();
registry.add("Notes", "/home/me/notes".into())?; // stored as "notes", now current
registry.resolve_against(&config_dir);
let vault = registry.current_workspace().unwrap()?.open(&cache_dir, EditOrigin::Person).await?;
```

## Key Types

### `NoteVault`

The main handle for all vault operations. Highlights:

| Area | Methods |
| --- | --- |
| Lifecycle | `new(VaultConfig)`, `validate_and_init()`, `recreate_index()`, `index_notes()` |
| Notes | `create_note`, `load_note`, `get_note_text`, `save_note`, `append_to_note`, `delete_note`, `quick_note` |
| Rename | `rename_note`, `rename_directory` — rewrites backlinks in other notes so links never break |
| Replace | `replace_in_note`, `preview_replace` — literal or regex, with dry-run |
| Search | `search_notes` (query DSL with labels, ordering, quoting — see `SearchTerms`), `get_backlinks` |
| Labels | `list_labels`, `label_counts`, `notes_with_label`, `suggest_tags_by_prefix` |
| Browse | `get_notes`, `get_all_notes`, `get_directories`, `browse_vault_stream` (entries as the walk finds them), `browse_vault` (collected) |
| Journal | `journal_entry`, `journal_path`, `inbox_path` |
| Attachments | `save_attachment`, `generate_attachment_path`, `default_attachments_path` |
| Saved searches | `list_saved_searches`, `save_search`, `delete_saved_search`, `rename_saved_search` |

A checked save refuses when another program changed the note. `load_note_versioned` gives the text and a `NoteVersion` (the hash of the bytes on disk). `save_note_checked(path, text, version)` writes only if the note still has that version and gives the new one. It refuses with `VaultError::NoteChanged` (other version) or `VaultError::NoteGone` (no file) and writes nothing. `NoteContentData::version()` gives the version after a plain `save_note`, and `VaultPath::conflict_copy()` gives the path for a copy of the person's text (`todo.md` becomes `todo-conflict.md`).

Mutating operations take per-note async locks internally, so concurrent in-process writers can't lose updates. With `EditOrigin::Automated`, destructive edits (save, delete, replace, rename) first copy the previous content to `<vault>/.kimun/backups/<YYYY-MM-DD>/`, retained for 30 days. `EditOrigin::Automated` also refuses to change the sources folder that `.kimun/wiki.toml` declares. `EditOrigin::Person` turns both off.

### `nfs` — Filesystem Abstraction

The module for file work inside a vault, addressed by `VaultPath`. The `system` module does the file work on the host: the app's own directories, path resolution and moves across volumes. These two modules are the only ones that touch the OS filesystem directly.

- **`VaultPath`** — a vault-relative path (always uses `/` as separator). Use this instead of raw `PathBuf` for all vault operations.
- **`NoteEntryData`** — a note (Markdown file) at a `VaultPath`; browse and listing methods return it paired with `NoteContentData`.
- **`DirectoryEntryData`** — a subdirectory at a `VaultPath`.

Other files in the vault are treated as attachments.

#### Path case handling

Vault files are often synced across operating systems (e.g. Linux and macOS) using tools like Syncthing, iCloud, or Git. macOS and Windows use case-insensitive filesystems by default, while Linux is case-sensitive. Without normalisation, a file created as `Projects/MyNote.md` on macOS and `projects/mynote.md` on Linux would be treated as two different files after syncing, corrupting the vault.

To keep vaults portable and consistent across all platforms, `VaultPath` always normalises path components to **lowercase**, regardless of the operating system. This means `/Projects/MyNote.md` and `/projects/mynote.md` are identical vault paths.

When performing disk I/O (reading, writing, deleting, renaming), the library resolves each path component **case-insensitively** against what is actually on disk. If a directory named `Journal/` exists on a case-sensitive filesystem (e.g. Linux), a vault path of `/journal/2024-01-01.md` will correctly resolve to `Journal/2024-01-01.md` instead of creating a duplicate `journal/` directory.

The resolution strategy:
1. Start from the vault root.
2. For each lowercase component, scan the parent directory for a case-insensitive match.
3. If a match exists, use the on-disk name for that component; otherwise use the lowercase name (for new files/directories being created).

Every file operation of the library does this resolution internally. A caller does not call it.

> **Recommendation:** Create files and directories through the Kimun library or app rather than directly on the filesystem. Kimun will most likely resolve externally created files with uppercase names correctly, but using the app ensures paths are normalised from the start and avoids any potential cross-platform inconsistencies.

### `note` — Note Parsing

Pure content extraction, no I/O: `NoteDetails` (title, metadata), `ContentChunk` for splitting note content into indexable sections based on Markdown headings, and `NoteLink`/`LinkType` for links, images, URLs, and hashtags found in note text.

### Search query DSL

`search_notes` accepts a small query language, parsed by `SearchTerms`. Free-text terms run through FTS; prefixed tokens filter and order:

| Prefix (long / short) | Filters by |
| --- | --- |
| `in:` / `@` | any path segment or heading |
| `name:` / `=` | filename |
| `pt:` / `/` | full path |
| `lb:` / `#` | label |
| `lk:` / `<` | backlinks (notes linking *to* the target) |
| `fwd:` / `>` | forward links (notes the target links *to*) |
| `prop:` / `%` | frontmatter property: `%due` (has it) or `%due<2027-01-01` (`=`, `!=`, `<`, `<=`, `>`, `>=`) |
| `or:` / `^` | order directive (`or:title`, `^file`, …) |

Any prefix can be negated with a leading `-` (`-#draft`), and values can be quoted with `"` or `'` to include whitespace (`="my note"`). See the [`SearchTerms` docs](https://docs.rs/kimun_core/latest/kimun_core/struct.SearchTerms.html) for the full grammar.

### `error` — Error Types

- `VaultError` — top-level error wrapping all vault operations
- `FSError` — filesystem errors (the `nfs` layer)
- `DBError` — index/SQLite errors

## Notes

- The caller names the index file, for example with `IndexFile::in_dir`. The library creates it on first use. It is a cache. You can delete it when no vault has it open
- Notes must be Markdown files; other files are treated as attachments
