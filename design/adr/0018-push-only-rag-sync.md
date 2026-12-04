# 0018. RAG sync is push-only — Kimün owns it, the server never reads the vault

Date: 2026-07-09

## Status

Superseded by design/adr/0071. It was: Accepted

## Context

The RAG server (see CONTEXT.md) gives a vault semantic search and
question-answering. Today it is a **pull** system: the server is configured with
a `vault.path`, opens `kimun.sqlite` directly (`ChunkLoader`, `index_all`,
`index_single`), walks the `notes`/`notesContent` tables itself, and reindexes.
That means the server must sit on the same filesystem as the vault, one server
per vault, with no meaningful notion of "offline".

The product goal is the opposite: Kimün works fully standalone, and a *reachable*
server adds capabilities. Kimün is the authority on note content; it should hand
changes to the server and keep working when the server is unavailable, catching
the server up later. A server that reads the vault files cannot support a remote
server, a shared server, or an offline client.

Three shapes were considered:

- **Pull-only** — keep today's model; server reads `kimun.sqlite`.
- **Hybrid** — server supports both a bulk pull (for first-time/full reindex)
  and incremental push.
- **Push-only** — the server never touches vault files; Kimün pushes.

## Decision

Sync is **push-only**. The RAG server never reads the vault. Kimün's **RAG
client** reads its own `NoteIndex` and sends content to the server over HTTP
(`/api/index/docs` and the deletion path); the server only stores embeddings and
answers queries.

Consequences for the server: `vault.path`, `ChunkLoader`, `index_all`, and
`index_single` (the vault-reading endpoints) are removed. The server keeps
`/api/index/docs`, `/api/embeddings`, `/api/answer`, `/health`, and the job
status endpoint. Its config no longer names a vault.

Not **pull-only**: it forecloses remote and shared servers and makes "offline"
meaningless, since Kimün — the party that goes offline — is not the pusher.

Not **hybrid**: two code paths maintaining the same invariant (server embeddings
in step with the vault) is double the drift surface for no capability the
push path plus reconciliation (design/adr/0019) does not already give. A full reindex
is just a reconciliation against an empty server.

## Consequences

- The server is a dumb per-collection embeddings + Q&A store. It has no opinion
  about where notes live or how they are chunked into sections — it receives
  `KimunDoc`s already split by heading and only sub-splits them to the embedding
  window.
- "Sync" becomes a Kimün-side concern end to end, which is what makes the
  offline queue and hash-diff reconciliation (design/adr/0019) possible.
- Correctness now rests on Kimün pushing every change; design/adr/0019 records why that
  does not require a durable outbox.

## Amendment, 2026-12-03: superseded

The Kimün server was removed. Ask now runs in the app (design/adr/0071), and nothing is pushed to another program.
