# Structural follow-up after the server removal

Status: draft, 2026-12-04.

## Intent

A code review of the `no-llm-server` branch ran on 2026-12-04. It looked at clarity, encapsulation, module boundaries and code reuse. Its findings cost contributors time, not users. This work closes the findings that are worth the change, after the branch merged to `main`.

Most tasks move code or narrow types, and they change no behavior. Three tasks fix behavior that users or the model can see. Each of those tasks is marked, and it adds a test that fails before the fix.

The detailed review files were lost with the branch worktree. This record holds the findings again. Each finding was checked against `main` at `b8aac3a3`.

## Goals

- Remove the second set of wiki and proposal types that the agent kept from the server.
- Remove dead fields and dead branches in Ask.
- Make the core layers import only downward, and gather the wiki page vocabulary in one place.
- Fix the three behavior gaps that the checks found: SF5, SA9 and P7.
- Correct the records that the review found wrong: ADR 0071, ADR 0072 and the local retrieval spec.

## Non-goals

- Section embeddings for Ask. That is feature work with its own design.
- The release note for the server removal.
- The test temp folder leak in `/dev/shm/kimun-tmp`. That is a separate hygiene task.

## Anti-goals

- A move task that changes behavior. If a move task needs a test change other than a rename, the task stops and reports.
- One shared catalogue cap for the in-app tool and the MCP tool. The two caps measure different things, so one cap changes what the model sees.

## Constraints

- The LLM preferences plan (`design/plans/2026-12-04-llm-preferences-plan.md`, not built yet) modifies `tui/src/agent/config.rs`. Every task that touches that file, `tui/src/agent/llm.rs` or `tui/src/cli/commands/llm.rs` runs last, after LLM preferences merges.
- Every task names the existing tests that prove its behavior is unchanged.
- The repository rules in `CLAUDE.md` apply. Path work stays in core, and core's public API uses `VaultPath`.

## Approaches

Three orders were considered.

1. Run the whole plan now, in the order of the handoff. This conflicts with LLM preferences in `agent/config.rs`.
2. Wait until LLM preferences merges, then run the whole plan. This is safe, but it holds back work that does not touch that file.
3. Run the plan now, and move the three config items to a last task that waits for LLM preferences.

The owner picked approach 3.

For the three behavior fixes, two options were considered: keep them in this plan, or move them to a separate fix plan. The owner picked to keep them in this plan, because each fix touches the same files as a move task next to it.

## Findings and verdicts

Likelihood and impact describe how contributors meet the code, unless the row says "user". Cost is the rough size of the change.

| ID | Finding | Likelihood | Impact | Cost | Verdict | Task |
|----|---------|-----------|--------|------|---------|------|
| SA2 | A proposal passes through three types, and `description` becomes `summary` on the way | Occasional | Confusion | About 6 files, net -110 lines | Fix | 1 |
| SA4 | `AskEngine` has one variant. `AskSource::score` is always 0 and `date` is never set | Common | Confusion | TUI and GUI, net -150 lines | Fix | 2 |
| SF7 | GUI `result_row` score parameter and TUI `query_list_panel` server branch are dead | Common | Confusion | 2 files | Fix | 2 |
| SF6 | Both Ask views call `complete_with_review` and then `set_usage` | Rare | None | About 15 lines | Fix | 2 |
| D6 | About 45 doc comments say "engine" alone for the Ask engine | Occasional | Cosmetic | Comments only | Fix | 2 |
| SA8 | `AskJob.vault` repeats the engine's vault | Rare | Confusion | About 10 functions, tests use `None` on purpose | Skip | - |
| SA1, P2 | The agent keeps the server's wiki types, with string paths and string severity | Occasional | Confusion | 6 files, net -150 lines | Fix the types. Document the two catalogue renderers | 3 |
| SA10 | A copy of `plural` in `agent/catalogue.rs` | Rare | None | 4 lines | Fix | 3 |
| P4 | The ADR 0071 amendment leaves out 0022, 0027, 0028 and 0029 | Rare | Confusion | One sentence | Fix | 3 |
| P5 | Two `MAX_QUERIES` constants, in core and in the agent | Rare | None | 6 lines | Fix | 4 |
| SA9 | User: the system prompt says "4 to 10 variants" and the search tool says "1 to 10 queries" | Common, every Ask | The model can send one query, so search is weaker | 1 to 2 files, prompt snapshots | Fix: make the counts agree | 4 |
| SC2 | The index imports `wiki` and `vault_journal`, and `nfs` imports `wiki_okf` | Occasional | Confusion | About 8 files, mostly imports | Fix | 5 |
| SC3, SC13 | The wiki page vocabulary is in five modules. `Card` holds the index row format | Occasional | Confusion | About 50 lines | Fix | 5 |
| P7 | User: with card writing on, the agent can write a card for the wiki `index.md` or `log.md` | Occasional | Noise in search and Ask results, and a card that goes stale on every index rewrite | `vault_cards.rs`, about 15 lines and one test | Fix | 6 |
| SC11 | After `wiki init`, a new page can take and index a card until the vault reopens | Rare | Noise in search | Five checks read the layout from vault open | Document | 6 |
| SC6 | About 130 lines of orphan card rules sit inside `VaultSync` | Occasional | Confusion | Move, no logic change | Fix | 7 |
| SC8 | The source hash is compared without case at four sites | Rare | None | About 15 lines | Fix | 7 |
| SC9 | `Synonyms` and `read_synonyms` are public with no outside user. `read_retrieval_settings` is a free function | Rare | Confusion | About 15 lines | Fix | 8 |
| SC1 | Two string-prefix copies of `VaultPath::relocated` | Occasional | None | 2 files, -25 lines | Fix | 9 |
| SC4 | `matched_by` reports an embedding list as `queries.len() + i`, and the field doc is wrong | Rare | Confusion | Core, TUI runner, MCP, about 40 lines | Fix | 10 |
| SF4 | `MoveReport` is a tuple, and two dialogs unpack it with the same 12 lines | Occasional | Confusion | 4 files, about 30 lines | Fix | 11 |
| SF2 | The Ask availability glue repeats, also inside `EditorScreen::new` | Occasional | Confusion | 1 file for the cleanup | Fix the `EditorScreen::new` repeat only. Skip a shared helper | 12 |
| P3 | ADR 0072 and two `Cargo.toml` comments say the app loads the Model2Vec model. Only the eval runner loads it | Rare | Confusion | About 6 lines | Fix | 13 |
| SF10 | The eval runner hashes two different inputs for its cache keys | Rare | A slower eval run | 1 file, about 12 lines | Fix | 13 |
| SA4, config | Five public functions in `agent/config.rs` have no caller. Private `save_to` writes over an `llm.toml` that does not parse | Rare | None today, because nothing calls `save_to` | About 1 file | Fix | 14 |
| SA7 | The provider is a string in `agent/llm.rs`, and the "unknown provider" message is written twice | Rare | None | About 40 lines | Fix. Skip the `Debug` merge | 14 |
| SF5 | User: `kimun llm set` and Ask use different rules for the key. With `openai` and a base URL on the provider's own host, the CLI hides the key hint and Ask fails with "no API key" | Rare | A confusing failure | About 20 lines and one test | Fix | 14 |
| SC5 | Pin and card hooks are called in pairs at four sites | Rare | None | - | Skip until a third sidecar file arrives | - |
| SC7 | Two folder walks with different error rules | Rare | None | - | Skip | - |
| SC10 | Each `.kimun/` file builds its own path and label, at 8 sites | Rare | None | 7 files | Skip | - |
| SF8 | The GUI reopens the workspace on an `llm.toml` save | - | - | - | Skip. The TUI does the same | - |
| SF9 | The GUI builds the load-error line twice | Rare | Cosmetic | 2 files | Skip | - |

