# Local retrieval without the server: design

Date: 2026-12-01. Status: agreed in a design session, not built.

This design removes the Kimün server. Search, Ask, and the wiki work in the terminal app, the desktop app, and `kimun mcp` with no companion process and no embedding model. Three ADRs record the main decisions: `design/adr/0070-search-ranks-by-bm25-and-relevance-is-the-default-order.md`, `design/adr/0071-the-agent-loop-runs-in-the-app-and-replaces-the-server.md`, and `design/adr/0072-embeddings-are-an-optional-fused-list-behind-a-feature-flag.md`. The first draft of this study (`kimun-kb-design.md`, deleted) proposed tantivy, an MCP-first rollout, and a bundled embedding model. This session rejected all three.

## Intent

Ask and semantic search need the Kimün server today. The server holds an embedding model, a vector store, a reranker, and the LLM client. A user must install it, run it, and keep the vault pushed to it. The goal is the same question answering inside Kimün, with four properties:

1. Nothing extra to install or download. No embedding model, no vector store, no second process.
2. Little loss of quality for local use. A user who does not remember the exact words still finds the note.
3. Low cost. If the user asks a question, the app makes LLM calls, and caps for each turn bound them. At other times, the app makes no LLM call.
4. Privacy. The user picks the provider, and an OpenAI-compatible URL allows a fully local model.

## Facts that shaped the design

- The index is SQLite with FTS4 and the default tokenizer (`core/src/index/mod.rs`). It has one row for each heading section. Nothing ranks results. Without a `^` sort, results come back in the order of the SQLite `INTERSECT`.
- Every query operator compiles to one SQL branch, and the branches are joined with `INTERSECT` (`build_search_sql_query_inner`). Plain words match whole tokens, and a trailing `*` matches a prefix (ADR 0006).
- The server already has a bounded tool loop (`server/src/agent.rs`, ADR 0065). It also has clients for five providers in `server/src/llmclients`: Anthropic, OpenAI with an optional base URL, Gemini, Mistral, and OpenRouter.
- The desktop app reuses the server client through `kimun_notes` (`gui/src/workspace/server.rs`).
- Only one MCP tool needs the server: `semantic_search`.
- The journal date comes from the file name at query time (`core/src/vault_dates.rs`). It is not in the `properties` table.
- The wiki has no `index.md`. `wiki_catalogue` builds the list of pages from frontmatter on demand (ADR 0068, decision 10).
- ADR 0042 forbids a new workspace crate that `kimun-notes` depends on, because `kimun-notes` is published to crates.io.
- A multilingual Model2Vec static model is about 512 MB in float32, and community int8 versions are about 64 to 128 MB. The English-only `potion-base-8M` is about 30 MB, but it does not cover Spanish.

## Decisions

### Search

1. The index moves from FTS4 to FTS5 in the same SQLite file. It ranks with the built-in `bm25()` and per-column weights. No second index is added. ADR 0070 has the details.
2. Without a `^` sort, a query with free-text terms is ranked by relevance. A query with only structural operators (`#`, `/`, `%`, `<`, `>`, `=`) keeps a stable order by title.
3. A section is the unit of matching. The score of a note is the best score of its sections.
4. An extra stemmed column adds recall. The indexer detects the language of each section (for example with `whatlang`) and stems it with Snowball (`rust-stemmers`) for English or Spanish. At query time, each term is stemmed in both languages, and either stem can match. The unstemmed column still serves exact words and prefixes, so exact queries stay predictable.
5. The indexer writes two implicit, read-only properties for each note: `date` (the journal date from the file name) and `kind` (`journal`, `wiki`, or `free`). `%date>=2026-03-01` and `%kind=journal` then compile like every other `%` term.
6. `.kimun/synonyms.toml` holds terms and entity aliases that the user writes. The file syncs with the vault. The compiler expands a term inside its own `AND` clause, so `throttling` becomes "throttling or backpressure or flow control", and every term must still match. The query language gets no visible OR.

