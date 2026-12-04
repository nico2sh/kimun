# 0025. Embedder fingerprint — the server wipes stored vectors when the embedder changes

Date: 2026-07-14

## Status

Superseded by design/adr/0071. It was: Accepted

## Context

Stored vectors are only meaningful against queries embedded by the same model:
a different model (or dimension) makes every stored row garbage — silently
wrong results at best, dimension errors at worst. With the web UI now offering
embedder selection (adr 0024), changing the embedder becomes a routine config
edit rather than a rare hand-tuning, so the stale-vector hazard needs an owner.

Reconciliation cannot be that owner. It compares note-content hashes, and a
model swap changes no note — after an embedder change, every client's hash-diff
reports "all up to date" and never re-pushes. The staleness is invisible to the
one mechanism that normally repairs the server.

Options considered:

- **Warning only, manual reset** — tell the user in the UI; they wipe by hand.
  The failure mode (forgot to wipe → silently broken search) is exactly the
  kind reconciliation was built to eliminate.
- **Wipe on config save** — the web UI drops collections when the saved
  embedder differs. Misses hand-edited config files entirely, and wipes while
  the old embedder is still running (changes apply on restart) — racy.
- **Fingerprint at startup** — record the embedder's identity next to the data;
  detect and wipe at boot, whatever path the config change took.

## Decision

The server stores an **embedder fingerprint** — provider, model, dimension —
alongside the vector data. When an embedder is configured, the pipeline is
armed with the config's fingerprint and compares it against the stored one
before any data operation touches the store: on mismatch it drops **all
collections**, records the new fingerprint, and logs loudly. A fresh store
just records the fingerprint. The check is eager at boot in the normal case,
but a store that is unreachable at startup (a remote Qdrant still coming up)
must not abort the server — the gate defers to the first data operation and
retries until it succeeds, so the server boots degraded (requests fail with
the store error) rather than crash-looping, and no data operation ever runs
against unverified vectors. The `__` collection-name prefix is reserved for
this metadata (vault ids may not start with it), so a vault can never collide
with or be hidden by the fingerprint slot.

The wipe is deliberately destructive and deliberately automatic: the old
vectors are unusable by definition, and the empty server is what makes
recovery automatic — every client's next reconciliation sees an empty hash set
and re-pushes everything, no client-side knowledge of the change required. The
web UI's embedder section carries a static warning so the re-index cost is
never a surprise.

Boot-time detection (not save-time) is what makes the guarantee total: it
holds for web UI saves, hand-edited files, and restored configs alike, and it
runs under the new embedder, never the old one. Gating it on first-use rather
than hard-failing startup keeps the same guarantee without adding a boot-order
dependency on a remote store.

## Consequences

- Changing the embedder costs a full re-index of every vault — accepted, since
  the alternative is silently wrong search results.
- The fingerprint lives with the data, not the config: the vector store gains
  a small metadata surface (read/write fingerprint, drop-all) on its seam.
- Vaults synced from clients that are offline during the wipe repair
  themselves at their next reconciliation — no coordination needed. The wipe
  can never lose anything durable: the vault files remain the source of truth
  (adr 0018, push-only sync).
- A dimension-only match is not enough — two different models can share a
  dimension and still be incompatible, hence provider+model+dimension.

## Amendment, 2026-12-03: superseded

The Kimün server was removed, and its vector store with it. The optional embeddings cache of the app keeps its own model fingerprint and drops the cache when the model changes (design/adr/0072).
