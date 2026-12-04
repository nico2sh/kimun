# 0024. The embedder is optional — first run boots an unconfigured server, not a working one

Date: 2026-07-14

## Status

Superseded by design/adr/0071. It was: Accepted

Amends 0022 (first run no longer configures an embedder, so zero-config no
longer means working semantic search).

## Context

ADR 0022 made the LLM optional and gave first run a generated default config —
LanceDB plus the fastembed default embedder — so semantic search worked with
zero configuration. That default has a hidden cost: fastembed's default model
(BGE-Large) is silently downloaded on first boot — a surprise gigabyte of
network and disk the user never chose. It also picks a specific model on the
user's behalf, when the model choice determines quality, footprint, and
whether previously indexed data stays valid. And a user who already runs an
embedding server (Ollama, an OpenAI-compatible endpoint) gets a local model
downloaded anyway before they can point the config elsewhere.

The embedder is not one optional feature among many — the entire data plane
hangs off it. The vector store is opened at the embedder's dimension width, so
without an embedder there is nothing to open; indexing, search, and answering
are all impossible, not just semantic queries.

Two shapes were considered:

- **Lighter default** — keep a working first run but default to a small model.
  Still downloads a model nobody chose, still silently binds indexed data to it.
- **Embedder optional everywhere** — make "no embedder configured" a
  first-class server state, the way 0022 did for the LLM; first run generates a
  config with no embedder and the web UI becomes the place to choose one.

## Decision

The embedder is **optional everywhere**. `RagConfig.embedder` becomes optional
with no hidden fallback: an absent `[embedder]` section means *unconfigured*,
not fastembed. The generated first-run config configures LanceDB and nothing
else — no embedder, no LLM.

An **unconfigured** server (CONTEXT.md) boots and serves the web UI and
`/health`; the whole pipeline is absent — the vector store is never opened (its
dimension comes from the embedder), no `KimunRag` is constructed, and every
data endpoint (`/api/index/*`, `/api/embeddings`, `/api/answer`, hashes)
rejects with **503** via a dedicated error variant, distinct from the
semantic-only rejection so the two states never blur. `/health` gains
`embedder: <provider>|null`, mirroring `llm_provider`; clients derive
capabilities (search iff embedder, answer iff embedder ∧ llm). The server
client's probe returns a three-state capability (unconfigured / semantic-only
/ full) and skips pushes and reconciliation against an unconfigured server —
otherwise every sync pass would be a 503 loop.

The web UI config form grows embedder and vector-DB sections: provider select
(none / fastembed / ollama / openai) with per-provider fields — fastembed's
model is a dropdown populated from the supported-model list (an explicit
choice, never a hidden default), ollama/openai carry url/model/key; vector DB
select (lance path / qdrant url+collection). Advanced knobs (doc/query
prefixes) stay file-only. Changes still apply on restart, like everything
else. Startup and the dashboard point an unconfigured server's user at
`/config`; the TUI shows only a terse "server not configured" status — the URL
lives server-side.

Not the **lighter default**: any auto-picked model is still a choice the user
didn't make, silently fingerprinted into their indexed data (see adr 0025). The
cost of this decision is real — first run goes from "search works" to "open the
web UI first" — and is accepted deliberately: one page visit, once, in exchange
for no surprise downloads and an explicit model choice.

## Consequences

- The wire contract changes: `/health` carries `embedder` (nullable), and every
  data endpoint may 503 on an unconfigured server. Clients must gate on
  `/health` before syncing.
- Breaking config change: a hand-written config without `[embedder]` used to
  mean fastembed-by-default; it now means unconfigured. Pre-release, accepted.
  `config.example.toml` documents the section explicitly.
- The unconfigured rejection happens *before* the query pipeline — there is no
  pipeline — unlike the semantic-only rejection, which lives inside it
  (`can_answer`). Two gates, two depths, deliberately.
- Web pages that need the pipeline (query, collections, dashboard) render with
  a banner and disabled controls when unconfigured, not redirects — jobs and
  status stay visible.

## Amendment, 2026-12-03: superseded

The Kimün server and its embedder settings were removed. Optional local embeddings are now a build feature of the app (design/adr/0072).