```toml
backpressure = ["throttling", "flow control", "contrapresión"]
"DH" = "David Howell"
```

7. Core gets a fused search. It takes 1 to 10 query variants, runs each one as a normal Kimün query, and merges the lists with reciprocal rank fusion (RRF): score = Σ 1 / (60 + rank) over the top 50 of each list. Each result carries `matched_by`, the variants that found it. The response carries `weak` and `total_hits`. The planner, `kimun mcp`, and the evaluation script use it. Typed search in the apps uses the single ranked query.
8. Two cases set `weak` to true. In the first, the top 5 results average fewer than 2 matching variants. In the second, the top score is below about 1.5 times the score of result 20. The flag is the only score-based rule. The BGE reranker and the adaptive context cut leave with the server, and the planner LLM ranks the results it reads.

### The agent

9. The agent loop, the LLM clients from `server/src/llmclients`, the tools, and the planner prompt move into the app as the module `tui/src/agent`. It follows the pattern of `tui/src/server_client` in ADR 0042: no new crate, and a CI grep keeps it from naming `crate::` outside its own tree. Core stays free of network code (ADR 0019). The desktop app uses it through `kimun_notes`. ADR 0071 has the details.
10. The providers stay as they are in the server: Anthropic, OpenAI with an optional base URL (this covers Ollama, LM Studio, and llama.cpp), Gemini, Mistral, and OpenRouter. Each provider has one model setting. If the evaluation shows a need, per-role models and escalation to a stronger model come later.
11. The provider, the model, the base URL, and the API key live in one per-machine configuration file in the app's configuration folder. The terminal app, the desktop app, and `kimun mcp` read the same file. The file has mode 0600 on Unix. The standard environment variable of the provider (for example `ANTHROPIC_API_KEY`) overrides the key. The key never goes into the vault, because the vault syncs and can be a public git repository. The OS keychain can come later as an option.
12. The loop keeps the bounds of ADR 0065 and adds the hard caps from the study: 6 tool rounds, 8 `read` calls, about 60,000 tokens of tool output, and 90,000 prompt tokens per request. When a cap is reached, the loop tells the model to answer with what it has. The app shows the token usage after each answer.
13. The planner orients itself with the existing `vault_context` (the property schema and the wiki catalogue) plus a folder tree with note counts. No LLM builds it. The cache order is: system prompt, tool definitions, vault context, then the conversation. Today's date goes in the first user message.
14. The planner has seven tools:
    - `search`: the fused search of decision 7.
    - `read`: a note, or one section of it.
    - `journal`: the entries in a date range.
    - `related`: links, backlinks, and shared tags.
    - `wiki_catalogue`: the list of wiki pages.
    - `propose_action`: an action for the user to confirm (ADR 0067).
    - `write_card`: a card for a note that the planner read (decision 18).
15. The Ask views in both apps keep their interface. Streaming, the `[n]` citations with the source list, the citation notices, wiki lint and ingest, and the action confirmations stay as they are. Only the backend under them changes.

### The MCP server

16. `semantic_search` goes away. `search_notes` takes a `queries[]` list, returns ranked and fused results with `matched_by` and `weak`, and keeps its current single-query form. `kimun mcp` gets `write_card`. The skill and the MCP server instructions change in the same change.
17. With `kimun mcp`, the model of the MCP client (for example Claude Code) is the planner, and Kimün makes no LLM call. The MCP server needs no API key.

### Cards

