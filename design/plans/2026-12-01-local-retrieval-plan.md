# Local retrieval without the server: implementation plan

> For agentic workers: REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: The terminal app, the desktop app, and `kimun mcp` get ranked local search and an in-app Ask agent. Then the Kimün server can go.

Architecture: Core moves its full-text table to FTS5, ranks with `bm25()`, and adds a fused multi-query search and card files. The module `tui/src/agent` holds the provider clients and the tool loop, ported from `server/src/llmclients` and `server/src/agent.rs`, and it reads the local index through core. The Ask views get one backend seam, so that the server and the agent can run side by side until the evaluation passes.

Tech stack: Rust, sqlx 0.8 with bundled SQLite (FTS5 is compiled in), `whatlang`, `rust-stemmers`, `reqwest` 0.12, rmcp 1.8, `model2vec-rs` behind a feature.

Spec: `design/specs/2026-12-01-local-retrieval-design.md`, with ADRs 0070, 0071 and 0072.

## Global constraints

- Core owns every filesystem operation on vault content. Card files and `.kimun/synonyms.toml` live in `core/src/nfs`. The per-machine `llm.toml` write goes through `kimun_core::system` (CLAUDE.md, ADR 0044).
- Core public APIs take `VaultPath` for vault paths and `SystemPath` for host paths. Never hardcode `.md` or `/`.
- Core gets no network code and no API keys (ADR 0019). No new workspace crate (ADR 0042).
- `tui/src/agent` never names `crate::` outside `crate::agent::`. The CI boundary grep covers it.
- RRF constant k = 60. Each variant contributes its top 50. `search` returns at most 40 results. 1 to 10 variants for each call.
- Two cases set `weak` to true. In the first, the top 5 average fewer than 2 matching variants. In the second, the top score is below 1.5 times the score of result 20.
- Agent caps for each turn: 6 tool rounds, 4 calls for each round (ADR 0065), and 8 `read` calls. Tool output has a cap of 60,000 estimated tokens. Each request has a cap of 90,000 estimated prompt tokens. Estimate tokens as characters divided by 4.
- Card files: `.kimun/cards/<note path>.json`. Card fields: `summary` (max 60 words), `keywords` (8 to 20), `questions` (3 to 6), `entities` (typed), `note_type`, `dates`, `language`.
- `note_type` is one of: meeting, decision, idea, reference, howto, reflection, log, plan, todo, research, other. `entities[].type` is one of: person, project, organization, technology, place, other.
- The API key never goes into the vault. `llm.toml` has mode 0600 on Unix. The provider environment variable overrides the key.
- The evaluation question file stays outside the repository, because it names notes in a private vault.
- The owner commits. Each task ends with the seven CI gates green and a suggested commit message. Do not commit.

The seven gates, run from the repository root after `find core server tui gui -name '*.rs' -exec touch {} +`:

```bash
cargo fmt --all -- --check
python3 .github/scripts/check-host-fs.py
cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test --workspace
# plus the module-boundary grep from .github/workflows/check.yml
```

## Review focus

1. A note with a frontmatter `date` property in the journal folder. The user value wins over the implicit `date`. Test in Task 4.
2. The user moves the journal folder or edits `.kimun/wiki.toml`. Implicit `date` and `kind` must not go stale. Test in Task 4.
3. A card arrives by sync while its note does not change. The next scan must index it. Test in Task 7.
4. The note hash must be the same on two machines, or every synced card looks stale. Test in Task 7 that the hash does not depend on the path or the modified time.
5. A query can hold only an excluded term (`-kafka`) or only operators. It keeps its old result set and gets the stable title order, not a relevance order. Test in Task 2.

---

## Phase 1: core search (spec decisions 1 to 8, 18 to 23)

### Task 1: FTS5 table and accent folding

Files:
- Modify: `core/src/index/mod.rs` (`VERSION` at :156, `create_tables` at :1080, `fts4_quote` at :2600, `add_fts_field_query` at :1275)
- Test: `core/src/index/tests.rs`

Interfaces:
- Produces: the FTS5 table `notesContent(path UNINDEXED, breadcrumb, text, stemmed, keywords)` with `tokenize = 'unicode61 remove_diacritics 2'`. `stemmed` and `keywords` stay empty until Tasks 3 and 7. `fn fts5_quote(term: &str) -> String` replaces `fts4_quote`.

- [ ] Step 1: Write the failing tests.

```rust
#[tokio::test]
async fn accented_query_matches_unaccented_text() {
    let (_d, index) = open_temp().await;
    index.apply(added(&[note("a.md", "Fui al cafe")])).await.unwrap();
    let hits = index.search("café").await.unwrap();
    assert_eq!(paths(&hits), vec!["a.md"]);
}

#[tokio::test]
async fn schema_version_is_0_20() {
    let (_d, index) = open_temp().await;
    assert_eq!(index.stored_version().await.unwrap(), "0.20");
}
```

- [ ] Step 2: Run `cargo test -p kimun_core index::tests::accented_query`. Expected: FAIL, because the query `café` is not folded.
- [ ] Step 3: Set `VERSION` to `"0.20"`. Create the table with FTS5 and the columns above. Rewrite `fts5_quote` for FTS5 string syntax (wrap in `"`, double inner `"`). Use FTS5 column filters: plain terms match `{breadcrumb text keywords}` (FTS4 matched every column, so heading words keep matching), `@` terms match `breadcrumb`. If no reader for the stored version exists, add `stored_version()` as `pub(crate)`.
- [ ] Step 4: Run `cargo test -p kimun_core`. Expected: all pass, including every existing search and prefix test (ADR 0006 whole-token and `*` behavior stays).
- [ ] Step 5: Run the seven gates. Suggested message: `feat(core): move the full-text index to FTS5 with accent folding`.

### Task 2: BM25 ranking and the default order

