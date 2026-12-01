# Saved searches are stored in the vault, not in app config

## Status

accepted

## Context

The query panel (ADR 0003) lets users build non-trivial queries, so we want to persist named queries — **saved searches** — for reuse. App configuration (key bindings, sort preferences, workspace list) already lives per-machine under `~/.config/kimun`, which was the obvious place to put them. But saved searches reference *a specific vault's* content — its labels, paths, and note names — and the project already keeps per-vault data that should travel with the notes inside a hidden `.kimun/` directory in the vault (e.g. backups).

## Decision

Store saved searches **in the vault**, under `.kimun/`, alongside other per-vault data. Each saved search is a name plus the verbatim query template (including any `{note}` variable, re-resolved on use). Reading and writing the saved-search file is a filesystem operation, so it lives in **core** (`nfs`), exposed through a small `NoteVault` API; the TUI only presents and resolves them.

Key bindings are deliberately **not** part of this. There are no per-search shortcuts. A single `OpenSavedSearches` action (in the existing key-binding config) opens a global modal that lists the vault's saved searches for keyboard selection. This keeps all bindings in their one existing location while the search definitions live with the vault.

## Considered Options

- **Store in app config (`~/.config/kimun`), keyed per workspace.** Rejected: saved searches wouldn't travel when the vault is copied/synced/shared, would desync across machines, and would force query-persistence logic into the TUI — violating the rule that file operations live in core.
- **Per-search key bindings (a shortcut per saved search).** Rejected: it would scatter binding state across a second location and bloat the key map. A single modal with numeric quick-select (1–9) covers fast access without new binding locations.

## Consequences

- Saved searches travel with the vault (sync/backup/share), matching the documented Backup philosophy.
- Core gains saved-search read/write API; the TUI gains create (from the query panel and Ctrl+K) and manage (rename/delete in the modal) flows.
- A vault could carry saved searches that reference notes/labels it no longer contains; such a search simply returns no results.
