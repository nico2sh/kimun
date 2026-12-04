# 0022. The LLM is optional — the RAG server runs semantic-only, and first run needs no config

Date: 2026-07-13

## Status

Superseded by design/adr/0071. It was: Accepted

Amended by 0024 — the generated first-run config no longer includes an
embedder, so a zero-config first run boots an *unconfigured* server (web UI
only) rather than a working semantic-only one. The LLM-optional decision
stands unchanged.

## Context

The RAG server (CONTEXT.md; design/adr/0018–0020) offers two capabilities: semantic
search (embedder + vector store + reranker) and question-answering (an LLM on
top of a search). Only the second needs an LLM, yet today the LLM is mandatory
end to end: `RagConfig.llm` is a required field with no "none" variant,
`create_rag_from_config` bails at startup unless an API key is present, and
`KimunRag` holds a non-optional `llm_client`. Worse, `RagConfig::load` refuses to
start when no config file exists — a first-time user must hand-write a TOML and
obtain an LLM key before the server will boot, even to try semantic search alone.

The product goal is the opposite: a zero-config first run should just work,
offering the capability that needs no external account (semantic search), and
question-answering should light up only once someone configures an LLM.

Two shapes were considered:

- **First-run hack** — keep the LLM mandatory; on first run synthesize a config
  with a placeholder provider. Leaves the "reject a query when no LLM" path
  half-built and forces a fake provider into `/health`.
- **LLM optional everywhere** — make "no LLM configured" a real, first-class
  server state; first run is just one instance of it.

## Decision

The LLM is **optional everywhere**. `RagConfig.llm` becomes `Option<LlmConfig>`
and `KimunRag.llm_client` becomes optional. When absent the server is
*semantic-only*: `/api/embeddings` works; `/api/answer` is rejected at submit
time with **503** (no job is minted); `/health` reports `llm_provider: null` so
the client gates its Q&A surface. A configured LLM still requires its key, as
before.

First run needs no config: when the config file is missing **at the default
path** (`~/.config/kimun/rag.conf`), the server builds a default `RagConfig`
(LanceDB, default `127.0.0.1` bind, no LLM), writes it there with `save_to`, and
runs. The generated LanceDB store lives at an absolute path under the data dir
(`dirs::data_dir()/kimun/rag_lance`) so it does not float with the launch CWD. A
config path given explicitly via `--config` that does not exist still errors — an
explicit path is an assertion the file exists, and a typo should fail loud rather
than silently generate a config elsewhere.

Not the **first-run hack**: a placeholder provider is a lie `/health` would
propagate to the client, and it leaves the real "no LLM" rejection path untested.
Making the state first-class means one honest code path instead of a special
case bolted onto a mandatory-LLM assumption.

## Consequences

- The wire contract changes: `/health.llm_provider` may be `null`, and
  `/api/answer` may return 503 for a valid request. The RAG client (P3) and TUI
  (P4) already gate on `/health` capabilities, so this is the value they gate on.
- The web UI config form carries a `none` provider sentinel that maps to
  `llm = None`, so an LLM can be added or cleared from the browser without
  hand-editing the config; a semantic-only server pre-selects it. This keeps a
  bare Save from writing a keyless provider that would fail the boot key gate.
- The generated first-run config is serialized (`save_to`), so it is
  comment-less and omits `[llm]` entirely. `config.example.toml` remains the
  annotated reference for hand-editors.

## Amendment, 2026-12-03: superseded

The Kimün server was removed. Ask now uses the AI provider that the user sets in the app (design/adr/0071).