Files:
- Modify: `core/src/index/mod.rs` (`search` at :524, the sort at :561 to :599)
- Modify: `docs/content/using-kimun/search.md` (one paragraph on the order)
- Test: `core/src/index/tests.rs`

Interfaces:
- Produces: `pub(crate) async fn search_scored(&self, query: &str) -> Result<Vec<ScoredNote>, DBError>` with `pub struct ScoredNote { pub entry: NoteEntryData, pub content: NoteContentData, pub score: Option<f64> }`. If the query has free-text or `@` terms, `score` is `Some`. Otherwise it is `None`. Higher is better (negate SQLite `bm25()`). `search()` keeps its signature and returns `search_scored` without the scores.
- Column weights for `bm25(notesContent, 0, 1.5, 1.0, 0.5, 2.0)`: path, breadcrumb, text, stemmed, keywords. Store them as one `const BM25_WEIGHTS`.

- [ ] Step 1: Write the failing tests.

```rust
#[tokio::test]
async fn free_text_results_are_ranked_by_relevance() {
    // "b.md" says "backpressure" three times, "a.md" once.
    let hits = index.search("backpressure").await.unwrap();
    assert_eq!(paths(&hits), vec!["b.md", "a.md"]);
}

#[tokio::test]
async fn note_score_is_its_best_section() { /* a note with one strong section beats a note with two weak ones */ }

#[tokio::test]
async fn operator_only_query_is_ordered_by_title() {
    let hits = index.search("#rust").await.unwrap();
    assert_eq!(titles(&hits), vec!["Alpha", "Beta", "Gamma"]);
}

#[tokio::test]
async fn exclusion_only_query_is_ordered_by_title() { /* "-kafka" */ }

#[tokio::test]
async fn explicit_sort_wins_over_relevance() { /* "backpressure ^title" */ }
```

- [ ] Step 2: Run `cargo test -p kimun_core index::tests::free_text_results`. Expected: FAIL.
- [ ] Step 3: Keep the `INTERSECT` query for the result set. If the terms hold free text or `@` terms, run one scoring query with the positive match expression: `SELECT path, MIN(bm25(...)) FROM notesContent WHERE notesContent MATCH ? GROUP BY path`. Join the scores in Rust. Order: explicit `^` sort, then score descending, then title. Without scores, order by lowercase title.
- [ ] Step 4: Run `cargo test -p kimun_core`. Expected: PASS. Fix any older test that asserted the old arbitrary order by sorting its expectation, not by changing the code.
- [ ] Step 5: Update `search.md`: plain searches are ranked by relevance, operator-only searches are sorted by title, `^` still wins. Run the seven gates. Suggested message: `feat(core): rank searches by BM25`.

### Task 3: Stemmed column for English and Spanish

Files:
- Create: `core/src/note/stemming.rs`
- Modify: `core/Cargo.toml` (add `whatlang`, `rust-stemmers`), `core/src/note/walk.rs` (`chunks_from_text_lines` at :1809), `core/src/index/mod.rs` (`ChunkRow` at :2486, the match builder)
- Test: inline tests in `stemming.rs` and `core/src/index/tests.rs`

Interfaces:
- Produces: `pub(crate) fn stem_text(text: &str) -> String`. It detects the language with `whatlang` and stems English or Spanish. For any other language, or a low-confidence result, it stems in both and joins them.
- Produces: `pub(crate) fn stem_term(term: &str) -> [String; 2]`, the English stem and the Spanish stem, lowercase and accent-folded.
- The match expression for one positive term becomes `({breadcrumb text keywords} : "t" OR stemmed : "en" OR stemmed : "es")`. A term with `*` skips the stemmed part.

- [ ] Step 1: Write the failing tests.

```rust
#[test]
fn spanish_section_is_stemmed_in_spanish() {
    assert!(stem_text("las canciones cantadas").contains("cancion"));
}

#[tokio::test]
async fn inflected_query_matches_through_stems() {
    // a.md: "we throttled the consumer"
    assert_eq!(paths(&index.search("throttling").await.unwrap()), vec!["a.md"]);
}

#[tokio::test]
async fn exact_match_outranks_stem_match() {
    // a.md: "throttling", b.md: "throttled"; query "throttling"
    assert_eq!(paths(&index.search("throttling").await.unwrap()), vec!["a.md", "b.md"]);
}

#[tokio::test]
async fn prefix_query_does_not_use_stems() { /* "thrott*" matches through text only */ }
```

- [ ] Step 2: Run `cargo test -p kimun_core stemming`. Expected: FAIL, the module does not exist.
- [ ] Step 3: Implement both functions. Fill `stemmed` for each chunk as the batch is built. If Task 1 already shipped in a release, set `VERSION` to `"0.21"`. Otherwise keep `"0.20"`.
- [ ] Step 4: Run `cargo test -p kimun_core`. Expected: PASS.
- [ ] Step 5: Run the seven gates. Suggested message: `feat(core): stem English and Spanish text for recall`.

### Task 4: Implicit `date` and `kind` properties

Files:
- Modify: `core/src/index/mod.rs` (`NoteBatch::push` at :2290, `appData`), `core/src/vault_journal.rs`, `core/src/vault_wiki.rs`, and the place where `NoteVault` opens its index
- Test: `core/src/tests/vault.rs`

Interfaces:
- Consumes: `NoteVault::journal_date(&VaultPath) -> Option<NaiveDate>`, `WikiDeclaration::wiki_path()`.
- Produces: `pub(crate) struct ImplicitProps { journal: VaultPath, wiki: Option<VaultPath> }`, which the vault passes to the index at open time. `appData` row `implicit_fingerprint` holds both paths. A different fingerprint at open time rebuilds the index, as a version change does.
- Rules: `date` is the journal date. `kind` is `journal`, `wiki`, or `free`. If the note has the same key in frontmatter, the indexer writes nothing for that key. Both are typed like frontmatter values, so `%date>=2026-03-01` works with `value_num`.

