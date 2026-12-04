# 0019. RAG stays out of core: a thin index observer feeds an external client, and reconciliation — not a durable queue — is the backbone

Date: 2026-07-09

## Status

Accepted

Amended by ADR-0042 on packaging only: the "separate `kimun_server_client` crate"
below is now `tui/src/server_client`. What matters here — that it lives *outside
core*, and that core reaches it only through the index observer — is unchanged.

## Context

With sync push-only (design/adr/0018), Kimün must (a) notice every note change and (b)
not lose changes made while the server is unreachable. Two forces pull in
opposite directions.

**Reliability** wants the change-capture hook as deep as possible. Every content
mutation — interactive editor, CLI, MCP — converges on core at
`NoteIndex::save_note` / `delete_notes` / `apply`. Hooking there catches every
path for free.

**Core's charter** pulls the other way. Core is the portable, offline-first
file+index layer; it has no network dependency today (the only HTTP in the
workspace is `ureq`, in the TUI, for GitHub update checks). Putting an HTTP
client, an async runtime, and retry/queue state into core to call the server
from `save_note` would break that boundary.

Separately, "don't lose offline updates" invites a durable outbox: pending-sync
rows written in the same DB transaction as each note write, drained by the
client. That is exactly-once-ish, but it bakes RAG/sync state into core's schema
and couples core to the feature.

The leverage that dissolves both tensions: the server already tracks a per-note
`content_hash`, and `NoteIndex` already holds the authoritative per-note hash for
every note. So *what needs (re)indexing is always computable as a hash diff* —
no persisted queue is required for correctness.

## Decision

Two decisions, one boundary.

**1. Core exposes a generic Index observer; the RAG client lives outside core.**
Core gains an **index observer** seam: at the `NoteIndex` choke point it emits a
thin `(path, content-hash, kind = upsert | delete)` event the moment a change is
recorded. The event carries no chunk text and knows nothing of RAG — core calls
a registered observer synchronously and returns. A separate `kimun_server_client`
crate (used by the TUI, reusable by a future GUI) is the first consumer: it owns
the HTTP client, the connection/capability probe, the dirty-set, and the drain.
When draining, it pulls sections on demand via the existing
`NoteVault::get_note_chunks` and pushes `KimunDoc`s. Core stays network-free.

The event is thin rather than fat because emission is on the save hot path
(every autosave); cloning all of a note's section text into an event that may be
coalesced or discarded offline is wasted work, and a fat event would bake a
RAG-shaped payload into core.

**2. Reconciliation is the correctness backbone; the queue is an optimization.**
Correctness comes from **reconciliation**: on connect and periodically, the
client fetches the server's `{path → hash}` for the collection, diffs it against
`NoteIndex`'s authoritative `{path → hash}`, and pushes or deletes only the
deltas. The live observer + in-memory dirty-set make the steady state
incremental, but they are disposable — a crash, a lost queue, or a missed event
is repaired at the next reconciliation. There is **no durable outbox** in core
and no second persisted source of truth in the client.

## Consequences

- Core's only additions are the observer seam and the already-present
  `get_note_chunks`; no schema change, no network, no async runtime in core.
- The dirty-set may be pure in-memory. Its loss costs a reconciliation pass, not
  a lost update. This is the property that makes offline handling cheap.
- Because the diff is per-note against per-note hashes, hashing stays at note
  granularity (reusing core's existing XxHash64). Per-chunk skip is a later
  optimization, not a correctness requirement; the `KimunDoc` payload is shaped
  so it can be added without a protocol break.
- A first reindex is a reconciliation against an empty server — the same code
  path as catch-up, so there is no separate bulk-import path (consistent with
  dropping the pull endpoints in design/adr/0018).
- The observer being consumer-agnostic leaves room for other listeners later; if
  a second consumer appears, the seam is already the right shape.

## Amendment, 2026-12-03: the server is removed

The Kimün server and its client (`tui/src/server_client`) were removed (design/adr/0071). Decision 1 still holds in part. Core keeps the generic index observer, and core stays free of network code. The RAG client and the reconciliation loop of decision 2 are gone, because nothing syncs notes to a server now.

## Amendment, 2026-12-04: the index observer is removed

No crate registered an index observer after the server went away. So core no longer has the observer. `IndexObserver`, `NoteChange` and the `set_index_observer` calls are gone from the public API. Core stays free of network code. A new listener can bring a seam back when it needs one.