18. A card is a short structured description of one note: `summary`, `keywords`, `questions`, `entities`, `note_type`, `dates`, and `language`. Its keywords and questions add words that the note itself does not use, so BM25 finds the note by meaning. The card prompt from the study is the starting point.
19. The first release has write-back cards only. When the planner reads a note, it can call `write_card` for that note. The note is already in context, so the card costs only output tokens. The in-app planner and an MCP client use the same tool.
20. `write_card(path, source_hash, card)` makes sure that the card fits the schema. If the note changed after it was read, the tool refuses the card. The app stamps `prompt_version`, `model`, `generated_at`, and `generated_by`. The caller never writes these fields.
21. Each card is one file, `.kimun/cards/<note path>.json`, so it syncs with the vault and never needs to be generated twice. One file per card means that two machines rarely write the same file. If a sync tool leaves a conflict copy, the card whose `source_hash` matches the note wins. Otherwise the later `generated_at` wins.
22. The indexer reads the cards and indexes `summary`, `keywords`, and `questions` with the note. If a query term appears in one section of a note or in its card, the term matches the note. A card replaces the snippet in results where one exists.
23. A wiki page carries its card in frontmatter, because the wiki generator writes the whole page. The loader reads frontmatter for wiki pages and sidecar files for other notes, and gives both the same card type. The generator never writes into notes that the user writes.

### Removing the server

24. The server stays in the repository until the evaluation passes. Then one change removes `server/`, `tui/src/server_client`, and `tui/src/rag`. The same change removes the semantic search views (`tui/src/components/semantic_search.rs`, `gui/src/workspace/semantic.rs`) and the server rows in the configuration screens of both apps. ADRs 0027 and 0029 become superseded. Few servers exist, so no migration is planned.

### Embeddings

25. The first release has no embeddings. The fused search treats a source of results as one ranked list, so embeddings can be one more list later. The `embeddings` cargo feature is off by default. With it on, the app loads a Model2Vec model from a path in the per-machine configuration, so nothing is bundled while you test. ADR 0072 has the details.

## Evaluation

The evaluation reuses the agent-connector question set (`design/specs/agent-connector-questions.md`). Each question gets the paths of the notes that must be found. A script runs the set and reports four numbers for each configuration: recall of the expected notes among the notes read, correct answers, valid citations, and tokens per question.

The configurations are:

1. The current server.
2. Local ranked search only, with no LLM.
3. The in-app loop without embeddings.
4. The in-app loop with the `embeddings` feature on.

A question whose cited note matched only one variant points to thin vocabulary. The thresholds (`weak`, RRF k=60, column weights) are tuned on this set. If configuration 3 matches or beats configuration 1, the server is removed. Otherwise it stays.

## Rollout

1. Core search: FTS5 with BM25, the stemmed column, the implicit `date` and `kind` properties, the synonyms file, relevance as the default order, and the fused search. The terminal app, the desktop app, and `kimun mcp` get ranked results. The index schema version goes up, and the index rebuilds itself (ADR 0007).
2. The agent module: the provider clients and the loop ported from the server onto the local index, the per-machine configuration, and the Ask views on the new backend. The card format, the loader, `write_card`, and the cards in the index come in the same step.
3. `kimun mcp`: the new `search_notes`, `write_card`, and the removal of `semantic_search`, with the skill and the instructions.
4. The evaluation script, and the `embeddings` feature for the test.
5. The removal of the server (decision 24), after the evaluation passes.

## Deferred

These parts of the study wait until the evaluation shows a need, or until the write-back cards are in use:

- The background card pipeline: the settle timers, the significance gate, the queue, the per-note rate limits, and the cross-machine handoff (`Dirty (remote)`).
- Folder and journal rollups, the vault map built from them, and drift detection with `built_from`.
- The spend ledger in `.kimun/usage/` and the monthly and daily budgets. Without a background queue, the user's questions cause all spend, and the caps for each turn bound it.
- Per-role models and escalation to a stronger answer model.
- Bundling an embedding model, and a "related by meaning" view that uses it.
- The OS keychain for the API key.
- Card garbage collection and moving a card on rename. Until then, an orphan card is ignored, because its `source_path` points to no note.

## Open questions

- Do the thresholds hold? Tune `weak`, the RRF constant, and the column weights on the evaluation set.
- Does language detection per section work on short journal sections? If it does not, fall back to stemming every section in both languages.
- Will wiki pages get `keywords` and `questions` in frontmatter all at once, or as each page is updated?

