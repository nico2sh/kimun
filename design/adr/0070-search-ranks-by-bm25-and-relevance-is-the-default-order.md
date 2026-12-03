# 0070. Search ranks by BM25, and relevance is the default order

Date: 2026-12-01

## Status

Accepted. It builds on ADR 0005 (one alphabet of query operators) and ADR 0006 (`@` stays on FTS, whole tokens, prefix-only `*`). Both stay in force. The design is in `design/specs/2026-12-01-local-retrieval-design.md`.

## Context

The index uses SQLite FTS4 with the default tokenizer. Nothing ranks the results. Without a `^` sort, a search returns notes in the order of the SQLite `INTERSECT` that joins the operator branches. That order carries no meaning.

The Kimün server is being removed (ADR 0071). Without it, search by words is the base of all retrieval: typed search in the apps, the tools of `kimun mcp`, and the tools of the agent loop. A search by words that does not rank cannot replace semantic search.

The first draft of the study proposed tantivy as a second index next to SQLite. The SQLite index already holds sections, labels, properties, and links, and every operator already compiles to SQL.

## Decision

1. The full-text table moves from FTS4 to FTS5 in the same SQLite file. Results are ranked with the built-in `bm25()` and per-column weights.
2. A section is the unit of matching. The score of a note is the best score of its sections.
3. Without a `^` sort, a query with free-text terms is ranked by relevance. A query with only structural operators keeps a stable order by title. An explicit `^` sort still wins.
4. An extra column holds stemmed text. The indexer detects the language of each section and stems it in Rust with Snowball, for English or Spanish. At query time, each term is stemmed in both languages. The unstemmed column still decides exact and prefix matches, as ADR 0006 says. The stemmed column adds recall.
5. The indexer writes two implicit, read-only properties: `date` from the journal file name, and `kind` (`journal`, `wiki`, or `free`).
6. `.kimun/synonyms.toml` expands a term inside its own `AND` clause. The query language gets no visible OR.
7. Core gets a fused search. It runs several queries and merges them with reciprocal rank fusion (RRF). Each result carries the variants that found it, and the response has a `weak` flag.

## Considered options

- tantivy for text, SQLite for structure. Rejected. Two indexes must stay consistent and heal on their own. tantivy allows one writer, and the app and `kimun mcp` often run together. Spanish stemming does not favor either option, because both use the Rust Snowball stemmer.
- tantivy for everything. Rejected. It rewrites the query compiler that every frontend uses.
- Relevance only behind an explicit `^score` sort. Rejected. The current default order carries no meaning, so no user depends on it, and ranking is the purpose of the change.
- FTS5 with only the porter tokenizer. Rejected. It stems English only, and the vault has Spanish notes.

## Consequences

- The default order of plain searches changes in both apps. Terminal users see it. The docs page on search says so.
- The index schema version goes up. The index rebuilds itself on the next start (ADR 0007).
- The index grows by the stemmed column, about the size of the body text.
- The indexer stems each section once. Language detection on short sections can be wrong. The fallback is to stem every section in both languages.
- The `weak` thresholds, the RRF constant, and the column weights are tuned on the evaluation set, not fixed here.