## Decisions on the how

- Tasks 1 to 13 run now. Task 14 waits until LLM preferences merges.
- Task 1 lets cards hold the agent's `Proposal` directly. The field name is `description`.
- Task 2 needs a new marker for a review row, because `is_review` uses `score == 0.0` today.
- Task 3 uses core's `WikiDeclaration`, `WikiRule`, `Severity`, `CatalogueEntry` and `CatalogueGroup`. The in-app catalogue and the MCP catalogue keep their own renderers and caps. An ADR 0071 amendment records why. The same amendment fixes P4.
- Task 4 builds both counts in the search tool text from the shared constant, in the form that the MCP `search_notes` description uses: "4 to 10, 1 to 10 allowed". The prompt snapshots change with it.
- Task 5 moves the reserved note names and property names into `nfs/wiki_declaration.rs`. `is_wiki_page_of` becomes a `WikiDeclaration` method. `journal_date_in` moves into `dates.rs`. The `Card` index row methods become free functions in `index/cards.rs`.
- Task 6 makes `write_card` refuse a reserved note under the wiki folder, after OKF decision 31. A note named `index.md` outside the wiki still takes a card. A dated amendment to `design/specs/2026-12-01-local-retrieval-design.md`, next to rule 19, records SC11 and the same gap in `card_summary` and `write_card`. It also records that a card file placed by hand next to a wiki `index.md` is still indexed.
- Task 10 adds `MatchedBy { Query(usize), Embedding(usize) }` in core. The index numbers stay inside core.
- Task 14 adds `LlmFields::needs_key()` and uses the config rule (`is_other_host`) in both places.

## Left to the builder

- The exact names of new helpers and the marker for a review row.
- The split of a task into steps.
- The order of tasks 7 to 13. Tasks that share no files can run in any order.
- Whether the SC13 half of task 5 fits. If it grows the task past about 80 lines, skip it and say so.

## Amendment, 2026-12-04: after the LLM preferences merge

Tasks 8 and 14 ran after the LLM preferences merge, not with tasks 1 to 13. Task 8 keeps `read_retrieval_settings_blocking` and `write_write_cards` as exported free functions. Preferences uses them with a workspace path and no open vault. Only the async reader became `NoteVault::retrieval_settings()`. Task 14 adds `needs_key(provider, base_url)` as a free function with an `LlmFields::needs_key()` method. It is used at three sites, because LLM preferences added the Preferences key hint as a third copy of the rule. The GUI lint review row now shows the note's name, as the terminal app does. The reader header of a review row shows the note's name in both apps. Before, the GUI header showed the path and the terminal header was blank. The unknown provider error of `kimun llm set --provider` now uses the same wording as the one for `llm.toml`.

SC2 leaves one import in both directions: `dates` imports `VaultPath` from `nfs` for `journal_date_in`, and `nfs::backup` imports `dates`. Both are leaf helpers, so the cycle costs nothing today. Moving `journal_date_in` again is not worth the change.
