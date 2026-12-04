# 0072. Embeddings are an optional fused list behind a feature flag

Date: 2026-12-01

## Status

Accepted. It builds on ADR 0070 (fused search) and ADR 0071 (no server). The design is in `design/specs/2026-12-01-local-retrieval-design.md`.

## Context

Without the server, Kimün has no embeddings. The first draft of the study kept a static embedding model (Model2Vec) in the app as the default. Static embeddings are a lookup table of word vectors with no neural network at query time.

The user does not want a model download. Bundling the model in the binary avoids the download, but the multilingual model is large. The official `potion-multilingual-128M` is about 512 MB, and int8 versions are about 64 to 128 MB. The English-only `potion-base-8M` is about 30 MB, but the vault has Spanish notes.

BM25 with stemming, the synonyms file, cards, and an LLM that writes several query variants cover much of the gap that embeddings fill. Nobody measured how much is left.

## Decision

1. The first release has no embeddings, and no build bundles a model.
2. The fused search of ADR 0070 treats each source of results as one ranked list. An embedding search is one more list in the same reciprocal rank fusion.
3. The `embeddings` cargo feature is off by default. With it on, the app loads a Model2Vec model from a path in the per-machine configuration. It computes one vector for each section, keeps the vectors in the local cache, and searches them by brute-force cosine similarity.
4. The evaluation runs the same questions with the feature on and off.
5. The bundling decision waits for that result. If embeddings add enough recall, a later ADR picks the model, the format, and which binaries carry it.

## Considered options

- Bundle an int8 multilingual model in every binary. Deferred. It adds about 64 to 128 MB to the terminal app, the cargo install, and the Homebrew bottle before anyone knows the gain.
- Bundle it in the desktop app only. Rejected. The MCP server and the terminal app are as important as the desktop app.
- Bundle the English model only. Rejected. It does not cover the Spanish notes.
- Download the model on first use. Rejected. The user does not want a download.

## Consequences

- Release builds carry no model and no vector code.
- Embeddings never mix into typed search results, because a note found by meaning can lack the typed words. They join only the fused search that the planner and the evaluation use.
- The code path behind the feature needs its own CI job, or it decays.
- A later decision to bundle changes only the build and the model path. The search code stays as it is.

## Amendment, 2026-12-04: only the eval runner loads the model

Decision 3 says the app loads a Model2Vec model when the feature is on. That is not true today.

Only the eval runner in `tui/examples/eval_retrieval.rs` loads the model. It does this through `set_embeddings`. No other code in core, the terminal app or the desktop app loads a model.

Ask does not use section embeddings until they are keyed by vault. The feature stays off in release builds.
