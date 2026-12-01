# 0065. The answer is a bounded tool loop over pushed data

Date: 2026-11-25

## Status

Accepted. It amends the "no query-rewrite round-trip" reasoning in `build_retrieval_query` and the retrieval shape that design/adr/0027 and design/adr/0029 assume.

## Context

`answer` runs one pass: embed the question, pull a pool of 80 chunks, apply the context cut, make one LLM call. For a follow-up, the last turn is added to the search text. The code keeps this free of LLM calls on purpose, so it adds no latency and behaves the same on every backend.

Two failures follow from that shape:

- A vector search cannot filter by time. A question about "last week" does not retrieve last week's journal entries, because similarity says nothing about dates.
- A single retrieval has no second look. A note that only becomes relevant after the first results are read (a linked note, the rest of a note) is never fetched.

The goal is an assistant that picks the notes that fit the request. When it adds its own knowledge, it must say so.

## Decision

The answer step is a bounded loop in which the LLM calls retrieval tools.

- **Loop.** At most 5 tool rounds, then the model must answer with what it has. One turn runs at most 4 tool calls, and extra calls get an error result. The first `search` always runs without being asked, using the conditioned query that exists today, so a simple question costs what it costs now.
- **Tools.** There are four. `search` takes query text. It also takes optional filters: a note-date range, a date property key or "journal", a folder, and tags. `list_date_keys` lists the date property keys in the vault. `read_note` returns a whole note or one section. `related_notes` returns outgoing links and backlinks. Every tool is locked to the asking vault's collection. Tool results have a size cap.
- **Where it runs.** In the server, over fields that Kimun pushes with each note: note dates, tags and outgoing links. The folder is not a pushed field. The server takes it from the pushed path. The server still never reads the vault (design/adr/0018). The fields come from the note text. When a property or a link changes, the existing full-text hash already changes. Clients push links as written. When a tool runs, the server resolves them. A link to a note created later then starts to resolve with no re-push.
- **Note date.** The date in a journal filename, or any date-typed property. Each date keeps the name of its source. The model picks the key, and the `search` filter takes the key or "journal".
- **Driving the model.** Native tool calling on the three wires (OpenAI-compatible, Anthropic, Gemini). If an endpoint rejects tools, the server answers in a single pass as it does today. If the model returns malformed calls twice in a row, the server also answers in a single pass. The trail says so.
- **Today's date.** The client sends its local date with the question. The server puts it in the prompt. A request without it falls back to the server clock. When a range is not clear, the model prefers the previous seven full days ending yesterday and states the range it used.
- **Disclosure.** Citations still mark claims from the notes. The prompt requires a label ("Not from your notes:") on passages from the model's own knowledge. When the loop ends with no relevant chunk, the server adds a fixed notice that no notes matched. When the final answer cites none of the notes, the server adds a second fixed notice, `NO_CITATION_NOTICE`, because the first search always keeps at least one chunk.
- **Trail.** Each search and each read is recorded as a plain-words step, stored with the turn. A new streaming endpoint sends steps as they happen and then the answer with sources and the full trail. The one-shot `/api/answer` stays, runs the same loop, and returns the full trail in its JSON.
- **Sources.** The sources of a turn are the chunks that the loop gathered and used. The server merges them and numbers them once at the end. Each `[n]` citation then points into one list, as it does today.

## Considered options

- **One planning call before retrieval.** It fixes "last week" for one extra round trip. It cannot fix the second-look case. Rejected as the whole answer, kept in mind as the cheap shape of the fallback.
- **Loop in the client over core.** It reaches the full index (every query operator, properties, backlinks). Rejected: every frontend must host the loop, or core must call the server for the LLM, and the server stops owning answering.
- **Server calls tools back into the client.** Rejected: it needs a two-way channel. If the client is offline or the server is shared, it fails.
- **Text protocol instead of native tool calls.** It reaches models with no tool support. Rejected: models are trained on their own tool format, so native calls are usually more reliable, and a weak model fails either way. The fallback covers models without tools.
- **Modified time as a note date.** Rejected: a sync or a reformat changes it for every note at once.
- **Structured answer parts marked "from notes" or "from model".** The most reliable disclosure. Rejected for now because it changes the API and every frontend.

## Consequences

- Answers cost more LLM round trips than before. The first search is automatic, so only questions where the model asks for more pay for it.
- The LLM client grows from "prompt in, text out" to a message-and-tools exchange on each wire. This is the largest piece of new code.
- Kimun must push more per note (dates, tags, links). The server builds the reverse link direction (backlinks) from the pushed links.
- Few servers are deployed, so there is no migration. When this feature ships, the hash does not change. On SQLite (the default store) the server drops and recreates its `chunks` table on the first start, because the column layout differs. Every client then re-pushes all notes once, and older notes get dates, tags and links. The cost is one full re-embedding. On Qdrant, older points keep no metadata until their note changes, and they lose their journal date on read. Qdrant also refuses filtered searches.
- The model's judgment is not covered by tests. The deterministic parts are: date-range filters, tool results, the size cap, the step cap and the fallback, all tested with a fake model that returns scripted tool calls. A fixed question set on a real vault follows once real trails exist.
- The fallback has one retry. If the single-pass answer fails after extra chunks were gathered, the server retries once with only the first-search chunks.
- Each call to the model fails after 10 minutes. A whole answer has no time limit. One answer can make up to 8 model calls. If the app stops waiting, the server cancels a streamed answer. A polled answer keeps running.
- The Qdrant store keeps the pushed metadata but refuses filtered searches. On Qdrant the model can only search without filters. SQLite is the default store and supports all filters.
- Amendment: `POST /api/embeddings` takes the same filters (`date_from`, `date_to`, `date_key`, `folder`, `tags`) through the shared `tools::parse_filter`, and `/health` reports `search_filters: true`. Qdrant refuses them with the same error.
