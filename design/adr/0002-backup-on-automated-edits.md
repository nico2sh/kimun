# 0002. Backup on Automated Edits

Date: 2026-05-31
Status: Accepted

## Context

The CLI and the MCP server are gaining the ability to **overwrite**, **replace**
within, and **delete** notes — operations that destroy existing content, unlike
the previously available create/append. These surfaces are driven by automation
and AI agents, which can act in bulk and without a human watching each write. A
single bad agent decision could clobber or erase a note irreversibly.

The TUI editor already carries its own version history, so an interactive user
can undo a mistake. Automation has no such net.

The vault is a directory of Markdown files indexed into a SQLite cache. The
indexer's file walker skips dotfile paths, so a hidden directory inside the vault
is not indexed. The vault is also the unit users copy and sync.

## Decision

We will take an automatic **backup** — a copy of a note's content *before* the
change — whenever an **automated edit** (CLI / MCP / any non-TUI writer) is about
to overwrite or delete that note's on-disk content. This includes the backlink
rewrites that `rename`/`move` perform on other notes. Create has no pre-image, so
it is never backed up. The TUI never backs up; it has its own history.

- **Location**: a hidden directory **inside the vault** (e.g. `.kimun/backups/`),
  excluded from the index because the walker skips dotfile paths. Backups travel
  with the vault when it is copied — recovery is available wherever the notes go.
- **Layout**: `<backups>/<YYYY-MM-DD>/<original/vault/path>` — the date as the
  leading directory, the note's vault path mirrored beneath it. Repeated edits of
  the same note on the same day are all kept (time-suffixed); none are lost.
- **Retention**: 30 days rolling. Purge is lazy — every backup-write first sweeps
  the vault's backup directory and removes date directories older than 30 days.
- **Policy carrier**: a flag on `VaultConfig`/`NoteVault` set at construction
  (CLI/MCP on, TUI off), not a per-call parameter.
- **Fail-closed**: if the backup cannot be written, the destructive op is aborted
  and the note is left untouched.

We considered and rejected:

- **Backups in the OS data dir, in a per-vault folder keyed by a path hash.**
  Rejected: backups would not travel with the vault, a moved vault would strand
  its history, and core only knows a vault by its mutable absolute path. Keeping
  them in-vault makes recovery portable and needs no vault identity scheme.
- **Backing up at the nfs primitive unconditionally** (TUI included). Rejected:
  every TUI autosave would flood the backup dir; the TUI already has versioning.
- **Fail-open** (warn and proceed if backup fails). Rejected: it drops the safety
  net precisely when the environment is already unhealthy.

## Consequences

- Automated overwrite/replace/delete (and rename's collateral backlink rewrites)
  are recoverable for 30 days, making it safe to expose these operations to agents.
- Backups never pollute the index (the walker skips the hidden directory).
- Backups **travel with the vault** on copy. The flip side: a sync engine sees
  them too, so a sync conflict could in principle touch a backup. Accepted as the
  cost of portable recovery.
- Fail-closed means a full disk or an unwritable vault will block destructive
  edits, surfacing as an error instead of silent data loss.
- A vault under heavy automated churn accumulates many same-day, time-suffixed
  copies; this is the price of never losing an intermediate version.
- This depends on the walker actually skipping the chosen hidden directory; the
  implementation must verify that `<vault>/.kimun/backups/` is excluded from
  indexing (the current `filter_files` check must hold for it).

## Amendment, 2026-12-14: a person's save checks the note version

This record says that the TUI needs no backup because its editor keeps an undo history. That history does not cover a change that another program makes to an open note. Before this amendment, the next autosave overwrote such a change with no message.

The decision for automated edits does not change. A person's save in the TUI or the GUI still takes no backup. It checks the Note version instead, as `design/adr/0091-a-persons-save-checks-the-note-version.md` decides. If the note changed on disk, the save refuses and the person chooses: Reload, Overwrite, or Keep both. Overwrite takes no backup, because the person makes that choice after the app shows the conflict.