- [ ] Step 1: Write the failing tests.

```rust
#[tokio::test]
async fn journal_note_gets_implicit_date_and_kind() {
    // journal/2026-03-14.md
    assert_eq!(search_paths(&vault, "%date>=2026-03-01 %kind=journal").await, vec!["journal/2026-03-14.md"]);
}

#[tokio::test]
async fn frontmatter_date_wins_over_implicit_date() { /* journal/2026-03-14.md with date: 2025-01-01 */ }

#[tokio::test]
async fn wiki_page_gets_kind_wiki() { /* with .kimun/wiki.toml */ }

#[tokio::test]
async fn changing_the_journal_folder_rebuilds_implicit_props() { /* reopen with a new journal path; the old note is no longer kind=journal */ }
```

- [ ] Step 2: Run `cargo test -p kimun_core implicit`. Expected: FAIL.
- [ ] Step 3: Implement the rules and the fingerprint check.
- [ ] Step 4: Run `cargo test -p kimun_core`. Expected: PASS.
- [ ] Step 5: Add `date` and `kind` to the property section of `docs/content/using-kimun/search.md`. Run the seven gates. Suggested message: `feat(core): index implicit date and kind properties`.

### Task 5: Synonyms file

Files:
- Create: `core/src/nfs/synonyms.rs` (follow `core/src/nfs/saved_searches.rs`)
- Modify: `core/src/index/mod.rs` (the term match builder), `core/src/vault_search.rs` (`search_notes` at :189)
- Modify: `docs/content/using-kimun/search.md`
- Test: inline in `synonyms.rs`, plus `core/src/tests/vault.rs`

Interfaces:
- Produces: `pub struct Synonyms` with `pub fn expand(&self, term: &str) -> Vec<String>`. The term itself comes first. Matching is lowercase and accent-folded, and it works in both directions: a listed synonym also expands to its head word and its siblings.
- Produces: `pub async fn read_synonyms(workspace_path: &SystemPath) -> Result<Synonyms, FSError>`. A missing file gives empty synonyms. A parse error gives `FSError::SerializationError`.
- File format: a TOML table where each value is a string or a list of strings. A multi-word synonym becomes an FTS5 phrase.
- The index search takes `&Synonyms`. `NoteVault::search_notes` reads the file on each call.

- [ ] Step 1: Write the failing tests.

```rust
#[test]
fn synonym_expands_both_ways() {
    let s = Synonyms::from_toml(r#"backpressure = ["throttling", "flow control"]"#).unwrap();
    assert_eq!(s.expand("throttling"), vec!["throttling", "backpressure", "flow control"]);
}

#[tokio::test]
async fn synonym_keeps_and_semantics() {
    // a.md: "flow control in kafka", b.md: "flow control in rabbit"
    assert_eq!(search_paths(&vault, "backpressure kafka").await, vec!["a.md"]);
}

#[tokio::test]
async fn broken_synonyms_file_reports_an_error() { /* search_notes returns VaultError, the message names the file */ }
```

- [ ] Step 2: Run `cargo test -p kimun_core synonym`. Expected: FAIL.
- [ ] Step 3: Implement. Each expansion joins the term's own `OR` group from Task 3.
- [ ] Step 4: Run `cargo test -p kimun_core`. Expected: PASS.
- [ ] Step 5: Document the file with the example from the spec. Run the seven gates. Suggested message: `feat(core): expand search terms from .kimun/synonyms.toml`.

### Task 6: Fused search

Files:
- Create: `core/src/vault_fused.rs`
- Modify: `core/src/lib.rs` (re-export)
- Test: inline in `vault_fused.rs`, plus `core/src/tests/vault.rs`

Interfaces:
- Consumes: `search_scored` (Task 2).
- Produces:

```rust
pub struct FusedHit { pub entry: NoteEntryData, pub content: NoteContentData, pub fused_score: f64, pub matched_by: Vec<usize> }
pub struct FusedResults { pub hits: Vec<FusedHit>, pub weak: bool, pub total_hits: usize }
impl NoteVault {
    pub async fn search_fused(&self, queries: &[String], limit: usize) -> Result<FusedResults, VaultError>;
}
pub(crate) fn rrf(lists: &[Vec<VaultPath>]) -> Vec<(VaultPath, f64, Vec<usize>)>;
pub(crate) fn is_weak(fused: &[(VaultPath, f64, Vec<usize>)]) -> bool;
```

- `queries` outside 1 to 10 gives `VaultError::InvalidInput` (or the nearest existing variant). `limit` is clamped to 40. `matched_by` holds 0-based variant indexes. `total_hits` counts distinct notes across all variants. A list from an operator-only variant uses its title order as its rank.

- [ ] Step 1: Write the failing tests.

```rust
#[test]
fn rrf_scores_by_rank() {
    let f = rrf(&[vec![p("a"), p("b")], vec![p("b")]]);
    assert_eq!(f[0].0, p("b"));
    assert!((f[0].1 - (1.0 / 62.0 + 1.0 / 61.0)).abs() < 1e-12);
    assert_eq!(f[0].2, vec![0, 1]);
}

#[test]
fn rrf_uses_top_50_of_each_list() { /* rank 51 contributes nothing */ }

#[test]
fn weak_when_top_five_match_one_variant_each() { /* is_weak == true */ }

#[test]
fn weak_when_top_score_is_flat() { /* top < 1.5 × score[19] */ }

#[tokio::test]
async fn fused_search_rejects_eleven_queries() {}
```

