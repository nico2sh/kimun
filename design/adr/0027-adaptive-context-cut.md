# 0027. Adaptive context cut sizes no-reranker answer contexts; top_k does not apply there

Date: 2026-07-16

## Status

Superseded by design/adr/0071. It was: Accepted — scope amended by design/adr/0029: the cut now governs both query
surfaces on both reranker paths, and `fixed` joined as a third strategy.

## Context

`answer` builds the LLM context from the retrieved candidate pool (80 chunks,
CANDIDATE_POOL). With a reranker the cross-encoder orders the pool and exactly
`top_k` chunks (the request's `context_size`) are used. Without a reranker the
context used to be a blind `take(top_k)` over the vector-similarity order —
and that order is coarse: a hard count cut can drop a relevant chunk sitting
just past `top_k`, while an easy query ships `top_k` chunks even when only
three are relevant.

A fixed absolute similarity threshold cannot replace the count cut: absolute
cosine bands are embedder-specific (BGE clusters high and narrow, OpenAI runs
low and wide, prefixes shift both), and the server supports arbitrary
embedders. Any rule must be *relative to the query's own pool*, whose scores
all share one scale.

## Decision

On the no-reranker `answer` path, `top_k` is **ignored**. The LLM context is
sized by a **context cut** — a rule that reads the pool's score shape —
selected by `[reranker] context_cut`:

- **`score-range`** (default): min-max normalize the pool's scores
  (`(s − s_min) / (s_max − s_min)`); chunks at or above the cutoff survive.
  The cutoff is the one promoted tuning knob (`[reranker]
  score_range_cutoff`, default 0.4 — initially a 0.5 constant, lowered after
  real-vault queries cut too tight, then made configurable once live tuning
  began). The range
  endpoints are the pool's 5th/95th score percentiles rather than the
  absolute extremes (winsorized): one stray chunk at either end must not
  stretch the range and drag the cutoff — observed on a real vault, where a
  low tail pushed the cutoff above a relevant note. Small pools collapse to
  plain min-max.
- **`largest-drop`**: cut at the biggest *relative* drop between consecutive
  **note scores** — each distinct note's best chunk, `(s[i] − s[i+1]) / s[i]`
  — searched only at note positions 3–30; the kept context is every pool
  chunk at or above the gap-closing note's best score. Relative rather than
  absolute so the cut is scale-invariant: absolute gaps grow with the
  embedder's score band, so the same pool shape would cut differently per
  model. Note-level rather than chunk-level because a multi-section note
  interleaves its extra sections between other notes' scores, filling every
  chunk-level gap with a staircase of tiny steps that structurally masks the
  real elbow (observed on a real vault: the winning chunk-level "gap" was a
  0.028 step inside one note's sections while a 0.085 gap between notes went
  unseen). The window is where the drop is *searched*, not a keep-clamp — it
  exists to skip degenerate elbows (a spiky top yielding a 1-chunk context,
  phantom gaps deep in the noise tail). Ties cut at the earliest drop. The
  note that closes the winning gap is kept too — a deliberate recall bump at
  the boundary.

Both algorithms share one philosophy: **flat scores are no evidence of a
relevance boundary, so nothing is cut** (score-range: zero range; largest-drop:
no positive drop inside the window). score-range is shift/scale invariant, so
negative similarities need no special casing there; largest-drop's ratio needs
a positive base score, so its search stops at the first non-positive score
(sorted pool — everything after is non-positive too).

The reranked path and `search` were untouched at the time: reranked answers
used exactly `top_k` chunks, and `search`'s `top_k` counted notes for the UI
list. (Superseded by design/adr/0029 — the cut now governs both.)

## Considered options

- **Blind `take(top_k)`** (previous behavior) — rejected: cuts by count, not
  relevance, in exactly the situation (no reranker) where ordering is weakest.
- **Absolute similarity threshold** — rejected: not portable across embedders.
- **Ratio-to-top** (keep ≥ α × best score) — implemented briefly, superseded:
  anchors only to the best chunk and ignores the pool's spread; min-max uses
  both ends.
- **Window bounds as config** — rejected for now (constants, like
  CANDIDATE_POOL and the percentile endpoints): no evidence yet that vaults
  need tuning; promote to config keys when real-vault use shows otherwise —
  which is exactly how the score-range cutoff became `score_range_cutoff`.

## Consequences

- Clients cannot control no-reranker answer context size via `context_size`;
  it is server policy. If client control turns out to matter, that is a
  deliberate API change, not a bug fix.
- The 0.5 cutoff and 3–30 window are heuristics chosen by reasoning, not
  measurement. The vector stores log per-query score ranges, so real-vault
  distributions can validate or move them.
- An all-garbage pool still keeps the top of its range (score-range) — the
  cut is purely relative; there is deliberately no absolute quality floor.

## Amendment, 2026-12-03: superseded

The Kimün server was removed, and its answer path with it. The agent loop in the app bounds its context with hard caps (design/adr/0071).