## Amendment, 2026-12-01: a switch for card writing

The study had three indexing profiles: Lean, Balanced and Full. This design has no profile setting. The first release has one behavior: local ranked search on save, and write-back cards during Ask. The background pipeline that Balanced and Full need is deferred.

Write-back cards add output tokens to each Ask, and they write files into the vault. Some users want no generated files in the vault. One switch covers this:

1. `.kimun/retrieval.toml` holds `write_cards = true`. A missing file means `true`. The file is in the vault, so every machine behaves the same.
2. If the switch is `false`, the in-app planner gets no `write_card` tool. The MCP `write_card` tool refuses, and its message names the file. Cards that already exist stay in the index.
3. When the background pipeline arrives, the switch becomes a choice of three: off, on Ask only, and on save. That choice brings Balanced and Full back.

## Amendment, 2026-12-02: the flat rule and card words on sections

Two findings from the final review of the build change this design.

1. Open question: the flat rule of decision 8 needs re-tuning on the evaluation set. With RRF scores, a result that one variant ranks first scores 1/61, and result 20 scores at least 1/80. Their ratio is 1.31, below the 1.5 threshold. So the flat rule can fire only when several variants agree on the top result. Tune the threshold, or compare raw BM25 scores instead, when the evaluation set runs.
2. Decision 22 says a term matches a note when it appears in one section of the note or in its card. A card is its own row in the index, so one query that has a card term and a body term found no single row. The index now also writes the card's keywords and questions into the `keywords` column of every section row of the note. The card row stays, so a query that only card words match still finds the note. The summary is not copied, to keep the index small. An excluded term (`-word`) reads the note's own words only, never the card words.

## Amendment, 2026-12-03: card lifecycle

The item "Card garbage collection and moving a card on rename" in Deferred is now done. Both parts are built: a card moves with its note, and a full scan cleans up orphan cards. The plan is `design/plans/2026-12-03-card-lifecycle-plan.md`. These rules apply.

1. A card is stale when its `source_hash` differs from the note's current source hash. Case does not matter in the comparison.
2. A stale card shows as no card wherever a card summary shows. This covers the agent's search hits, the MCP search hits, and the FIND panel of the TUI and the GUI. The agent then writes a new card on its next read. The prompt, the tool descriptions and the MCP guidance do not change.
3. The index keeps a stale card's words until a new card replaces it. So a rewritten note still matches its old card words until Ask reads it again.
4. A note rename or move moves its card file to the card path of the new note. The file keeps its `source_hash` and gets the new `source_path`. When the rename also rewrote the note's own links, the moved card is stale by rule 1.
5. A directory rename or move moves every card file below the folder in the same way.
6. A note delete removes its card file. A directory delete removes the card folder below it. Card files get no backup, because Ask can write them again.
7. A card that moves onto a path that already has a card file replaces it.
8. Every hook is best-effort. A failure is logged and never fails the rename, move or delete.
9. A note delete removes the conflict copies of its card file with the card. A note or directory rename or move leaves them where they are. A successful reattach of rule 12 removes the conflict copies left at the old path. The orphan cleanup of rule 13 removes them with their card. This stops a copy from becoming the card of a new note made at the old path.
10. The index needs no change. Its rename already moves the card row with the note. The next scan indexes the moved file again.
11. An orphan card is a card file whose note does not exist. Kimün looks for orphans only during a scan of the whole vault, from the root and recursive. A scan of one folder never removes a card, because it does not know every note.
12. Before it removes anything, the scan tries to reattach each orphan. If exactly one note has no card and its source hash equals the orphan's `source_hash`, the card moves to that note, as in rule 4. This keeps the card of a note that a file manager, git or a sync tool moved. Two or more matching notes mean no reattach.
13. An orphan that cannot be reattached is removed with its conflict copies. This happens only when the file arrived on this machine more than 7 days ago. A sync tool can deliver a card before its note, and the grace period keeps that card. The arrival time is the creation time of the file on this disk. It is not the modified time, because sync tools copy the original modified time. When the file system gives no creation time, the modified time stands in. On such a file system, a card that syncs more than 7 days after it was written, and arrives before its note, is lost once. Ask writes it again.
14. Reattach and removal are best-effort. A failure is logged and never fails the scan.
15. A scan whose walk met any read error leaves orphan cards alone. A note it could not read looks missing.
16. Wiki pages are left out of reattach and orphan handling. The card of a wiki page is its frontmatter.
17. Some copy tools keep the creation time of a file. Finder, Time Machine and robocopy do, and iCloud may. With them a card that arrives before its note can be removed before 7 days pass. Ask writes it again.
18. A computer that does not see a note removes its card after the grace period. This happens with a partial sync, iCloud stubs, and symlinked or git-ignored folders. The removal syncs to every computer. Ask writes the card again on its next read.
19. A note moved into the wiki folder takes its card file along. The index then ignores that file, and the page's frontmatter becomes its card at the next edit. A wiki page moved out of the wiki folder keeps its frontmatter card row. The row stays until a reindex (`kimun workspace reindex`), or until Ask writes a card for the note.