- [ ] Step 2: Run `cargo test -p kimun_core fused`. Expected: FAIL.
- [ ] Step 3: Implement. Run the variants one after another (SQLite is local, so no concurrency is needed).
- [ ] Step 4: Run `cargo test -p kimun_core`. Expected: PASS.
- [ ] Step 5: Run the seven gates. Suggested message: `feat(core): fuse several queries with reciprocal rank fusion`.

### Task 7: Cards in core

Files:
- Create: `core/src/card.rs` (types and validation), `core/src/nfs/cards.rs` (read, write, list, conflict copies), `core/src/nfs/retrieval_settings.rs` (the `write_cards` switch, following `saved_searches.rs`)
- Modify: `core/src/index/mod.rs` (a `Card` section row; `notes.card_hash` column; scan), `core/src/vault_wiki.rs` (card from wiki frontmatter), `core/src/lib.rs`
- Test: inline tests, plus `core/src/tests/vault.rs`

Interfaces:
- Produces:

```rust
pub struct Card { pub summary: String, pub keywords: Vec<String>, pub questions: Vec<String>,
    pub entities: Vec<Entity>, pub note_type: NoteType, pub dates: Vec<NaiveDate>, pub language: String }
pub struct Entity { pub name: String, pub kind: EntityKind }
pub struct CardStamp { pub model: String, pub generated_by: String }
pub struct CardFile { pub source_path: VaultPath, pub source_hash: String, pub prompt_version: u32,
    pub model: String, pub generated_at: DateTime<Utc>, pub generated_by: String, pub card: Card }
pub enum CardError { Stale, Invalid(String), NoSuchNote, Disabled, Io(FSError) }
pub struct RetrievalSettings { pub write_cards: bool }   // Default: write_cards = true
pub async fn read_retrieval_settings(workspace_path: &SystemPath) -> Result<RetrievalSettings, FSError>;
pub const CARD_PROMPT_VERSION: u32 = 1;
impl NoteVault {
    pub async fn note_source_hash(&self, path: &VaultPath) -> Result<String, VaultError>;
    pub async fn write_card(&self, path: &VaultPath, source_hash: &str, card: Card, stamp: CardStamp) -> Result<(), CardError>;
    pub async fn read_card(&self, path: &VaultPath) -> Result<Option<CardFile>, VaultError>;
}
```

- `source_hash` is the content hash in `NoteContentData.hash`, as 16 lowercase hex digits. Make sure that this hash depends only on the note text.
- The switch lives in `.kimun/retrieval.toml` as `write_cards = true`. A missing file means `true`. If the switch is `false`, `write_card` refuses with `Disabled` before any other check, and the indexer still reads cards that already exist.
- If the hash differs from the current note, `write_card` refuses with `Stale`. It refuses with `Invalid` in three cases:
  - `summary` is empty or over 60 words.
  - `keywords` is outside 8 to 20.
  - `questions` is outside 3 to 6.

  If the note has under 50 words, fewer keywords and questions are allowed. It lowercases and dedupes keywords. It refuses a path inside the wiki folder (wiki pages carry cards in frontmatter). It then reindexes that one note.
- The index adds one section row per card with breadcrumb `Card`: `text` = summary plus questions, `keywords` = keywords. `notes.card_hash` holds the hash of the card file text, so a scan sees a card that changed without its note.
- Conflict copies: `.kimun/cards/` can hold a Syncthing `.sync-conflict-` copy or a Dropbox `conflicted copy` of a card. The scan keeps the copy whose `source_hash` matches the note, else the later `generated_at`. It removes the other copy through `nfs`.
- If a wiki page has `summary`, `keywords`, `questions` or `entities` in frontmatter, its `Card` comes from them.

- [ ] Step 1: Write the failing tests.

```rust
#[tokio::test]
async fn card_keywords_make_a_note_findable() {
    // a.md: "we dropped messages when the queue filled"; card keywords include "backpressure"
    assert_eq!(search_paths(&vault, "backpressure").await, vec!["a.md"]);
}

#[tokio::test]
async fn stale_card_is_refused() { /* edit the note after reading the hash; write_card → Err(CardError::Stale) */ }

#[tokio::test]
async fn invalid_card_is_refused() { /* 61-word summary → Err(CardError::Invalid(_)) */ }

#[tokio::test]
async fn card_arriving_by_sync_is_indexed_on_next_scan() { /* write the JSON file directly through test fs helpers, rescan */ }

#[tokio::test]
async fn conflict_copy_with_matching_hash_wins() {}

#[test]
fn source_hash_ignores_path_and_mtime() { /* same text at two paths → same hash */ }

#[tokio::test]
async fn wiki_frontmatter_is_the_card() {}

#[tokio::test]
async fn orphan_card_is_ignored() { /* card for a deleted note does not appear in results */ }

#[tokio::test]
async fn write_card_is_refused_when_switched_off() { /* retrieval.toml: write_cards = false → Err(CardError::Disabled), no file written */ }

#[tokio::test]
async fn missing_retrieval_toml_allows_cards() {}
```

- [ ] Step 2: Run `cargo test -p kimun_core card`. Expected: FAIL.
- [ ] Step 3: Implement. Card JSON uses `serde` with the field names above, pretty-printed, one file per note at `.kimun/cards/<note path>.json`.
- [ ] Step 4: Run `cargo test -p kimun_core`. Expected: PASS.
- [ ] Step 5: Run the seven gates, including `check-host-fs.py`. Suggested message: `feat(core): card files that widen the vocabulary of a note`.

## Phase 2: the agent module (spec decisions 9 to 15, 19)

### Task 8: Provider clients

Files:
- Create: `tui/src/agent/mod.rs`, `tui/src/agent/llm.rs` (port of `server/src/llmclients/mod.rs`)
- Modify: `tui/src/lib.rs` (add `pub mod agent;` in the extractable group, lines 14 to 20), `.github/workflows/check.yml` (lines 168, 174, 176: add `tui/src/agent` and `agent`)
- Test: inline in `llm.rs`, ported from the `mock_provider` tests at `server/src/llmclients/mod.rs:1391`

