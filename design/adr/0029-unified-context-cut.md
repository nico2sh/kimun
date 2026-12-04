# 0029. One context cut governs search and answer, with or without a reranker

Date: 2026-07-16

## Status

Superseded by design/adr/0071. It was: Accepted. Amends design/adr/0027 (which scoped the cut to no-reranker answers and
kept `search` count-based).

## Context

design/adr/0027 introduced adaptive context cuts on the no-reranker `answer` path
only: reranked answers kept the exact-`top_k` contract, and `search` always
returned `top_k` notes. Live tuning showed both remaining count cuts have the
same blindness the adaptive cuts fixed:

- A reranked answer sends `top_k` chunks even when the cross-encoder's own
  scores say only three are relevant — and cross-encoder scores are a *better*
  cut signal than cosine, not a worse one.
- Search pads its list to `top_k` notes no matter how sharply relevance
  drops, because vector retrieval has no relevance floor (the pool is the 80
  *nearest* chunks, garbage included). The cap existed to hide the garbage
  tail; a relevance cut removes the tail instead of hiding it.

## Decision

The **context cut** (`[reranker] context_cut`) becomes the single sizing
policy for both query surfaces, on both reranker paths, chosen from three
strategies, each with its own knobs:

- **`fixed`** — the classic count cut: `top_k` notes on search, `top_k`
  chunks on answer; per-request `context_size` overrides. Knob: `top_k`
  (default 20).
- **`score-range`** (default) — percentile-normalized score cutoff. Knob:
  `score_range_cutoff` (default 0.4).
- **`largest-drop`** — relative gap between note-best scores. Knobs:
  `drop_window_min`/`drop_window_max` (defaults 3/30, promoted from
  constants).

Mechanics: the pool is always *ranked* first (full pool through the reranker
when one is active, vector order otherwise — the mid-query failure fallback
stays), then the cut takes a best-first prefix. `search` shows the notes
whose best chunk survives; `answer` feeds the surviving chunks. Every cut is
a prefix-length computation, so no cloning on the hot path.

To make the adaptive cuts work on reranked scores, the local cross-encoder's
raw logits are squashed through a sigmoid into `0..1` (order-preserving):
largest-drop's relative gap needs a positive base, and HTTP rerankers
(Cohere/Jina/Voyage) already return `0..1`, so the two backends now share one
score shape — also what the UI displays.

## Consequences

- `context_size`/`top_k` mean nothing outside the `fixed` strategy — on
  either surface. Clients wanting guaranteed result counts must run `fixed`.
- Reranked answers are no longer exactly `top_k` chunks by default; LLM cost
  becomes query-dependent (bounded by the 80-chunk pool), as design/adr/0027 already
  accepted for the no-reranker path.
- Search lists become variable-length under the adaptive cuts; a flat-scored
  pool can show every pooled note. The test-query preview (counts, boundary
  scores, marker) is the tuning instrument.
- Reranked scores visible in the API/UI changed scale once (raw logits →
  sigmoid) for the local cross-encoder.

## Considered options

- **Cut answers only, keep search at `top_k`** (design/adr/0027's scope) — rejected:
  perpetuates two sizing policies, and the `top_k` knob then serves two
  surfaces with different units (search notes vs answer chunks).
- **Cut bounded by `top_k` as a cap** — defensible cost ceiling, rejected for
  explainability: "adaptive except sometimes" is harder to reason about than
  choosing `fixed` when you want counts.

## Amendment, 2026-12-03: superseded

The Kimün server was removed, and its search and answer paths with it. The agent loop in the app bounds its context with hard caps (design/adr/0071).
