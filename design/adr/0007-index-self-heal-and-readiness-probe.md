# 0007. Index self-heals on open; readiness is a bool probe, not a status enum

Date: 2026-06-03
Status: Accepted

## Context

The note index (SQLite cache of the vault) had a public lifecycle spread across
the `NoteVault` interface: `validate()` returned a four-variant `DBStatus`
(`Ready` / `Outdated` / `NotValid` / `FileNotFound`), and callers — chiefly
`validate_and_init()` — branched on it to decide whether to run an incremental
sync or a full rebuild. The enum also crossed into the TUI crate: the CLI `note`
command used it as a fast-path probe, refusing to run note operations against a
non-ready index ("run `kimun workspace reindex`") instead of paying for a sync
pass on every quick append.

This made schema versioning, the rebuild decision, and the Windows
close-pool-before-delete dance part of the interface of three different modules
(`VaultDB`, `NoteVault`, the CLI), when they are really implementation details
of one: the index.

## Decision

The **NoteIndex** module (the deepened replacement for `VaultDB` plus the free
`db::*` functions) **self-heals on open**: when the stored index is missing,
outdated, or invalid, `open()` silently recreates the schema, leaving a valid
but empty index that the next sync pass fills. No status enum crosses the
interface.

Callers that need the CLI's fast path get a single probe, `index_ready() ->
bool`: `false` when the index was just healed (or has never been filled), so a
caller can refuse to operate against an empty index without running a sync.
The probe is backed by an in-memory "healed on open" flag inside NoteIndex —
not by re-querying the schema version.

We considered and rejected:

- **Keeping a public status enum** (even reduced to `Ready` / `NeedsReindex`).
  Rejected: the only consumer outside the init path used it as a boolean, and
  the variant granularity fed nothing but one CLI error message. A four-way
  enum in the interface forced every caller to encode the rebuild policy that
  belongs inside the index.
- **Self-heal plus auto-sync on open** (open never returns an empty index).
  Rejected: it would put a full vault walk on the critical path of the CLI
  `note` fast path — exactly the latency the probe exists to avoid.
- **Detecting emptiness by querying the notes table** instead of the in-memory
  healed flag. Rejected: an intentionally empty vault would be
  indistinguishable from a freshly healed index, and the probe would cost a
  query.

`force_rebuild()` (delete the DB file, with the Windows file-handle dance) is
deleted: it had zero callers, and `recreate_index()` — which drops tables
instead of the file — covers the rebuild use case through the same self-heal
machinery.

## Consequences

- Opening a vault whose cache has a stale or invalid schema recreates the
  cache tables even when the command then refuses to run (the CLI `note` fast
  path) — a read command may mutate the cache file. Accepted: the index is a
  derived cache, fully rebuilt from the `.md` files by the next sync; nothing
  unrecoverable is touched. A probe that *errors* (lock contention, transient
  I/O) does not heal — it fails the open, so a healthy index is never dropped
  on a transient error.
- `DBStatus` disappears from core's public interface; the TUI's only match on
  it becomes a bool check with a single generic error message. Losing the
  "Outdated vs FileNotFound" distinction in that message is accepted.
- The decision *when* to rebuild lives in one place (inside NoteIndex). A
  future reader will not find a rebuild-policy branch in `NoteVault` or the
  CLI — that is deliberate, not an omission.
- A fresh-but-empty index is indistinguishable from a healed one by design;
  both answer `index_ready() == false` until a sync pass fills the index. Fast
  paths must treat "not ready" as "sync first", not as an error in the vault.
- Future architecture passes will be tempted to re-expose index status for
  richer error reporting. Don't — the probe's whole point is that rebuild
  policy and schema state are implementation, not interface. If richer
  diagnostics are ever needed, add them as a diagnostic report on NoteIndex,
  not as a status enum callers branch on.