Interfaces:
- Produces:

```rust
pub enum Provider { Anthropic, OpenAi, Gemini, Mistral, OpenRouter }
pub struct LlmSettings { pub provider: Provider, pub model: String, pub base_url: Option<String>, pub api_key: String, pub reasoning: Option<ReasoningEffort> }
pub struct Usage { pub input: u64, pub cached_input: u64, pub output: u64 }
pub enum ChatMessage { User(String), Assistant { text: String, calls: Vec<ModelToolCall> }, ToolResult { call_id: String, text: String } }
pub struct ModelToolCall { pub id: String, pub name: String, pub args: serde_json::Value, pub extra: Option<serde_json::Value> }
pub enum ModelReply { Text(String), Calls { text: String, calls: Vec<ModelToolCall> } }
pub struct ToolSpec { pub name: &'static str, pub description: String, pub schema: serde_json::Value }
#[async_trait] pub trait LlmClient: Send + Sync {
    async fn chat(&self, system: &str, messages: &[ChatMessage], tools: &[ToolSpec]) -> Result<(ModelReply, Usage), LlmError>;
}
pub struct ChatClient; impl ChatClient { pub fn new(settings: &LlmSettings) -> Self; }
#[derive(thiserror::Error)] pub enum LlmError { Http(reqwest::Error), Status { status: u16, body: String }, Protocol(String) }
```

- Use `reqwest` 0.12 as `tui` already has it, and `thiserror`, not `anyhow`. Drop the single-pass `ask` and `FlattenedChunk`. The fallback in Task 11 calls `chat` with no tools instead. Parse usage from each provider's response (Anthropic `usage.input_tokens`, `cache_read_input_tokens`, `output_tokens`; OpenAI-compatible `usage.prompt_tokens`, `prompt_tokens_details.cached_tokens`, `completion_tokens`; Gemini `usageMetadata`). Missing usage gives zeros.

- [ ] Step 1: Port the provider wire tests and add one usage test for each wire, for example `anthropic_usage_is_parsed`.
- [ ] Step 2: Run `cargo test -p kimun-notes --lib agent::llm`. Expected: FAIL to compile.
- [ ] Step 3: Port the code.
- [ ] Step 4: Run `cargo test -p kimun-notes --lib agent::llm`. Expected: PASS.
- [ ] Step 5: Run the seven gates, including the boundary grep with `agent` added. Suggested message: `feat(agent): port the provider clients into the app`.

### Task 9: Per-machine LLM configuration

Files:
- Create: `tui/src/agent/config.rs`
- Modify: `core/src/system/mod.rs` (add a private-file write)
- Test: inline in `config.rs`; `core/src/system` tests

Interfaces:
- Produces: `pub fn write_private_file(path: &SystemPath, contents: &str) -> Result<(), FSError>` in `kimun_core::system` (atomic replace, mode 0600 on Unix, plain write on Windows). In the agent: `pub fn llm_config_path() -> SystemPath` (`llm.toml` next to `config.toml`, from `settings::config_dir()`), `pub fn load_llm_settings() -> Result<Option<LlmSettings>, ConfigError>` (`None` without a file and without an environment key), `pub fn save_llm_settings(&LlmSettings) -> Result<(), ConfigError>`.
- File format:

```toml
provider = "anthropic"        # anthropic | openai | gemini | mistral | openrouter
model = "claude-haiku-5-5"
base_url = "http://localhost:11434/v1"   # optional, openai only
api_key = "..."               # optional when the environment variable is set
```

- Environment variables, which override `api_key`: `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `MISTRAL_API_KEY`, `OPENROUTER_API_KEY`. An `openai` provider with a `base_url` and no key is valid (local servers).

- [ ] Step 1: Write the failing tests: `env_key_overrides_file_key`, `missing_file_and_env_gives_none`, `openai_base_url_without_key_is_valid`, `unknown_provider_is_an_error_that_names_the_file`, and in core `private_file_has_mode_0600` (`#[cfg(unix)]`).
- [ ] Step 2: Run `cargo test -p kimun-notes --lib agent::config` and `cargo test -p kimun_core private_file`. Expected: FAIL.
- [ ] Step 3: Implement.
- [ ] Step 4: Run both commands. Expected: PASS.
- [ ] Step 5: Run the seven gates. Suggested message: `feat(agent): per-machine llm.toml with environment override`.

### Task 10: Tools on the local index

Files:
- Create: `tui/src/agent/tools.rs` (port of `server/src/tools.rs`)
- Test: inline in `tools.rs`, with a temp vault

Interfaces:
- Consumes: `NoteVault::search_fused` (Task 6), `write_card` and `note_source_hash` (Task 7), and the core backlink, outlink, journal and catalogue functions.
- Consumes: `Proposal` from `tui/src/ask`. If the boundary grep refuses the import, move the type into `agent`.
- Produces: `pub fn tool_specs(allow_actions: bool, write_cards: bool) -> Vec<ToolSpec>`. The caller reads `write_cards` from `read_retrieval_settings` once for each turn. When it is `false`, the list has no `write_card`, and the prompt line on `write_card` is left out. and `pub struct ToolRunner<'a> { vault: &'a NoteVault, budget: Budget, sources: Sources }` with `pub async fn run(&mut self, call: &ModelToolCall) -> ToolOutput`. `pub struct Budget { rounds: u8, reads: u8, tool_chars: usize }` enforces 8 reads and 240,000 characters of tool output. `Sources` keeps the merged `[n]` numbering from `server/src/agent.rs:119`.
- Tools and parameters:
  - `search { queries: [string] (1..=10), limit?: int }`: one line for each hit with `[n]`, the path, the date, `matched_by`, and the card summary or a snippet. The header gives `weak` and `total_hits`.
  - `read { path, section? }`: a long note (over 12,000 characters) returns its heading list first.
  - `journal { from, to, query? }`: entries in date order.
  - `related { path, limit? }`: links, backlinks and shared tags.
  - `list_date_keys {}`: ported as it is (the planner needs date keys other than the journal).
  - `wiki_catalogue { group?, offset? }`: ported.
  - `propose_action { … }`: ported. The tool exists only with `allow_actions`.
  - `write_card { path, card }`: the runner records the `source_hash` of each note that `read` serves, and supplies it here. A path that was not read gets an error text.