Corrected 2026-12-04: the arrival time in decision 13 is the status change time of the file on Linux and macOS, and the creation time on Windows. On macOS, setting a modified time before the creation time also moves the creation time back, so a card that a sync tool delivered late looked old and was removed too soon. The status change time cannot be set by any program. Rule 17 (copy tools that keep the creation time) now applies to Windows only.

## Amendment, 2026-12-04: a move across the wiki border re-indexes the card

This replaces rule 19 of the card lifecycle amendment. A note or folder move that takes a note into or out of the wiki folder now indexes the note's card again at once. A note moved into the wiki gets its frontmatter card. A page moved out of the wiki gets the card from its card file, or no card when it has none. No reindex and no new card is needed.

## Amendment, 2026-12-04: the flat rule is relative to one list

This closes open question 1 of the 2026-12-02 amendment. Variants that agree on the order keep the ratio of one list, about 1.31, whatever their count. So the fixed 1.5 threshold flagged every agreeing result as weak, which is the opposite of what the flag means. The flat rule now compares the top score with the score of result 20 against the best ratio that one ranked list can reach, `(60 + 20) / (60 + 1)`. A result is flat when its ratio is below half of that gain: below `1 + 0.5 × (1.31 − 1)`, about 1.16. Agreeing variants are never flat. Variants that each put a different note first give flat scores and are weak. The share of 0.5 can still be tuned on the evaluation set.

## Amendment, 2026-12-04: Preferences sets the key and the card switch

Preferences, under AI provider, now sets the API key and the `write_cards` switch, in both apps. The key is a write-only field, and the switch is a checkbox that edits `.kimun/retrieval.toml` of the open vault. ADR 0071 does not change. See `design/specs/2026-12-04-llm-preferences-design.md`.

## Amendment, 2026-12-04: generated wiki notes take no card, and the layout is read at vault open

This adds to rule 19 of the card lifecycle amendment, as the move amendment above replaced it. The source is OKF decision 31. It says that the generated `index` and `log` notes of a wiki are not pages and carry no card.

1. `write_card` now refuses a note named `index` or `log` under the declared wiki folder and outside its sources folder. The error is `CardError::Invalid`. Before this, such a note could take a card file when card writing was on.
2. A card file that someone places by hand next to such a note is still indexed. The refusal is in `write_card` only.
3. Five checks read the wiki layout that the index reads when the vault opens. They are the two guards in `write_card`, the card summary, the scan, and the index card filter. The two guards refuse a wiki page and a note with a reserved name. So after `wiki init`, a new page can still take and index a card file until the vault is opened again.
4. The guard matches the names `index` and `log` only. A declared log note with another name, such as `changes.md`, is not a wiki page and still takes a card. That card goes stale each time the log changes. `wiki check` already flags a log with another name.
