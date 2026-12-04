# 0020. One RAG server serves many vaults, keyed by a Vault ID persisted in `.kimun/`

Date: 2026-07-09

## Status

Accepted

## Context

With the server no longer owning a vault path (design/adr/0018), a server instance is
free to serve more than one vault. Two shapes were possible:

- **Single-vault server** — one server process per vault, its own store; Kimün
  keeps a per-workspace server URL.
- **Multi-vault server** — one server serves many vaults, each in its own
  **collection**; Kimün keeps a global server URL plus a per-vault collection
  key.

Multi-vault is the better UX (one process, one web UI, one place for LLM config)
but it introduces a vault dimension into the protocol, the server schema, and
reconciliation — every request must say *which* vault, and every hash-set is
per-collection.

That raises the real question: **what is the key that names a vault to the
server?** It must survive a workspace rename or a vault move, and be identical
when the same vault is opened from a second machine — otherwise reconciliation
would rebuild a fresh collection and re-embed everything. Candidates: the Kimün
workspace name; a manually-entered collection id; or a stable id that travels
with the vault. The vault already carries id-like, travels-with-the-notes state
in `.kimun/` — saved searches and backups (design/adr/0004, design/adr/0002).

## Decision

One RAG server serves **many vaults**, one **collection** per vault. Kimün
stores a single global server URL and bearer token in `GlobalConfig`; the
per-vault binding is a **Vault ID**.

The Vault ID is a UUID generated once and persisted in the vault under `.kimun/`,
so it travels with the notes — rename, move, and open-from-another-machine all
keep the same id, hence the same collection. The RAG client sends the Vault ID
on every request; the server auto-creates the collection on first push. The user
sets only the server URL and token — no manual collection setup. The web UI shows
each collection under a human label (the workspace/vault name, sent as
metadata), never requiring the user to handle the id.

Not the **workspace name**: it is not portable — renaming the workspace breaks
the mapping, two machines that name the same vault differently would diverge, and
names collide across users on a shared server.

Not a **manually-entered collection id**: it adds setup friction and invites
mis-mapping a workspace to the wrong collection.

## Consequences

- The protocol, the vector store schema, and reconciliation are all scoped by
  Vault ID / collection. The SQLite backend gains a collection column; the
  Qdrant backend uses a collection per Vault ID.
- The Vault ID file in `.kimun/` is the vault's identity to the server. Deleting
  it and re-syncing produces a new, empty collection (the old one is orphaned on
  the server) — so it is treated as durable vault state, like saved searches.
- LLM configuration is one global server setting for v1; a per-collection
  override is possible later but is deliberately out of scope now.
- Copying a vault directory copies its Vault ID, so a copy points at the *same*
  collection as its original. If independent collections are ever wanted for a
  copy, the id must be regenerated — noted here so the collision is not a
  surprise.

## Amendment, 2026-12-03: the server is removed

The Kimün server was removed (design/adr/0071), so no server serves many vaults. The Vault ID still holds. Core still creates it once and keeps it under `.kimun/` (`core/src/nfs/vault_id.rs`). The server keying that this record decides is gone.