- A second `read` of the same path returns `already read above`.

- [ ] Step 1: Write the failing tests: `write_card_tool_absent_when_switched_off`, `search_tool_reports_matched_by_and_weak`, `ninth_read_is_refused_with_budget_text`, `tool_output_cap_truncates`, `second_read_says_already_read`, `write_card_without_read_is_refused`, `write_card_after_read_writes_the_file`, `long_note_read_returns_headings_first`.
- [ ] Step 2: Run `cargo test -p kimun-notes --lib agent::tools`. Expected: FAIL.
- [ ] Step 3: Implement.
- [ ] Step 4: Run the same command. Expected: PASS.
- [ ] Step 5: Run the seven gates. Suggested message: `feat(agent): retrieval tools over the local index`.

### Task 11: The loop and the planner prompt

Files:
- Create: `tui/src/agent/run.rs` (port of `server/src/agent.rs`), `tui/src/agent/prompt.rs`, `tui/src/agent/prompt_snapshots/*.txt` (moved from `server/src/prompt_snapshots`)
- Test: inline in `run.rs`, with `FakeLlm` ported from `server/src/agent.rs:1065`

Interfaces:
- Consumes: Tasks 8, 9 and 10, plus `VaultContext`, `LintReport` and `IngestSource` from `tui/src/ask`. If the boundary grep refuses the imports, move the types into `agent`.
- Produces:

```rust
pub struct AskInput<'a> { pub question: &'a str, pub history: &'a [(String, String)], pub today: NaiveDate,
    pub vault_context: Option<&'a VaultContext>, pub allow_actions: bool, pub lint: Option<&'a LintReport>, pub ingest: Option<&'a IngestSource> }
pub struct AgentOutcome { pub text: String, pub sources: Vec<AgentSource>, pub trail: Vec<String>,
    pub proposals: Vec<Proposal>, pub proposals_dropped: usize, pub usage: Usage }
pub struct AgentSource { pub n: usize, pub path: VaultPath, pub title: String, pub section: Option<String>, pub excerpt: String }
pub async fn run(vault: &NoteVault, llm: &dyn LlmClient, input: AskInput<'_>, on_step: &(dyn Fn(&str) + Send + Sync)) -> Result<AgentOutcome, AgentError>;
```

- Constants: `MAX_TOOL_ROUNDS = 6`, `MAX_CALLS_PER_ROUND = 4`, `MAX_PROMPT_TOKENS = 90_000`. Keep `NO_MATCH_NOTICE`, `NO_CITATION_NOTICE`, `MODEL_ONLY_LABEL` and the lint and ingest closing rounds as they are.
- The vault context gains a folder tree after the schema and the catalogue (spec decision 13). It shows each folder to depth 2 with its note count. Add `pub fn folder_tree(vault: &NoteVault, depth: u8) -> String` to `tui/src/ask/vault_context.rs` and test it with `folder_tree_counts_notes_per_folder`.
- The forced first search becomes one `search` call with the question as its only variant.
- Before each model call, estimate the prompt size. At or over the cap, send the budget text ("Budget reached. Answer with what you have.") with no tools.
- The system prompt has four parts:
  - the sections of the server's `system_prompt()`,
  - the "How to work", "Query expansion" and "Weak results" parts of the planner prompt in the study,
  - a short cheat sheet of the Kimün query syntax,
  - one line on `write_card`: if a note you read has no card, write one. The cache order is system prompt, tools, vault context, conversation. Today's date goes in the first user message.

- [ ] Step 1: Port the loop tests. Add `round_cap_forces_answer`, `prompt_cap_forces_answer_without_tools`, `usage_sums_over_rounds`, and refresh the snapshots with an explicit snapshot update.
- [ ] Step 2: Run `cargo test -p kimun-notes --lib agent::run`. Expected: FAIL.
- [ ] Step 3: Implement.
- [ ] Step 4: Run the same command. Expected: PASS. Read the snapshot diff by eye before you accept it.
- [ ] Step 5: Run the seven gates. Suggested message: `feat(agent): bounded tool loop over the local index`.

### Task 12: The Ask backend seam

Files:
- Modify: `tui/src/ask/jobs.rs` (`answer` at :31, `AskJob` at :84), `tui/src/ask/session.rs`, `tui/src/components/ask_thread.rs` (:135, :211), `tui/src/app_screen/panel_set.rs` (:198), `tui/src/logic/rag_caps.rs` (:18, :83), `gui/src/workspace/ask.rs` (:500, :797, and the calls at :657 to :1060), `gui/src/workspace.rs` (:706)
- Test: `tui/src/ask` tests, plus GUI headless tests that exist for Ask

Interfaces:
- Produces: `pub enum AskBackend { Agent { vault: Arc<NoteVault>, llm: Arc<dyn LlmClient> }, Server(Arc<RagClient>) }` in `tui/src/ask/backend.rs`. Every place that holds `Arc<RagClient>` for Ask holds `AskBackend` instead. `jobs::answer` matches on it. The `Agent` arm maps `AgentOutcome` to the current `(String, Vec<AskSource>, Option<ActionGroup>)` plus `Usage`.
- `rag_caps::ask_backend()` checks the sources in this order and takes the first that exists: `llm.toml` (`Agent`), a configured server (`Server`). With neither, it gives none. `Caps.ask` follows.
- Both Ask views show one muted line under each answer: `<input> in · <output> out tokens`. Steps from `on_step` go to the trail as server steps do today.

