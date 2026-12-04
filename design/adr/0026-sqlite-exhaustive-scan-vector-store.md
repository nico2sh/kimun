# 0026. SQLite exhaustive-scan store replaces LanceDB as the embedded vector backend

Date: 2026-07-15

## Status

Superseded by design/adr/0071. It was: Accepted

## Context

The embedded (no-server) vector backend was LanceDB. It worked, but at a cost
out of proportion to what it did for us:

- **Dependency weight.** lancedb pulls lance, Arrow, and DataFusion — a huge
  build (and `protoc` as a system prerequisite) to store rows and run a
  cosine top-k over a few thousand vectors per vault.
- **Scale mismatch.** A vault holds thousands to low tens of thousands of
  chunks. At that size an exhaustive scan — a few dozen million
  multiply-adds — is sub-millisecond CPU work. ANN indexes exist to avoid
  scanning millions of vectors; below ~100k they add build cost, recall
  tuning, and delete bookkeeping to speed up something already instant.
- We already used LanceDB in exhaustive mode (no ANN index was ever built),
  so approximate search was not even being bought.

Options considered:

- **usearch (HNSW, Rust SDK)** — a real ANN index, single-file persistence.
  Needs a metadata sidecar anyway (it stores only u64-keyed vectors), and the
  ANN speedup buys nothing at vault scale.
- **usearch SQLite extension** — distance *functions* only, no index: search
  is a full scan either way, plus per-platform C extension distribution.
- **SQLite + scan in Rust** — store embeddings as blobs next to the chunk
  metadata; compute cosine in Rust at query time. Exact results, trivially
  correct deletes, transactional upserts, one file.

The workspace also constrains the driver: kimun_core's index uses `sqlx`
(sqlite), and `libsqlite3-sys` is a `links` crate — one version per workspace
— so `rusqlite` cannot coexist with core's `sqlx` unless their sys versions
happen to align. Using `sqlx` in the server removes that conflict class
entirely; migrating core to `rusqlite` instead was rejected (a rewrite of
~4k lines of stable async index code for no functional gain).

## Decision

The embedded backend is **SQLite via `sqlx`** (`VecSqlite`): a single
`embeddings.db` file in the configured directory, a `collections` table (one
collection per vault, design/adr/0020, with its vector dimension), a `chunks` table
(metadata plus the embedding as a little-endian f32 blob), and a `meta`
key/value table holding the embedder fingerprint (design/adr/0025) so it survives
collection wipes.

**No ANN index, by design.** Embeddings are L2-normalized at write time, so
cosine similarity is a plain dot product; `query` scans the collection's
blobs and takes the exact top-k. Qdrant remains the scale-out option behind
the same `VectorStore` trait; if an embedded deployment ever outgrows the
scan, an HNSW index (e.g. usearch) can be bolted on as a rebuildable cache —
the rowid is already a u64 key and the blobs are the source of truth, so no
schema migration is needed.

Config: `type = "sqlite"`, with `"lance"` kept as a parse-time alias. There
is no data migration — Lance data is unreadable by the new store, but also
unnecessary: an old config boots an empty store, the fingerprint gate and
reconciliation (design/adr/0019, design/adr/0025) re-push every vault on next sync.

## Consequences

- lancedb, lance, Arrow, DataFusion, and the `protoc` build prerequisite drop
  from the dependency tree; the server build gets substantially smaller.
- Search is exact (100% recall) — no ANN recall tuning exists at all.
- Query cost is O(collection) per search. Fine at vault scale; the known
  ceiling is ~100k chunks per collection, far above any real vault today.
- Old `rag_lance` directories are orphaned; operators can delete them.
- The conformance suite (dbembeddings/mod.rs) now runs against `VecSqlite`
  in plain `cargo test`; Qdrant stays `#[ignore]`d behind a live server.

## Amendment, 2026-12-03: superseded

The Kimün server was removed, and its vector store with it. The optional vectors of the app live in one cache file outside the vault (design/adr/0072).
