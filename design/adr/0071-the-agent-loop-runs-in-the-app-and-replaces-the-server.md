# 0071. The agent loop runs in the app and replaces the server

Date: 2026-12-01

## Status

Accepted. It keeps the bounded loop of ADR 0065, but the loop reads the local index, not data pushed to a server. It keeps the action model of ADR 0067. It follows ADR 0042 for where the code lives and ADR 0019 for keeping core free of network code. After the server goes, ADRs 0018, 0020, 0024, 0025, 0026, 0046, 0059 and 0066 have no subject. The `weak` flag of ADR 0070 supersedes ADRs 0027 and 0029. The design is in `design/specs/2026-12-01-local-retrieval-design.md`.

## Context

Ask, semantic search, and the wiki lint and ingest need the Kimün server. The server holds the embedding model, the vector store, the reranker, and the LLM client. The user must install it, run it, and keep the vault pushed to it. Few users run one.

The goal is to answer questions inside the terminal app, the desktop app, and `kimun mcp`. Nothing extra is installed, and the user picks the provider.

The server already has a bounded tool loop and clients for five providers. ADR 0042 forbids a new workspace crate that `kimun-notes` depends on, because `kimun-notes` is published to crates.io.

## Decision

1. The agent loop, the provider clients, the tools, and the planner prompt move to the module `tui/src/agent`. They are ported from `server/src/agent.rs` and `server/src/llmclients`. The module uses the local index through core.
2. The module follows the pattern of `tui/src/server_client`. The CI module-boundary grep covers it, so it never names `crate::` outside its own tree and stays extractable. The desktop app uses it through `kimun_notes`.
3. The providers are the five that the server supports: Anthropic, OpenAI with an optional base URL, Gemini, Mistral, and OpenRouter. Each has one model setting.
4. One per-machine configuration file holds the provider, the model, the base URL, and the API key. The terminal app, the desktop app, and `kimun mcp` share it. The file has mode 0600 on Unix. The standard environment variable of the provider overrides the key. The key never goes into the vault.
5. The loop has hard caps for each turn: 6 tool rounds, 8 note reads, about 60,000 tokens of tool output, and 90,000 prompt tokens per request. At a cap, the loop tells the model to answer with what it has.
6. The Ask views keep their interface: streaming, `[n]` citations, the citation notices, wiki lint and ingest, and the action confirmations. Only the backend changes.
7. `kimun mcp` gives the model of an MCP client the same tools and makes no LLM call itself. `semantic_search` goes away, and `search_notes` takes several queries and returns fused, ranked results.
8. The planner can write a card for a note it read, with `write_card`. Cards are files in `.kimun/cards/` and sync with the vault.
9. The server stays in the repository until the evaluation in the design passes. Then one change removes it, its client, the sync code, the semantic search views, and the server rows in the configuration screens.

## Considered options

- A new crate, `kimun-agent`. Rejected by ADR 0042. It must be published forever, or it must not be a crate.
- The agent code in core behind a feature flag. Rejected by ADR 0019. Core stays free of network code and API keys.
- MCP first, with Ask in the apps later. Rejected. If the server goes first, the apps lose Ask. The user also wants the three frontends equal.
- Keep the server as an optional backend. Rejected. Two backends under the Ask view double the test surface, and few servers exist.
- Anthropic only. Rejected. The user picks the provider, and an OpenAI-compatible base URL gives a fully local option.
- The OS keychain for the key. Deferred. It is unreliable on Linux without a desktop session and over SSH, where the terminal app must work.

## Consequences

- `kimun-notes` gains the provider clients and their dependencies. It already has `reqwest`.
- The desktop app needs no new HTTP stack, because it already uses the server client through `kimun_notes`.
- A user without an API key and without an MCP client gets ranked local search and no Ask. The Ask action says why.
- If the user asks a question, the app spends tokens, and the caps bound each turn. At other times, it spends nothing. A spend ledger and budgets wait for the background card queue.
- The user's notes go to the provider that the user picks. With a local OpenAI-compatible endpoint, nothing leaves the machine.
- The server, its configuration rows, the sync code, and the semantic search views are deleted. Few servers exist, so no migration is planned.

## Amendment, 2026-12-03: the server is removed

The server is removed. The change took out these parts: the server crate (`server/`), its client (`tui/src/server_client`) and the background sync, the semantic search view in both apps, the Server section of Preferences in both apps, the `rag:` status in the footer, the `kimun server` command, the server update of ADR 0059, and the installer `install-server.sh` with its workflow `build-server.yml` and its release series `kimun_server-v*`. Ask uses only the agent loop and the provider in `llm.toml`. An existing `config.toml` with `kimun_server_url` or `kimun_server_token` still loads. The app ignores the keys and drops them the next time it saves the file. Old releases of the server stay on GitHub, and `kimun_server_client` 0.1.0 to 0.2.1 stay on crates.io.

## Amendment, 2026-12-04: which records lost their subject

The Status line says that ADRs 0020 and 0066 have no subject after the server goes. That is not correct. ADRs 0019, 0020 and 0066 were amended, not superseded. Parts of each still hold: core stays free of network code (0019), the Vault ID stays (0020), and the agent connector never changes the machine (0066). ADRs 0018, 0024, 0025, 0026, 0046 and 0059 are superseded.

## Amendment, 2026-12-04: the two catalogue renderers and the full list of superseded records

The in-app agent and the MCP server each list the wiki catalogue with their own renderer. This is on purpose. The MCP tool lists up to `limit` pages, 200 (`CATALOGUE_CAP`) by default, and the caller can ask for more. It adds a page-type column. The in-app tool keeps at most 1000 entries (`MAX_CATALOGUE_ENTRIES`) and returns them in pages of at most 12,000 characters. The MCP cap is a page count the caller sets. The in-app caps are fixed and bound the size of a tool result. A shared cap would change what the model sees in one of the two tools. The agent now takes core's catalogue types, but it keeps its own renderer.

The list of superseded records is now complete. ADRs 0018, 0022, 0024, 0025, 0026, 0027, 0028, 0029, 0046 and 0059 are superseded by this ADR. The earlier 2026-12-04 amendment names 0018, 0024, 0025, 0026, 0046 and 0059. This amendment adds 0022, 0027, 0028 and 0029. The Status lines of 0027 and 0029 already name this ADR. The Status line of ADR 0071 names the `weak` flag of ADR 0070 as the cause for those two. Both causes hold.