- [ ] Step 1: Write the failing tests: `agent_backend_is_chosen_when_llm_toml_exists`, `server_backend_is_chosen_without_llm_toml`, `agent_answer_maps_sources_to_ask_sources` (with `FakeLlm`), and one TUI render test for the usage line.
- [ ] Step 2: Run `cargo test -p kimun-notes --lib ask`. Expected: FAIL.
- [ ] Step 3: Implement in the TUI, then the GUI.
- [ ] Step 4: Run `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui`. Expected: PASS. A GUI test that fails once must pass on a re-run before you debug it.
- [ ] Step 5: Run the seven gates. Hand check for the owner: ask one question in each app with `llm.toml` set, and once with only a server. Suggested message: `feat(ask): run Ask on the in-app agent when llm.toml is set`.

### Task 13: Configuration rows and the key command

Files:
- Create: `tui/src/cli/commands/llm.rs` (`kimun llm show`, `kimun llm set --provider … --model … [--base-url …]`, `kimun llm key`, which reads the key from a hidden prompt or from standard input)
- Modify: `tui/src/logic/preferences.rs`, `tui/src/components/preferences/` (a new `llm_section.rs`), `tui/src/app_screen/preferences.rs`, `gui/src/workspace/preferences.rs` (a new `Section::Llm` next to `Section::Server`)
- Modify: `docs/content/using-kimun/ai.md`, `docs/content/using-kimun/cli.md`, `docs/content/getting-started/configuration.md`
- Test: `logic/preferences.rs` tests, CLI tests

Interfaces:
- Consumes: Task 9.
- The rows edit provider, model and base URL. The key is never shown or edited in a row. The row shows `key: from file`, `key: from ANTHROPIC_API_KEY`, or `key: not set`, and names `kimun llm key`.

- [ ] Step 1: Write the failing tests: `set_provider_writes_llm_toml`, `key_status_names_env_var`, `llm_key_reads_stdin`.
- [ ] Step 2: Run `cargo test -p kimun-notes --lib preferences` and `cargo test -p kimun-notes --lib cli::commands::llm`. Expected: FAIL.
- [ ] Step 3: Implement.
- [ ] Step 4: Run both. Expected: PASS.
- [ ] Step 5: Update the three docs pages. Run the seven gates. Suggested message: `feat: configure the Ask provider without a server`.

## Phase 3: the MCP server (spec decisions 16, 17)

### Task 14: New `search_notes`, `write_card`, no `semantic_search`

Files:
- Modify: `tui/src/cli/commands/mcp/mod.rs` (`SearchNotesParams` at :62, `search_notes` at :761, `semantic_search` at :433, `guidance` tests at :1264 to :1300), `tui/src/cli/commands/mcp/results.rs`, `tui/src/cli/commands/mcp/guidance.md`
- Delete: `tui/src/cli/commands/mcp/semantic.rs`, and the MCP use of `spawn_rag_sync_with` (`mcp/sync.rs`, `mod.rs:1234`)
- Modify: `tui/tests/mcp_smoke.rs` (`expected_tools`), `skills/kimun-ask/SKILL.md`, `skills/kimun-wiki/SKILL.md`, `tui/src/cli/commands/skill/kimun-ask.frontmatter.md`, `tui/src/cli/commands/skill/kimun-wiki.md`, `docs/content/using-kimun/ai-mcp-server.md`, `docs/content/using-kimun/ai-skills.md`
- Test: inline MCP tests

Interfaces:
- Consumes: Task 6 and Task 7.
- `SearchNotesParams` gains `queries: Option<Vec<String>>`. Exactly one of `query` and `queries` must be set. With `queries`, the tool calls `search_fused` and each hit gets `  matched_by: 0, 2` and the card summary in place of the snippet. If the results are weak, the text starts with `weak: true`. With `query`, the result is ranked (Task 2) and keeps today's format.
- `write_card { path, source_hash, card }`: the MCP client passes the hash. The tool is always listed, because MCP tool lists are fixed at connect time. When the switch is off, it returns the text "Card writing is turned off in .kimun/retrieval.toml." and writes nothing. The guidance tells the client to stop calling it after that text. The tool description tells it to take the hash from `show_note`, so `show_note` output gains a `source_hash:` line.
- The guidance and both skills drop `semantic_search`. They teach 4 to 10 variants for each `search_notes` call, the query-expansion rules from the planner prompt, and `write_card`.

- [ ] Step 1: Write the failing tests: `search_notes_with_queries_reports_matched_by`, `search_notes_rejects_query_and_queries_together`, `write_card_tool_refuses_stale_hash`, `write_card_tool_reports_switch_off`, `show_note_prints_source_hash`, and update `expected_tools` in `mcp_smoke.rs` (no `semantic_search`, with `write_card`).
- [ ] Step 2: Run `cargo test -p kimun-notes --lib cli::commands::mcp` and `cargo test -p kimun-notes --test mcp_smoke`. Expected: FAIL.
- [ ] Step 3: Implement and update the guidance, the skills and the docs.
- [ ] Step 4: Run both commands and `python3 .github/scripts/check-agent-guidance.py`. Expected: PASS.
- [ ] Step 5: Run the seven gates. Suggested message: `feat(mcp): fused search_notes and write_card replace semantic_search`.

## Phase 4: evaluation (spec section "Evaluation", decision 25)

### Task 15: The evaluation runner

Files:
- Create: `tui/examples/eval_retrieval.rs`
- Modify: `tui/Cargo.toml` (an `[[example]]` entry, only for a non-default example path)

Interfaces:
- Consumes: Tasks 6, 11, and `RagClient` for the server configuration.
- Run as `cargo run -p kimun-notes --example eval_retrieval -- --vault <path> --questions <file> --config <server|local|agent|agent-embeddings> [--out <file.json>]`.
- The questions file is TOML outside the repository:

```toml
[[question]]
text = "what did I decide about backpressure in the pipeline?"
expect = ["projects/pipeline/backpressure.md"]
```

- For each question and configuration, the runner records five values:
  - recall: the expected notes among the notes read, or among the top 10 for `local`,
  - the answer text,
  - whether the agent read every cited path,
  - tokens in and out,
  - the `matched_by` count of each cited note. It prints a table and writes JSON with `--out`. Correctness of answers is judged by the owner from the JSON.

- [ ] Step 1: Write a unit test in the example for the recall function: `recall_counts_expected_notes_read`.
- [ ] Step 2: Run `cargo test -p kimun-notes --example eval_retrieval`. Expected: FAIL.
- [ ] Step 3: Implement.
- [ ] Step 4: Run it again. Expected: PASS. Then run `--config local` on a small test vault to see the table.
- [ ] Step 5: Run the seven gates. Suggested message: `feat: evaluation runner for retrieval configurations`.

### Task 16: Optional embeddings

Files:
- Create: `core/src/embeddings.rs` (behind `#[cfg(feature = "embeddings")]`)
- Modify: `core/Cargo.toml` (feature `embeddings = ["dep:model2vec-rs"]`), `tui/Cargo.toml` (feature `embeddings = ["kimun_core/embeddings"]`), `core/src/vault_fused.rs`, `tui/src/agent/config.rs` (`embedding_model_path` in `llm.toml`), `.github/workflows/check.yml` (one job: `cargo test -p kimun_core --features embeddings`)
- Test: inline in `embeddings.rs`, with a tiny test model built in the test (a few words, 8 dimensions)

Interfaces:
- Produces: `pub struct SectionVectors` with `pub fn load_or_build(cache: &SystemPath, model: &SystemPath, vault: &NoteVault) -> Result<Self, VaultError>` and `pub fn nearest(&self, query: &str, k: usize) -> Vec<VaultPath>` (brute-force cosine over one vector for each section, with the best section as the note rank). The cache file stores the model fingerprint, and a different fingerprint rebuilds it.
- `search_fused` gains `embeddings: Option<&SectionVectors>`. When it is set, the nearest list for each variant joins the RRF lists, and `matched_by` uses the index `queries.len() + i` for it. Typed search never uses it.

- [ ] Step 1: Write the failing tests: `nearest_returns_semantically_close_section`, `model_change_rebuilds_cache`, `fused_search_adds_embedding_list`.
- [ ] Step 2: Run `cargo test -p kimun_core --features embeddings embeddings`. Expected: FAIL.
- [ ] Step 3: Implement. Store the cache with `kimun_core::system`.
- [ ] Step 4: Run it again, and run `cargo test -p kimun_core` without the feature. Expected: PASS for both.
- [ ] Step 5: Run the seven gates. Suggested message: `feat(core): optional section embeddings in fused search`.

Then the owner runs the evaluation for all four configurations and decides on the removal and on bundling.

## Phase 5: removal (spec decision 24), only after the evaluation passes

### Task 17: Remove the server

Files:
- Delete: `server/`, `tui/src/server_client/`, `tui/src/rag/`, `tui/src/components/semantic_search.rs`, `gui/src/workspace/semantic.rs`, `tui/src/logic/views/semantic.rs`, `tui/src/components/preferences/server_section.rs`, `tui/src/cli/commands/server.rs`, `docs/content/using-kimun/server.md`, the server installer and its tests in `.github/`
- Modify: `Cargo.toml` (the workspace members and the `panic` comment), `release-plz.toml`, `tui/src/lib.rs`, `tui/src/app/mod.rs` (:252), `gui/src/workspace/server.rs`, `AskBackend` (drop `Server`), `rag_caps.rs`, `logic/view_registry.rs` (:59 to :65), `logic/nav.rs` (`DrawerView::Semantic`), `keys/leader.rs` (:108), `components/activity_rail.rs` (:29, :85), `components/drawer.rs`, `app_screen/editor.rs` (:1571, :1836), `app_screen/panel_set.rs`, GUI `route.rs` (:94, :212), `shell_layout.rs`, `shell_tree.rs`, `tree_view.rs`, `settings/workspace_config.rs` (:61, :64), `logic/preferences.rs` (the server functions), `gui/src/workspace/preferences.rs` (`Section::Server`), `.github/workflows/check.yml` (`server_client` in the boundary grep, the server jobs), the docs pages that link to `server.md`
- Modify: `design/adr/0027-*.md` and `design/adr/0029-*.md` (status: superseded by ADR 0070), and add a dated amendment to ADR 0071 that records the removal
- Test: the whole suite

Interfaces:
- An existing `config.toml` with `kimun_server_url` must still load. Keep the two fields as ignored, deprecated fields with `#[serde(default, skip_serializing)]`, or make sure that the loader ignores unknown keys.

- [ ] Step 1: Write the failing test: `config_with_server_url_still_loads`.
- [ ] Step 2: Delete and edit until `cargo check --workspace` passes.
- [ ] Step 3: Run `grep -rn "semantic_search\|RagClient\|kimun_server\|server_client" --include='*.rs' --include='*.md' tui gui core skills docs`. Expected: only historical mentions in `design/` and the changelog.
- [ ] Step 4: Run `cargo test --workspace`. Expected: PASS.
- [ ] Step 5: Run the seven gates. Hand check for the owner: both apps start with an old `config.toml`, and Ask works with `llm.toml`. Suggested message: `refactor!: remove the Kimün server`.
