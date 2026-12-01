# Optional Embedder / Unconfigured Server Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the embedder optional everywhere: an unconfigured server (no embedder) boots to web-UI-only, rejects all data endpoints with 503, reports capability in `/health`; the web UI gains embedder + vector-DB configuration; an embedder change wipes stored vectors via a startup fingerprint check; client and TUI gate on the new three-state capability.

**Architecture:** Mirrors ADR 0022's optional-LLM shape one level down (ADR 0024): `RagConfig.embedder` becomes `Option`, the whole pipeline (`KimunRag` + vector store) is absent when unconfigured, and `AppState.rag` becomes `Option<Arc<KimunRag>>`. A new `RagError::Unconfigured` maps to 503. The vector-store seam gains a fingerprint + drop-all metadata surface (ADR 0025). Client probe returns `Option<ServerCapability>`; TUI shows a `NotConfigured` status and skips sync.

**Tech Stack:** Rust workspace — `kimun_server` (server/), `kimun_server_client` (client/), `kimun-tui` (tui/). axum, maud, lancedb, qdrant-client, fastembed 5.x, serde/toml.

## Global Constraints

- Specs: ADR 0024 (optional embedder), ADR 0025 (fingerprint wipe), CONTEXT.md terms **Unconfigured**, **Embedder fingerprint**, **Kimün server**, **Server client**.
- Absent `[embedder]` section = unconfigured (NO silent fastembed fallback). Breaking, accepted (pre-release).
- `/health` gains `embedder: <provider>|null` mirroring `llm_provider`. `status` stays `"ok"`.
- All data endpoints (`/api/index/docs`, `/api/index/delete`, `/api/embeddings`, `/api/answer`, `/api/collections/{id}/hashes`) → 503 `RagError::Unconfigured` when no embedder. `/api/job/{id}` and `/health` stay live.
- Web pages: banner + disabled controls when unconfigured, never redirects.
- Fingerprint = provider + model (lowercased) + dimension; mismatch at startup → drop ALL collections, write new fingerprint, log loudly.
- Config edits still apply on restart only.
- **Do NOT commit** — the user commits himself. End each task with tests green and report.
- Test commands: `cargo test -p kimun_server`, `cargo test -p kimun_server_client`, `cargo test -p kimun-tui --bins` (TUI lib target misses app_screen tests). Final: `cargo test --workspace` (qdrant conformance stays `#[ignore]`d).

---

### Task 1: Config — optional embedder, provider + fingerprint helpers

**Files:**
- Modify: `server/src/config.rs`

**Interfaces:**
- Produces: `RagConfig.embedder: Option<EmbedderConfig>`; `EmbedderConfig::provider(&self) -> &'static str` (`"fastembed" | "ollama" | "openai"`); `EmbedderConfig::fingerprint(&self, dimension: usize) -> String`.
- Removes: `impl Default for EmbedderConfig` (no hidden fallback anymore).

- [ ] **Step 1: Write the failing tests** (replace `test_embedder_defaults_to_fastembed`; adjust `default_config_is_semantic_only_lance`, `default_config_round_trips_through_save_to`, `load_or_generate_default_writes_semantic_only_on_first_run` expectations; add new tests):

```rust
#[test]
fn config_without_embedder_section_is_unconfigured() {
    // No [embedder] section → None (unconfigured server, design/adr/0024). The old
    // silent fastembed fallback is gone deliberately.
    let config_toml = r#"
[server]
[vector_db]
type = "qdrant"
[reranker]
"#;
    let config: RagConfig = toml::from_str(config_toml).unwrap();
    assert!(config.embedder.is_none());
}

#[test]
fn default_config_is_unconfigured() {
    // The generated first-run default: LanceDB, no embedder, no LLM (design/adr/0024).
    let config = RagConfig::default();
    assert!(config.embedder.is_none());
    assert!(config.llm.is_none());
}

#[test]
fn embedder_provider_ids() {
    let fe = EmbedderConfig::FastEmbed { model: None };
    assert_eq!(fe.provider(), "fastembed");
    let ol: RagConfig = toml::from_str(
        "[server]\n[vector_db]\ntype = \"qdrant\"\n[embedder]\ntype = \"ollama\"\nurl = \"u\"\nmodel = \"m\"\n[reranker]\n",
    )
    .unwrap();
    assert_eq!(ol.embedder.unwrap().provider(), "ollama");
}

#[test]
fn embedder_fingerprint_is_provider_model_dim() {
    let fe = EmbedderConfig::FastEmbed { model: Some("BGESmallENV15".into()) };
    assert_eq!(fe.fingerprint(384), "fastembed:bgesmallenv15:384");
    let fe_default = EmbedderConfig::FastEmbed { model: None };
    assert_eq!(fe_default.fingerprint(1024), "fastembed:default:1024");
    let ol = EmbedderConfig::Ollama {
        url: "http://x".into(),
        model: "Nomic-Embed-Text".into(),
        doc_prefix: String::new(),
        query_prefix: String::new(),
    };
    assert_eq!(ol.fingerprint(768), "ollama:nomic-embed-text:768");
}
```

Existing tests to update in place:
- `test_embedder_defaults_to_fastembed` → delete (replaced by `config_without_embedder_section_is_unconfigured`).
- `default_config_is_semantic_only_lance` → rename `default_config_is_unconfigured_lance`, replace `assert!(matches!(config.embedder, EmbedderConfig::FastEmbed { .. }));` with `assert!(config.embedder.is_none());` (keep the lance-path asserts).
- `default_config_round_trips_through_save_to`: replace the fastembed matches! assert with `assert!(reloaded.embedder.is_none());`.
- `test_fastembed_model_parse`, `test_embedder_ollama_parse`, `save_to_round_trips_through_toml`: wrap the match target: `match config.embedder { Some(EmbedderConfig::FastEmbed { model }) => ...` etc.; in `save_to_round_trips_through_toml` use `assert!(matches!(reloaded.embedder, Some(EmbedderConfig::Ollama { .. })));`.

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p kimun_server config::`
Expected: compile errors (Option mismatch) / failures.

- [ ] **Step 3: Implement**

In `server/src/config.rs`:

```rust
    /// Which embedder produces the vectors. Optional: with no `[embedder]`
    /// section the server is *unconfigured* — it boots, serves the web UI and
    /// `/health`, and rejects every data operation until an embedder is chosen
    /// (design/adr/0024). There is deliberately no silent default. A first-run
    /// generated config omits it.
    #[serde(default)]
    pub embedder: Option<EmbedderConfig>,
```

Delete `impl Default for EmbedderConfig`. In `impl Default for RagConfig`: `embedder: None,`. Update the doc comment above it ("no embedder (unconfigured), no LLM").

Add to `impl EmbedderConfig` (new impl block after the enum):

```rust
impl EmbedderConfig {
    /// Short provider id (`fastembed` | `ollama` | `openai`) — used by the web
    /// UI form and the `/health` capability probe (design/adr/0024).
    pub fn provider(&self) -> &'static str {
        match self {
            EmbedderConfig::FastEmbed { .. } => "fastembed",
            EmbedderConfig::Ollama { .. } => "ollama",
            EmbedderConfig::OpenAI { .. } => "openai",
        }
    }

    /// The embedder fingerprint recorded next to stored vectors: provider,
    /// model (lowercased), and vector dimension. Stored vectors are only
    /// comparable to queries embedded by the same model, and reconciliation
    /// cannot see a model swap (note hashes don't change) — on a fingerprint
    /// mismatch at startup the server wipes all collections (design/adr/0025).
    pub fn fingerprint(&self, dimension: usize) -> String {
        let model = match self {
            EmbedderConfig::FastEmbed { model } => {
                model.as_deref().unwrap_or("default").to_lowercase()
            }
            EmbedderConfig::Ollama { model, .. } | EmbedderConfig::OpenAI { model, .. } => {
                model.to_lowercase()
            }
        };
        format!("{}:{}:{}", self.provider(), model, dimension)
    }
}
```

Update `load_or_generate_default` log line:

```rust
        tracing::info!(
            "No config found; wrote an unconfigured default (LanceDB, no embedder, no LLM) to {:?} — open the web UI /config to set up an embedder",
            path
        );
```

NOTE: this task leaves the rest of the crate not compiling (`create_rag_from_config`, dashboard match on `c.embedder`). That's expected mid-task; Tasks 2–4 fix the remaining call sites. To keep the test cycle green **within this task**, apply the minimal mechanical fixes now:
- `server/src/bin/kimun-server.rs` `create_rag_from_config`: wrap the embedder match: `let embedder_cfg = config.embedder.as_ref().ok_or_else(|| anyhow::anyhow!("no embedder configured"))?;` then `match embedder_cfg { ... }` (temporary — Task 4 replaces this with the real Option flow).
- `server/src/webui.rs` `dashboard`: `let embedder = match &c.embedder { None => "not configured (unconfigured server)".to_string(), Some(crate::config::EmbedderConfig::FastEmbed { model }) => ..., Some(crate::config::EmbedderConfig::Ollama { url, model, .. }) => ..., Some(crate::config::EmbedderConfig::OpenAI { url, model, .. }) => ... };` (keep existing format strings; fastembed default label becomes `model.as_deref().unwrap_or("default BGE-Large")` unchanged).

- [ ] **Step 4: Run tests**

Run: `cargo test -p kimun_server`
Expected: PASS.

---

### Task 2: `RagError::Unconfigured` + 503 mapping

**Files:**
- Modify: `server/src/lib.rs` (RagError enum + Display), `server/src/handlers.rs` (IntoResponse + status-table test)

**Interfaces:**
- Produces: `RagError::Unconfigured` variant; Display = `"no embedder configured; this server is unconfigured — open the web UI to configure one"`; HTTP 503.

- [ ] **Step 1: Failing test** — extend `rag_error_maps_to_the_contracted_status_codes` in `server/src/handlers.rs`:

```rust
            (RagError::Unconfigured, StatusCode::SERVICE_UNAVAILABLE),
```

(add to the `cases` array, after the SemanticOnly row).

- [ ] **Step 2: Run** `cargo test -p kimun_server rag_error_maps` — expect compile error (no variant).

- [ ] **Step 3: Implement** in `server/src/lib.rs`:

```rust
    /// No embedder configured — the server is *unconfigured*: no vector store,
    /// no indexing, no search, no answering (design/adr/0024). Distinct from
    /// [`SemanticOnly`](Self::SemanticOnly) (embedder present, LLM absent) so
    /// the two states never blur.
    Unconfigured,
```

(add to `RagError` after `SemanticOnly`; update the enum doc comment's mapping list: `SemanticOnly`/`Unconfigured` → 503). Display arm:

```rust
            RagError::Unconfigured => {
                write!(
                    f,
                    "no embedder configured; this server is unconfigured — open the web UI to configure one"
                )
            }
```

In `server/src/handlers.rs` `IntoResponse`:

```rust
            RagError::SemanticOnly | RagError::Unconfigured => StatusCode::SERVICE_UNAVAILABLE,
```

- [ ] **Step 4: Run** `cargo test -p kimun_server` — PASS.

---

### Task 3: `AppState.rag` optional + handler gates

**Files:**
- Modify: `server/src/server_state.rs`, `server/src/handlers.rs`, `server/src/webui.rs` (compile fixes + unconfigured behavior of `collections_page` / `run_search` / `collection_names`), `server/src/lib.rs` (nothing), `server/src/bin/kimun-server.rs` (temporary `Some(...)` wrap)

**Interfaces:**
- Consumes: `RagError::Unconfigured` (Task 2).
- Produces: `AppState.rag: Option<Arc<KimunRag>>`; `AppState::new(rag: Option<KimunRag>, config: RagConfig)`; `AppState::rag(&self) -> Result<&Arc<KimunRag>, RagError>`.

- [ ] **Step 1: Failing tests** — in `server/src/webui.rs` tests add a state builder + tests:

```rust
    /// An unconfigured server: no embedder in config, no pipeline (design/adr/0024).
    fn unconfigured_state() -> Arc<AppState> {
        let config: RagConfig =
            toml::from_str("[server]\n[vector_db]\ntype = \"lance\"\n[reranker]\n").unwrap();
        assert!(config.embedder.is_none());
        Arc::new(AppState::new(None, config))
    }

    #[tokio::test]
    async fn unconfigured_dashboard_points_to_config() {
        let app = app(unconfigured_state());
        let resp = app
            .oneshot(Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let html = body_text(resp).await;
        assert!(html.contains("unconfigured"), "dashboard must flag the state");
        assert!(html.contains("/config"), "and link to the config page");
    }

    #[tokio::test]
    async fn unconfigured_collections_page_shows_banner_not_error() {
        let app = app(unconfigured_state());
        let resp = app
            .oneshot(Request::get("/collections").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(body_text(resp).await.contains("unconfigured"));
    }

    #[tokio::test]
    async fn unconfigured_query_page_disables_search() {
        let app = app(unconfigured_state());
        let resp = app
            .oneshot(Request::get("/query").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let html = body_text(resp).await;
        assert!(html.contains("unconfigured"));
        assert!(!html.contains(r#"<button type="submit">Search"#), "no live search form");
    }
```

In `server/src/handlers.rs` tests (module bottom) add:

```rust
    #[tokio::test]
    async fn data_handlers_reject_unconfigured_with_503() {
        // An unconfigured server has no pipeline: every data endpoint rejects
        // before doing any work (design/adr/0024). /health and /api/job stay live.
        let config: RagConfig =
            toml::from_str("[server]\n[vector_db]\ntype = \"lance\"\n[reranker]\n").unwrap();
        let state = Arc::new(crate::server_state::AppState::new(None, config));

        let err = get_embeddings_handler(
            State(state.clone()),
            Json(QueryRequest {
                vault_id: "vault-1".into(),
                query: "q".into(),
                context_size: None,
            }),
        )
        .await
        .expect_err("unconfigured must reject search");
        assert!(matches!(err, RagError::Unconfigured));
        assert_eq!(err.into_response().status(), StatusCode::SERVICE_UNAVAILABLE);

        let err = index_docs_handler(
            State(state.clone()),
            Json(IndexDocsRequest { vault_id: "vault-1".into(), docs: vec![] }),
        )
        .await
        .expect_err("unconfigured must reject indexing");
        assert!(matches!(err, RagError::Unconfigured));

        let err = answer_handler(
            State(state.clone()),
            Json(AnswerRequest { vault_id: "vault-1".into(), query: "q".into(), context_size: None }),
        )
        .await
        .expect_err("unconfigured must reject answering");
        assert!(matches!(err, RagError::Unconfigured));

        let err = index_delete_handler(
            State(state.clone()),
            Json(DeleteRequest { vault_id: "vault-1".into(), paths: vec!["a.md".into()] }),
        )
        .await
        .expect_err("unconfigured must reject deletes");
        assert!(matches!(err, RagError::Unconfigured));

        let err = collection_hashes_handler(
            State(state),
            axum::extract::Path("vault-1".to_string()),
        )
        .await
        .expect_err("unconfigured must reject hash reads");
        assert!(matches!(err, RagError::Unconfigured));
    }
```

- [ ] **Step 2: Run** `cargo test -p kimun_server` — compile errors expected.

- [ ] **Step 3: Implement**

`server/src/server_state.rs`:

```rust
use crate::config::RagConfig;
use crate::{KimunRag, RagError};
```

```rust
    /// The query pipeline, or `None` on an *unconfigured* server (no embedder →
    /// no vector store, design/adr/0024). Immutable after startup (config edits apply
    /// on restart), so it is shared plainly — no lock.
    pub rag: Option<Arc<KimunRag>>,
```

```rust
    pub fn new(rag: Option<KimunRag>, config: RagConfig) -> Self {
        Self {
            rag: rag.map(Arc::new),
            config: Arc::new(config),
            config_path: None,
            job_tracker: Arc::new(Mutex::new(JobTracker::new())),
            index_lock: Arc::new(Mutex::new(())),
        }
    }

    /// The pipeline, or the typed unconfigured rejection — the one gate every
    /// data handler runs before touching a request (design/adr/0024).
    pub fn rag(&self) -> Result<&Arc<KimunRag>, RagError> {
        self.rag.as_ref().ok_or(RagError::Unconfigured)
    }
```

`server/src/handlers.rs` — every data handler gates first and captures the pipeline Arc for spawned tasks:

- `index_docs_handler`: after `CollectionKey::parse`, add `let rag = state.rag()?.clone();` and inside the spawned task replace `state_clone.rag.index(...)` with `rag.index(...)` (keep `state_clone` for the job tracker + index lock).
- `get_embeddings_handler`: `let results = state.rag()?.search(&collection, &request.query, top_k).await?;`
- `answer_handler`: replace `if !state.rag.can_answer()` with:

```rust
    let rag = state.rag()?.clone();
    // Semantic-only server: reject question-answering up front rather than
    // minting a job that can only fail (design/adr/0022). The pipeline is the truth
    // here, not the config — it holds the actually-constructed LLM.
    if !rag.can_answer() {
        return Err(RagError::SemanticOnly);
    }
```

and in the spawned task use `rag.answer(...)`.
- `index_delete_handler`: `state.rag()?.delete_notes(&collection, &request.paths).await?;`
- `collection_hashes_handler`: `Ok(Json(state.rag()?.note_hashes(&collection).await?))`

`server/src/webui.rs`:

- `dashboard`: add at the top of `body` (before the card):

```rust
        @if c.embedder.is_none() {
            p .flash.err {
                "This server is unconfigured — no embedder is set, so indexing and search are disabled. "
                a href="/config" { "Configure an embedder" } "."
            }
        }
```

- `collections_page`:

```rust
async fn collections_page(State(state): State<Arc<AppState>>) -> Markup {
    let body = match &state.rag {
        None => html! {
            h1 { "Collections" }
            div .card {
                p .flash.err {
                    "Server unconfigured — configure an embedder in "
                    a href="/config" { "Config" } " to enable indexing."
                }
            }
        },
        Some(rag) => {
            let result = rag.collections().await;
            html! {
                h1 { "Collections" }
                div .card {
                    @match result {
                        Ok(cols) if cols.is_empty() => p .muted { "No collections yet — push some notes from Kimün." },
                        Ok(cols) => table {
                            thead { tr { th { "Vault id" } th { "Indexed notes" } } }
                            tbody {
                                @for col in &cols {
                                    tr { td .mono { (col.name) } td { (col.note_count) } }
                                }
                            }
                        },
                        Err(e) => p .flash.err { "Could not list collections: " (e) },
                    }
                }
            }
        }
    };
    shell(&state, "/collections", "Collections", body)
}
```

- `run_search`: first line becomes

```rust
    let Some(rag) = state.rag.as_ref() else {
        return Err("Server unconfigured — configure an embedder first.".into());
    };
```

(then use `rag.search(...)` instead of `state.rag.search(...)`).
- `query_markup`: wrap the form card:

```rust
        @if state.rag.is_none() {
            div .card {
                p .flash.err {
                    "Server unconfigured — configure an embedder in "
                    a href="/config" { "Config" } " to enable search."
                }
            }
        } @else {
            div .card {
                form method="post" action="/query" { /* existing form body unchanged */ }
            }
        }
```

- `collection_names` helper:

```rust
async fn collection_names(state: &AppState) -> Vec<String> {
    match &state.rag {
        Some(rag) => rag.collection_names().await.unwrap_or_default(),
        None => Vec::new(),
    }
}
```

- webui test helpers `state()` and `state_from()`: wrap the built pipeline — `AppState::new(Some(rag), config)`.

`server/src/bin/kimun-server.rs`: temporary compile fix — `let state = Arc::new(AppState::new(Some(rag), config.clone()).with_config_path(config_path));` (Task 4 replaces).

- [ ] **Step 4: Run** `cargo test -p kimun_server` — PASS.

---

### Task 4: Startup — optional pipeline, `/health.embedder`, unconfigured log

**Files:**
- Modify: `server/src/bin/kimun-server.rs`

**Interfaces:**
- Consumes: `AppState::new(Option<KimunRag>, _)`, `EmbedderConfig::provider()`.
- Produces: `create_rag_from_config(&RagConfig) -> anyhow::Result<Option<KimunRag>>`; `/health` JSON gains `"embedder": <provider>|null`.

No unit-test harness exists for the bin target; the health JSON shape is covered by client DTO tests (Task 8) and the existing webui/handler tests cover the rest. This task is verified by compile + workspace tests + a manual smoke run in the final task.

- [ ] **Step 1: Implement `create_rag_from_config` Option flow** — replace the whole embedder/store/LLM construction:

```rust
/// Builds the query pipeline from config, or `None` on an *unconfigured*
/// server — no embedder means no vector store (its dimension comes from the
/// embedder) and no pipeline at all; every data endpoint rejects with 503
/// until one is configured (design/adr/0024).
async fn create_rag_from_config(config: &RagConfig) -> anyhow::Result<Option<KimunRag>> {
    use kimun_server::{
        config::{EmbedderConfig, VectorDbConfig},
        dbembeddings::{
            embedder::{Embedder, fastembedder::FastEmbedder, http::HttpEmbedder},
            veclance::VecLance,
            vecqdrant::VecQdrant,
        },
        llmclients::ChatClient,
    };

    // No embedder → unconfigured: nothing to build (design/adr/0024).
    let Some(embedder_cfg) = &config.embedder else {
        return Ok(None);
    };

    // Build the embedder (shared by every collection on this server)
    let embedder: Arc<dyn Embedder> = match embedder_cfg {
        EmbedderConfig::FastEmbed { model } => {
            tracing::info!(
                "Using local fastembed embedder (model: {})",
                model.as_deref().unwrap_or("default BGE-Large")
            );
            Arc::new(FastEmbedder::new(model.as_deref())?)
        }
        EmbedderConfig::Ollama {
            url,
            model,
            doc_prefix,
            query_prefix,
        } => {
            tracing::info!("Using Ollama embedder {} at {}", model, url);
            Arc::new(
                HttpEmbedder::ollama(
                    url.clone(),
                    model.clone(),
                    doc_prefix.clone(),
                    query_prefix.clone(),
                )
                .await?,
            )
        }
        EmbedderConfig::OpenAI {
            url,
            model,
            api_key,
            doc_prefix,
            query_prefix,
        } => {
            tracing::info!("Using OpenAI-compatible embedder {} at {}", model, url);
            Arc::new(
                HttpEmbedder::openai(
                    url.clone(),
                    model.clone(),
                    api_key.clone(),
                    doc_prefix.clone(),
                    query_prefix.clone(),
                )
                .await?,
            )
        }
    };
    tracing::info!("Embedder dimension: {}", embedder.dimension());

    // ... existing store construction unchanged ...
    // ... existing LLM construction unchanged ...
    // ... existing reranker enable unchanged ...

    Ok(Some(rag))
}
```

(keep the store / llm / reranker blocks exactly as they are; only the early-return and final `Ok(Some(rag))` change).

- [ ] **Step 2: main() wiring** — replace the init block:

```rust
    // Create RAG instance based on config. `None` = unconfigured (design/adr/0024).
    tracing::info!("Initializing RAG system...");
    let rag = create_rag_from_config(&config).await?;
    match &rag {
        Some(_) => tracing::info!("RAG system initialized"),
        None => tracing::warn!(
            "No embedder configured — server is UNCONFIGURED: indexing and search are disabled. \
             Open http://{}:{}/config to set up an embedder (and optionally an LLM).",
            config.server.host,
            config.server.port
        ),
    }

    // Create application state
    let state = Arc::new(AppState::new(rag, config.clone()).with_config_path(config_path));
```

- [ ] **Step 3: health handler** — add the embedder field:

```rust
    axum::Json(serde_json::json!({
        "status": "ok",
        "reranker": state.config.reranker.enabled,
        "embedder": state.config.embedder.as_ref().map(|e| e.provider()),
        "llm_provider": state.config.llm.as_ref().map(|l| l.provider()),
        "auth_required": state.config.auth.token.is_some(),
    }))
```

Also update the handler doc comment: "`embedder: null` = unconfigured (design/adr/0024); `llm_provider: null` = semantic-only (design/adr/0022)."

- [ ] **Step 4: Run** `cargo test -p kimun_server` and `cargo build -p kimun_server` — PASS.

---

### Task 5: VectorStore metadata seam — fingerprint read/write + drop-all

**Files:**
- Modify: `server/src/dbembeddings/mod.rs` (trait + conformance), `server/src/dbembeddings/veclance.rs`, `server/src/dbembeddings/vecqdrant.rs`, `server/src/lib.rs` (FakeVectorStore)

**Interfaces:**
- Produces (on `trait VectorStore`):

```rust
    async fn read_fingerprint(&self) -> anyhow::Result<Option<String>>;
    async fn write_fingerprint(&self, fingerprint: &str) -> anyhow::Result<()>;
    async fn drop_all_collections(&self) -> anyhow::Result<()>;
```

- [ ] **Step 1: Failing conformance checks** — add to `conformance` module in `server/src/dbembeddings/mod.rs`:

```rust
    pub(crate) async fn fingerprint_round_trips_and_starts_absent(store: &dyn VectorStore) {
        assert_eq!(store.read_fingerprint().await.unwrap(), None, "fresh store has none");
        store.write_fingerprint("fastembed:default:1024").await.unwrap();
        assert_eq!(
            store.read_fingerprint().await.unwrap().as_deref(),
            Some("fastembed:default:1024")
        );
        // Overwrite wins.
        store.write_fingerprint("ollama:nomic:768").await.unwrap();
        assert_eq!(
            store.read_fingerprint().await.unwrap().as_deref(),
            Some("ollama:nomic:768")
        );
    }

    pub(crate) async fn drop_all_removes_every_collection_but_not_the_fingerprint_slot(
        store: &dyn VectorStore,
        c1: &str,
        c2: &str,
    ) {
        store.write_fingerprint("fp1").await.unwrap();
        store.store(c1, &[row("a.md", "h", "x")]).await.unwrap();
        store.store(c2, &[row("b.md", "h", "y")]).await.unwrap();

        store.drop_all_collections().await.unwrap();

        assert!(store.collection_names().await.unwrap().is_empty(), "no vault collections left");
        assert!(store.indexed_notes(c1).await.unwrap().is_empty());
        // The fingerprint slot is metadata, not a collection: still writable/readable.
        store.write_fingerprint("fp2").await.unwrap();
        assert_eq!(store.read_fingerprint().await.unwrap().as_deref(), Some("fp2"));
    }

    pub(crate) async fn fingerprint_slot_never_appears_as_a_collection(store: &dyn VectorStore) {
        store.write_fingerprint("fp").await.unwrap();
        let names = store.collection_names().await.unwrap();
        assert!(names.is_empty(), "metadata must not leak into collections: {names:?}");
        assert!(store.list_collections().await.unwrap().is_empty());
    }
```

Wire them into `server/src/dbembeddings/veclance.rs` tests:

```rust
    #[tokio::test]
    async fn conformance_fingerprint_round_trip() {
        let (_dir, s) = store().await;
        conformance::fingerprint_round_trips_and_starts_absent(&s).await;
    }

    #[tokio::test]
    async fn conformance_drop_all() {
        let (_dir, s) = store().await;
        conformance::drop_all_removes_every_collection_but_not_the_fingerprint_slot(&s, "va", "vb")
            .await;
    }

    #[tokio::test]
    async fn conformance_fingerprint_not_a_collection() {
        let (_dir, s) = store().await;
        conformance::fingerprint_slot_never_appears_as_a_collection(&s).await;
    }
```

And into `server/src/dbembeddings/vecqdrant.rs` tests (same three, each with the existing `#[ignore = "needs a live Qdrant (set QDRANT_URL, default localhost:6334)"]` attribute and a fresh `store("fingerprint")` / `store("dropall")` / `store("fpslot")` tag).

- [ ] **Step 2: Run** `cargo test -p kimun_server dbembeddings` — compile errors (trait methods missing).

- [ ] **Step 3: Implement**

Trait additions in `server/src/dbembeddings/mod.rs` (append to `trait VectorStore`, after `collection_names`):

```rust
    /// The embedder fingerprint recorded with this store's data, if any —
    /// `None` on a store that has never had one written (design/adr/0025).
    async fn read_fingerprint(&self) -> anyhow::Result<Option<String>>;

    /// Records the embedder fingerprint. Overwrites any previous value.
    async fn write_fingerprint(&self, fingerprint: &str) -> anyhow::Result<()>;

    /// Drops every vault collection (all stored vectors). Startup uses this
    /// when the configured embedder's fingerprint no longer matches the stored
    /// one — the old vectors are unusable by definition, and the now-empty
    /// server makes every client's next reconciliation re-push everything
    /// (design/adr/0025). The fingerprint slot itself is metadata and survives.
    async fn drop_all_collections(&self) -> anyhow::Result<()>;
```

`VecLance`: keep the root path — change the struct and constructor:

```rust
pub struct VecLance {
    /// Vector width every table is created at — the embedder's dimension,
    /// fixed at composition time.
    dim: usize,
    connection: Connection,
    /// The store's root directory — the embedder fingerprint lives here as a
    /// plain file next to the Lance datasets (design/adr/0025).
    root: std::path::PathBuf,
}
```

```rust
    pub async fn new(path: impl AsRef<Path>, dim: usize) -> anyhow::Result<Self> {
        let root = path.as_ref().to_path_buf();
        let uri = root.to_string_lossy().to_string();
        let connection = connect(&uri).execute().await?;
        Ok(Self { dim, connection, root })
    }

    /// The fingerprint file inside the store directory.
    fn fingerprint_path(&self) -> std::path::PathBuf {
        self.root.join("embedder.fingerprint")
    }
```

Trait impls (append inside `impl VectorStore for VecLance`):

```rust
    async fn read_fingerprint(&self) -> anyhow::Result<Option<String>> {
        match tokio::fs::read_to_string(self.fingerprint_path()).await {
            Ok(s) => Ok(Some(s.trim().to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    async fn write_fingerprint(&self, fingerprint: &str) -> anyhow::Result<()> {
        tokio::fs::create_dir_all(&self.root).await?;
        tokio::fs::write(self.fingerprint_path(), fingerprint).await?;
        Ok(())
    }

    async fn drop_all_collections(&self) -> anyhow::Result<()> {
        for name in self.connection.table_names().execute().await? {
            self.connection.drop_table(&name).await?;
        }
        Ok(())
    }
```

(If `drop_table` needs a builder in the pinned lancedb version — check `cargo doc`/source; use `self.connection.drop_table(&name).await?` or `.execute().await?` accordingly.)

Note: kimun's "no direct fs outside nfs" rule applies to **core**; the server crate already does fs in `config.rs`, so a plain file here is consistent.

`VecQdrant`: fingerprint lives in a reserved qdrant collection holding one point.

```rust
    /// The reserved qdrant collection holding the embedder fingerprint — inside
    /// the server's prefix namespace, excluded from collection listings by the
    /// `__` marker (design/adr/0025).
    fn fingerprint_collection(&self) -> String {
        self.collection_name("__fingerprint")
    }
```

Update `collection_names` filter — after the prefix strip, exclude reserved names:

```rust
            .filter_map(|c| {
                let name = if dash_prefix.is_empty() {
                    Some(c.name)
                } else {
                    c.name.strip_prefix(&dash_prefix).map(str::to_string)
                }?;
                // Reserved metadata collections (fingerprint) are not vaults.
                (!name.starts_with("__")).then_some(name)
            })
```

Trait impls (append inside `impl VectorStore for VecQdrant`):

```rust
    async fn read_fingerprint(&self) -> anyhow::Result<Option<String>> {
        let name = self.fingerprint_collection();
        if !self.collection_exists(&name).await? {
            return Ok(None);
        }
        let scroll = self
            .client
            .scroll(
                ScrollPointsBuilder::new(&name)
                    .with_payload(true)
                    .with_vectors(false)
                    .limit(1),
            )
            .await?;
        Ok(scroll
            .result
            .first()
            .and_then(|p| p.payload.get("fingerprint"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()))
    }

    async fn write_fingerprint(&self, fingerprint: &str) -> anyhow::Result<()> {
        let name = self.fingerprint_collection();
        if !self.collection_exists(&name).await? {
            self.client
                .create_collection(
                    CreateCollectionBuilder::new(&name)
                        .vectors_config(VectorParamsBuilder::new(1, Distance::Cosine)),
                )
                .await?;
        }
        let mut payload = HashMap::new();
        payload.insert("fingerprint".to_string(), Value::from(fingerprint.to_string()));
        // Fixed point id → an upsert overwrites the previous fingerprint.
        let point = PointStruct::new(
            "00000000-0000-0000-0000-000000000001".to_string(),
            vec![0.0f32],
            payload,
        );
        self.client
            .upsert_points(UpsertPointsBuilder::new(&name, vec![point]).wait(true))
            .await?;
        Ok(())
    }

    async fn drop_all_collections(&self) -> anyhow::Result<()> {
        for vault in self.collection_names().await? {
            let full = self.collection_name(&vault);
            self.client.delete_collection(&full).await?;
        }
        Ok(())
    }
```

`FakeVectorStore` in `server/src/lib.rs` `test_support` — add fields + impls:

```rust
        pub fingerprint: Mutex<Option<String>>,
        pub dropped_all: Mutex<bool>,
```

(add to the struct; in `Default::default()` add `fingerprint: Mutex::new(None), dropped_all: Mutex::new(false),`). Trait impls:

```rust
        async fn read_fingerprint(&self) -> anyhow::Result<Option<String>> {
            Ok(self.fingerprint.lock().unwrap().clone())
        }
        async fn write_fingerprint(&self, fingerprint: &str) -> anyhow::Result<()> {
            *self.fingerprint.lock().unwrap() = Some(fingerprint.to_string());
            Ok(())
        }
        async fn drop_all_collections(&self) -> anyhow::Result<()> {
            *self.dropped_all.lock().unwrap() = true;
            Ok(())
        }
```

- [ ] **Step 4: Run** `cargo test -p kimun_server` — PASS (lance conformance live, qdrant ignored).

---

### Task 6: Startup fingerprint check → wipe on mismatch

**Files:**
- Modify: `server/src/lib.rs` (add a testable free function), `server/src/bin/kimun-server.rs` (call it)

**Interfaces:**
- Consumes: `VectorStore::{read_fingerprint, write_fingerprint, drop_all_collections}` (Task 5), `EmbedderConfig::fingerprint` (Task 1).
- Produces (in `server/src/lib.rs`, public):

```rust
pub async fn enforce_embedder_fingerprint(
    store: &(dyn VectorStore + Send + Sync),
    expected: &str,
) -> anyhow::Result<bool>  // true = data was wiped
```

- [ ] **Step 1: Failing tests** — in `server/src/lib.rs` `tests` module:

```rust
    #[tokio::test]
    async fn fingerprint_fresh_store_records_without_wiping() {
        let store = FakeVectorStore::default();
        let wiped = enforce_embedder_fingerprint(&store, "fastembed:default:1024")
            .await
            .unwrap();
        assert!(!wiped);
        assert!(!*store.dropped_all.lock().unwrap());
        assert_eq!(
            store.fingerprint.lock().unwrap().as_deref(),
            Some("fastembed:default:1024")
        );
    }

    #[tokio::test]
    async fn fingerprint_match_is_a_no_op() {
        let store = FakeVectorStore::default();
        *store.fingerprint.lock().unwrap() = Some("fastembed:default:1024".to_string());
        let wiped = enforce_embedder_fingerprint(&store, "fastembed:default:1024")
            .await
            .unwrap();
        assert!(!wiped);
        assert!(!*store.dropped_all.lock().unwrap());
    }

    #[tokio::test]
    async fn fingerprint_mismatch_wipes_and_rerecords() {
        // The embedder changed: stored vectors are garbage for the new model,
        // and reconciliation can't see it (note hashes unchanged) — wipe, so
        // every client's next reconcile re-pushes everything (design/adr/0025).
        let store = FakeVectorStore::default();
        *store.fingerprint.lock().unwrap() = Some("fastembed:default:1024".to_string());
        let wiped = enforce_embedder_fingerprint(&store, "ollama:nomic-embed-text:768")
            .await
            .unwrap();
        assert!(wiped);
        assert!(*store.dropped_all.lock().unwrap());
        assert_eq!(
            store.fingerprint.lock().unwrap().as_deref(),
            Some("ollama:nomic-embed-text:768")
        );
    }
```

- [ ] **Step 2: Run** `cargo test -p kimun_server fingerprint_` — compile error (fn missing).

- [ ] **Step 3: Implement** in `server/src/lib.rs` (after `deduplicate_chunks`, before `IndexStats`):

```rust
/// Startup guard for the **embedder fingerprint** (design/adr/0025): compares the
/// configured embedder's fingerprint against the one recorded with the store's
/// data. On mismatch the stored vectors are unusable by definition — drop every
/// collection and record the new fingerprint; the now-empty server makes every
/// client's next reconciliation re-push everything. A fresh store just records
/// it. Returns `true` when data was wiped (the caller logs loudly).
pub async fn enforce_embedder_fingerprint(
    store: &(dyn VectorStore + Send + Sync),
    expected: &str,
) -> anyhow::Result<bool> {
    match store.read_fingerprint().await? {
        Some(existing) if existing == expected => Ok(false),
        Some(_) => {
            store.drop_all_collections().await?;
            store.write_fingerprint(expected).await?;
            Ok(true)
        }
        None => {
            store.write_fingerprint(expected).await?;
            Ok(false)
        }
    }
}
```

In `server/src/bin/kimun-server.rs` `create_rag_from_config`, right after the store is built (after the `let store: Arc<dyn ...> = match &config.vector_db { ... };` block):

```rust
    // Embedder fingerprint check (design/adr/0025): a changed embedder makes every
    // stored vector garbage, and reconciliation can't detect it — wipe here so
    // clients re-push against an empty server.
    let fingerprint = embedder_cfg.fingerprint(embedder.dimension());
    if kimun_server::enforce_embedder_fingerprint(store.as_ref(), &fingerprint).await? {
        tracing::warn!(
            "Embedder changed (fingerprint now `{}`): wiped ALL stored collections. \
             Every vault re-indexes on its next reconciliation.",
            fingerprint
        );
    }
```

(`embedder_cfg` is the `Some` binding from Task 4's early return.)

- [ ] **Step 4: Run** `cargo test -p kimun_server && cargo build -p kimun_server` — PASS.

---

### Task 7: Web UI config form — embedder + vector DB sections

**Files:**
- Modify: `server/src/config.rs` (`ConfigForm` + `apply_form` + tests), `server/src/dbembeddings/embedder/fastembedder.rs` (`supported_models`), `server/src/webui.rs` (`config_markup` + test form strings + new tests)

**Interfaces:**
- Produces: `ConfigForm` fields `embedder_provider, fastembed_model, embedder_url, embedder_model, embedder_api_key, vector_db, lance_path, qdrant_url, qdrant_collection` (all `String`); `pub fn supported_models() -> Vec<(String, usize)>` in fastembedder (model code, dim).
- Form value contract: `embedder_provider ∈ {none, fastembed, ollama, openai}`, `vector_db ∈ {lance, qdrant}`.

- [ ] **Step 1: Failing tests**

In `server/src/config.rs` tests — update the `form()` helper (all existing callers keep working):

```rust
    fn form(provider: &str, api_key: &str) -> ConfigForm {
        ConfigForm {
            host: "127.0.0.1".into(),
            port: "7573".into(),
            provider: provider.into(),
            model: "m".into(),
            api_key: api_key.into(),
            embedder_provider: "none".into(),
            fastembed_model: String::new(),
            embedder_url: String::new(),
            embedder_model: String::new(),
            embedder_api_key: String::new(),
            vector_db: "lance".into(),
            lance_path: "./rag_lance".into(),
            qdrant_url: String::new(),
            qdrant_collection: String::new(),
            reranker_enabled: Some("on".into()),
            reranker_top_k: "20".into(),
            auth_token: String::new(),
        }
    }
```

New tests:

```rust
    #[test]
    fn apply_form_embedder_none_clears_embedder() {
        let cfg: RagConfig = toml::from_str(
            "[server]\n[vector_db]\ntype = \"lance\"\n[embedder]\ntype = \"fastembed\"\nmodel = \"BGESmallENV15\"\n[reranker]\n",
        )
        .unwrap();
        let out = cfg.apply_form(form("none", "")).unwrap();
        assert!(out.embedder.is_none(), "none must clear to unconfigured");
    }

    #[test]
    fn apply_form_fastembed_requires_a_model() {
        let cfg = RagConfig::default();
        let mut f = form("none", "");
        f.embedder_provider = "fastembed".into();
        f.fastembed_model = String::new();
        let err = cfg.apply_form(f).unwrap_err();
        assert!(err.to_string().contains("model"));

        let mut f = form("none", "");
        f.embedder_provider = "fastembed".into();
        f.fastembed_model = "Xenova/bge-small-en-v1.5".into();
        let out = cfg.apply_form(f).unwrap();
        match out.embedder {
            Some(EmbedderConfig::FastEmbed { model }) => {
                assert_eq!(model.as_deref(), Some("Xenova/bge-small-en-v1.5"))
            }
            other => panic!("expected fastembed, got {other:?}"),
        }
    }

    #[test]
    fn apply_form_ollama_requires_url_and_model_and_carries_prefixes() {
        let cfg: RagConfig = toml::from_str(
            "[server]\n[vector_db]\ntype = \"lance\"\n[embedder]\ntype = \"ollama\"\nurl = \"http://old:11434\"\nmodel = \"old\"\ndoc_prefix = \"d: \"\nquery_prefix = \"q: \"\n[reranker]\n",
        )
        .unwrap();
        // Missing url → friendly error.
        let mut f = form("none", "");
        f.embedder_provider = "ollama".into();
        f.embedder_model = "nomic-embed-text".into();
        assert!(cfg.apply_form(f).is_err());
        // Same provider → prefixes (file-only knobs) carry over.
        let mut f = form("none", "");
        f.embedder_provider = "ollama".into();
        f.embedder_url = "http://new:11434".into();
        f.embedder_model = "nomic-embed-text".into();
        let out = cfg.apply_form(f).unwrap();
        match out.embedder {
            Some(EmbedderConfig::Ollama { url, model, doc_prefix, query_prefix }) => {
                assert_eq!(url, "http://new:11434");
                assert_eq!(model, "nomic-embed-text");
                assert_eq!(doc_prefix, "d: ");
                assert_eq!(query_prefix, "q: ");
            }
            other => panic!("expected ollama, got {other:?}"),
        }
    }

    #[test]
    fn apply_form_openai_embedder_key_carries_only_while_type_unchanged() {
        let cfg: RagConfig = toml::from_str(
            "[server]\n[vector_db]\ntype = \"lance\"\n[embedder]\ntype = \"openai\"\nurl = \"https://api.openai.com/v1\"\nmodel = \"text-embedding-3-small\"\napi_key = \"emb-key\"\n[reranker]\n",
        )
        .unwrap();
        // Same type, blank key → carried.
        let mut f = form("none", "");
        f.embedder_provider = "openai".into();
        f.embedder_url = "https://api.openai.com/v1".into();
        f.embedder_model = "text-embedding-3-small".into();
        let out = cfg.apply_form(f).unwrap();
        match &out.embedder {
            Some(EmbedderConfig::OpenAI { api_key, .. }) => {
                assert_eq!(api_key.as_deref(), Some("emb-key"))
            }
            other => panic!("expected openai, got {other:?}"),
        }
        // Switched to ollama and back-to-none paths must not leak the key:
        let mut f = form("none", "");
        f.embedder_provider = "ollama".into();
        f.embedder_url = "http://x:11434".into();
        f.embedder_model = "m".into();
        let out = cfg.apply_form(f).unwrap();
        assert!(matches!(out.embedder, Some(EmbedderConfig::Ollama { .. })));
    }

    #[test]
    fn apply_form_vector_db_switch() {
        let cfg = RagConfig::default();
        // lance with explicit path
        let mut f = form("none", "");
        f.vector_db = "lance".into();
        f.lance_path = "/data/lance".into();
        let out = cfg.apply_form(f).unwrap();
        match out.vector_db {
            VectorDbConfig::Lance { path } => assert_eq!(path, PathBuf::from("/data/lance")),
            other => panic!("expected lance, got {other:?}"),
        }
        // lance with blank path → generated default (data-dir absolute)
        let mut f = form("none", "");
        f.vector_db = "lance".into();
        f.lance_path = String::new();
        let out = cfg.apply_form(f).unwrap();
        assert!(matches!(out.vector_db, VectorDbConfig::Lance { .. }));
        // qdrant with blanks → defaults
        let mut f = form("none", "");
        f.vector_db = "qdrant".into();
        let out = cfg.apply_form(f).unwrap();
        match out.vector_db {
            VectorDbConfig::Qdrant { url, collection } => {
                assert_eq!(url, default_qdrant_url());
                assert_eq!(collection, default_qdrant_collection());
            }
            other => panic!("expected qdrant, got {other:?}"),
        }
    }
```

In `server/src/webui.rs` tests: every existing form string gains the new fields. Replace the four `let form = "..."` strings — e.g. `config_submit_persists_to_file` becomes:

```rust
        let form = "host=127.0.0.1&port=7573&provider=claude&model=my-model&api_key=&embedder_provider=none&fastembed_model=&embedder_url=&embedder_model=&embedder_api_key=&vector_db=qdrant&lance_path=&qdrant_url=&qdrant_collection=&reranker_top_k=20&auth_token=";
```

(same suffix `&embedder_provider=none&fastembed_model=&embedder_url=&embedder_model=&embedder_api_key=&vector_db=qdrant&lance_path=&qdrant_url=&qdrant_collection=` inserted into the other three; keep `vector_db=qdrant` so those tests preserve their qdrant configs). Add new webui tests:

```rust
    #[tokio::test]
    async fn config_form_saves_embedder_and_vector_db() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rag.conf");
        let app = app(state_from(
            "[server]\n[vector_db]\ntype = \"qdrant\"\n[reranker]\n",
            path.clone(),
        ));
        let form = "host=127.0.0.1&port=7573&provider=none&model=&api_key=&embedder_provider=fastembed&fastembed_model=Xenova%2Fbge-small-en-v1.5&embedder_url=&embedder_model=&embedder_api_key=&vector_db=lance&lance_path=%2Fdata%2Flance&qdrant_url=&qdrant_collection=&reranker_top_k=20&auth_token=";
        let resp = app
            .oneshot(
                Request::post("/config")
                    .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(body_text(resp).await.contains("Saved"));

        let saved = RagConfig::from_file(path).unwrap();
        match saved.embedder {
            Some(crate::config::EmbedderConfig::FastEmbed { model }) => {
                assert_eq!(model.as_deref(), Some("Xenova/bge-small-en-v1.5"))
            }
            other => panic!("expected fastembed, got {other:?}"),
        }
        assert!(matches!(
            saved.vector_db,
            crate::config::VectorDbConfig::Lance { .. }
        ));
    }

    #[tokio::test]
    async fn unconfigured_config_page_preselects_embedder_none_and_warns() {
        let app = app(unconfigured_state_with_path());
        let resp = app
            .oneshot(Request::get("/config").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let html = body_text(resp).await;
        assert!(
            html.contains(r#"<select name="embedder_provider""#),
            "embedder select must render"
        );
        assert!(html.contains("invalidates"), "wipe warning must render");
    }
```

with helper:

```rust
    fn unconfigured_state_with_path() -> Arc<AppState> {
        let config: RagConfig =
            toml::from_str("[server]\n[vector_db]\ntype = \"lance\"\n[reranker]\n").unwrap();
        Arc::new(AppState::new(None, config).with_config_path(std::path::PathBuf::from("/dev/null")))
    }
```

- [ ] **Step 2: Run** `cargo test -p kimun_server` — compile errors.

- [ ] **Step 3: Implement**

`server/src/dbembeddings/embedder/fastembedder.rs`:

```rust
/// Every bundled fastembed model as `(model code, dimension)` — feeds the web
/// UI's model dropdown so choosing a local model is always explicit (design/adr/0024).
pub fn supported_models() -> Vec<(String, usize)> {
    TextEmbedding::list_supported_models()
        .into_iter()
        .map(|i| (i.model_code, i.dim))
        .collect()
}
```

(plus a smoke test:)

```rust
    #[test]
    fn supported_models_is_nonempty_and_carries_dims() {
        let models = supported_models();
        assert!(!models.is_empty());
        assert!(models.iter().any(|(code, dim)| code == "Xenova/bge-small-en-v1.5" && *dim == 384));
    }
```

`server/src/config.rs` — extend `ConfigForm`:

```rust
pub struct ConfigForm {
    pub host: String,
    pub port: String,
    pub provider: String,
    pub model: String,
    pub api_key: String,
    pub embedder_provider: String,
    pub fastembed_model: String,
    pub embedder_url: String,
    pub embedder_model: String,
    pub embedder_api_key: String,
    pub vector_db: String,
    pub lance_path: String,
    pub qdrant_url: String,
    pub qdrant_collection: String,
    #[serde(default)]
    pub reranker_enabled: Option<String>,
    pub reranker_top_k: String,
    pub auth_token: String,
}
```

`apply_form` — after the LLM block, before `let mut cfg = self.clone();`:

```rust
        // "none" → unconfigured: clear the embedder entirely (design/adr/0024). The
        // fastembed model is always an explicit choice — no hidden default.
        let embedder = match f.embedder_provider.as_str() {
            "none" => None,
            "fastembed" => {
                let model = f.fastembed_model.trim();
                if model.is_empty() {
                    anyhow::bail!("Pick a fastembed model.");
                }
                Some(EmbedderConfig::FastEmbed {
                    model: Some(model.to_string()),
                })
            }
            "ollama" => {
                let (url, model) = (f.embedder_url.trim(), f.embedder_model.trim());
                if url.is_empty() || model.is_empty() {
                    anyhow::bail!("The Ollama embedder needs a URL and a model.");
                }
                // Prefixes are file-only knobs; carry them while the type is
                // unchanged so a web save never erases a hand-edited value.
                let (doc_prefix, query_prefix) = match &self.embedder {
                    Some(EmbedderConfig::Ollama {
                        doc_prefix,
                        query_prefix,
                        ..
                    }) => (doc_prefix.clone(), query_prefix.clone()),
                    _ => (String::new(), String::new()),
                };
                Some(EmbedderConfig::Ollama {
                    url: url.to_string(),
                    model: model.to_string(),
                    doc_prefix,
                    query_prefix,
                })
            }
            "openai" => {
                let (url, model) = (f.embedder_url.trim(), f.embedder_model.trim());
                if url.is_empty() || model.is_empty() {
                    anyhow::bail!("The OpenAI-compatible embedder needs a URL and a model.");
                }
                // Blank key keeps the current one only while the type is
                // unchanged (a switched embedder must not inherit a key);
                // prefixes carry under the same rule.
                let (current_key, doc_prefix, query_prefix) = match &self.embedder {
                    Some(EmbedderConfig::OpenAI {
                        api_key,
                        doc_prefix,
                        query_prefix,
                        ..
                    }) => (api_key.clone(), doc_prefix.clone(), query_prefix.clone()),
                    _ => (None, String::new(), String::new()),
                };
                let api_key = if f.embedder_api_key.is_empty() {
                    current_key
                } else {
                    Some(f.embedder_api_key.clone())
                };
                Some(EmbedderConfig::OpenAI {
                    url: url.to_string(),
                    model: model.to_string(),
                    api_key,
                    doc_prefix,
                    query_prefix,
                })
            }
            other => anyhow::bail!("Unknown embedder provider: {other}"),
        };

        let vector_db = match f.vector_db.as_str() {
            "lance" => {
                let path = f.lance_path.trim();
                VectorDbConfig::Lance {
                    path: if path.is_empty() {
                        generated_lance_path()
                    } else {
                        PathBuf::from(path)
                    },
                }
            }
            "qdrant" => VectorDbConfig::Qdrant {
                url: {
                    let url = f.qdrant_url.trim();
                    if url.is_empty() {
                        default_qdrant_url()
                    } else {
                        url.to_string()
                    }
                },
                collection: {
                    let c = f.qdrant_collection.trim();
                    if c.is_empty() {
                        default_qdrant_collection()
                    } else {
                        c.to_string()
                    }
                },
            },
            other => anyhow::bail!("Unknown vector DB: {other}"),
        };
```

and in the assignment block add:

```rust
        cfg.embedder = embedder;
        cfg.vector_db = vector_db;
```

Also update `apply_form`'s doc comment to mention the embedder `none` sentinel and the vector-db rules (design/adr/0024).

`server/src/webui.rs` `config_markup` — insert two cards between the "Server" card and the "LLM" card:

```rust
    let embedder_providers = ["none", "fastembed", "ollama", "openai"];
    let current_embedder = c.embedder.as_ref().map(|e| e.provider()).unwrap_or("none");
    let fastembed_models = crate::dbembeddings::embedder::fastembedder::supported_models();
    let (current_fastembed, current_url, current_model) = match &c.embedder {
        Some(crate::config::EmbedderConfig::FastEmbed { model }) => {
            (model.clone().unwrap_or_default(), String::new(), String::new())
        }
        Some(crate::config::EmbedderConfig::Ollama { url, model, .. })
        | Some(crate::config::EmbedderConfig::OpenAI { url, model, .. }) => {
            (String::new(), url.clone(), model.clone())
        }
        None => (String::new(), String::new(), String::new()),
    };
    let embedder_key_set = matches!(
        &c.embedder,
        Some(crate::config::EmbedderConfig::OpenAI { api_key: Some(_), .. })
    );
    let (current_vector_db, lance_path, qdrant_url, qdrant_collection) = match &c.vector_db {
        crate::config::VectorDbConfig::Lance { path } => (
            "lance",
            path.display().to_string(),
            String::new(),
            String::new(),
        ),
        crate::config::VectorDbConfig::Qdrant { url, collection } => {
            ("qdrant", String::new(), url.clone(), collection.clone())
        }
    };
```

markup (inside the form, after the Server card):

```rust
            div .card {
                h2 { "Embedder" }
                @if c.embedder.is_none() {
                    p .flash.err { "No embedder configured — the server is unconfigured: indexing and search are disabled until one is set." }
                }
                label { "Provider" }
                select name="embedder_provider" {
                    @for p in embedder_providers {
                        option value=(p) selected[p == current_embedder] {
                            @if p == "none" { "— none (unconfigured) —" } @else { (p) }
                        }
                    }
                }
                p .muted { "Changing the embedder invalidates all indexed data — on the next start the server wipes stored vectors and every vault re-indexes on its next sync." }
                label { "Fastembed model (fastembed only)" }
                select name="fastembed_model" {
                    option value="" selected[current_fastembed.is_empty()] { "— pick a model —" }
                    @for (code, dim) in &fastembed_models {
                        option value=(code) selected[code.eq_ignore_ascii_case(&current_fastembed)] {
                            (code) " (" (dim) " dims)"
                        }
                    }
                }
                div .row {
                    div { label { "URL (ollama / openai)" } input type="text" name="embedder_url" value=(current_url); }
                    div { label { "Model (ollama / openai)" } input type="text" name="embedder_model" value=(current_model); }
                }
                label { "API key (openai only)" }
                input type="password" name="embedder_api_key" placeholder=(if embedder_key_set { "unchanged (a key is set)" } else { "from environment if blank" });
                p .muted { "Instruction prefixes (doc_prefix / query_prefix) are file-only settings; a save here keeps them." }
            }
            div .card {
                h2 { "Vector DB" }
                label { "Backend" }
                select name="vector_db" {
                    option value="lance" selected[current_vector_db == "lance"] { "LanceDB (embedded, local)" }
                    option value="qdrant" selected[current_vector_db == "qdrant"] { "Qdrant (server)" }
                }
                label { "LanceDB path (lance only)" }
                input type="text" name="lance_path" value=(lance_path) placeholder="default: data dir";
                div .row {
                    div { label { "Qdrant URL (qdrant only)" } input type="text" name="qdrant_url" value=(qdrant_url) placeholder="http://localhost:6333"; }
                    div { label { "Qdrant collection prefix (qdrant only)" } input type="text" name="qdrant_collection" value=(qdrant_collection) placeholder="kimun_embeddings"; }
                }
            }
```

Also update the dashboard footer note (`webui.rs:301`) to: `"The vector store and embedder apply at startup. Save changes here, then restart the server."` — actually that line lives on the dashboard; change it to reference the config page instead of the config file:

```rust
        p .muted { "The vector store and embedder are fixed at startup. Change them in Config and restart the server." }
```

- [ ] **Step 4: Run** `cargo test -p kimun_server` — PASS.

---

### Task 8: Client — `Health.embedder` + `ServerCapability` probe

**Files:**
- Modify: `client/src/dto.rs`, `client/src/sync.rs`

**Interfaces:**
- Produces: `Health.embedder: Option<String>`; `pub enum ServerCapability { Unconfigured, SemanticOnly, Full }` in `client/src/sync.rs`; `RagSync::probe() -> Option<ServerCapability>`.
- Consumers: `tui/src/rag.rs` (Task 9).

- [ ] **Step 1: Failing tests**

`client/src/dto.rs`:

```rust
    #[test]
    fn health_parses_unconfigured_null_embedder() {
        // An unconfigured server (no embedder, design/adr/0024) sends embedder: null.
        let json = r#"{"status":"ok","reranker":true,"embedder":null,"llm_provider":null,"auth_required":false}"#;
        let health: Health = serde_json::from_str(json).expect("must parse null embedder");
        assert!(health.embedder.is_none());
    }

    #[test]
    fn health_parses_configured_embedder() {
        let json = r#"{"status":"ok","reranker":true,"embedder":"fastembed","llm_provider":null,"auth_required":false}"#;
        let health: Health = serde_json::from_str(json).unwrap();
        assert_eq!(health.embedder.as_deref(), Some("fastembed"));
    }

    #[test]
    fn health_tolerates_missing_embedder_field() {
        // An older server without the field must still parse (probe stays green).
        let json = r#"{"status":"ok","reranker":true,"llm_provider":"gemini","auth_required":false}"#;
        let health: Health = serde_json::from_str(json).unwrap();
        assert!(health.embedder.is_none());
    }
```

`client/src/sync.rs` (tests module):

```rust
    #[test]
    fn capability_from_health_fields() {
        use crate::dto::Health;
        let h = |embedder: Option<&str>, llm: Option<&str>| Health {
            status: "ok".into(),
            reranker: false,
            embedder: embedder.map(str::to_string),
            llm_provider: llm.map(str::to_string),
            auth_required: false,
        };
        assert_eq!(
            ServerCapability::from_health(&h(None, None)),
            ServerCapability::Unconfigured
        );
        assert_eq!(
            // An LLM without an embedder still can't answer — retrieval is dead.
            ServerCapability::from_health(&h(None, Some("gemini"))),
            ServerCapability::Unconfigured
        );
        assert_eq!(
            ServerCapability::from_health(&h(Some("fastembed"), None)),
            ServerCapability::SemanticOnly
        );
        assert_eq!(
            ServerCapability::from_health(&h(Some("fastembed"), Some("gemini"))),
            ServerCapability::Full
        );
    }
```

- [ ] **Step 2: Run** `cargo test -p kimun_server_client` — compile errors.

- [ ] **Step 3: Implement**

`client/src/dto.rs` — add to `Health` (above `llm_provider`):

```rust
    /// The configured embedder provider, or `None` on an *unconfigured* server
    /// (no embedder → no indexing, no search, design/adr/0024). Optional for the same
    /// reason as `llm_provider`: the server sends an explicit `null`.
    #[serde(default)]
    pub embedder: Option<String>,
```

`client/src/sync.rs` — add after the imports:

```rust
/// What a reachable server can do, derived from `/health` (design/adr/0024): search
/// needs an embedder, question-answering needs an embedder AND an LLM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerCapability {
    /// No embedder configured — nothing works server-side; the client must not
    /// push or reconcile (every call would 503).
    Unconfigured,
    /// Embedder, no LLM: search and sync work, question-answering does not.
    SemanticOnly,
    /// Embedder and LLM: everything works.
    Full,
}

impl ServerCapability {
    /// Derives the capability from a health probe's fields.
    pub fn from_health(health: &crate::dto::Health) -> Self {
        match (health.embedder.is_some(), health.llm_provider.is_some()) {
            (false, _) => ServerCapability::Unconfigured,
            (true, false) => ServerCapability::SemanticOnly,
            (true, true) => ServerCapability::Full,
        }
    }

    /// Whether push/reconcile/search are usable.
    pub fn search_available(self) -> bool {
        !matches!(self, ServerCapability::Unconfigured)
    }

    /// Whether question-answering is usable.
    pub fn llm_available(self) -> bool {
        matches!(self, ServerCapability::Full)
    }
}
```

Replace `RagSync::probe`:

```rust
    /// Probe reachability and capability in one `/health` request: `None` =
    /// offline; otherwise the server's [`ServerCapability`] — `Unconfigured`
    /// (no embedder: don't sync), `SemanticOnly` (search, no Q&A), or `Full`.
    pub async fn probe(&self) -> Option<ServerCapability> {
        self.client
            .health()
            .await
            .ok()
            .map(|h| ServerCapability::from_health(&h))
    }
```

- [ ] **Step 4: Run** `cargo test -p kimun_server_client` — PASS. (`cargo build -p kimun-tui` will fail until Task 9 — expected, do them back-to-back.)

---

### Task 9: TUI — `NotConfigured` status, skip sync on unconfigured

**Files:**
- Modify: `tui/src/rag.rs`

**Interfaces:**
- Consumes: `ServerCapability` from `kimun_server_client::sync`.
- Produces: `RagStatus::NotConfigured` (label `"rag: not configured"`, `llm_available() == false`). Ask gate (`editor.rs:1432`) and semantic panel need no change: Ask is already gated by `llm_available()`, and the semantic panel already degrades to empty rows on a server error while the footer explains why.

- [ ] **Step 1: Failing test** — `tui/src/rag.rs` has no test module; add one:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_configured_status_labels_and_gates() {
        assert_eq!(
            RagStatus::NotConfigured.label(),
            Some("rag: not configured")
        );
        assert!(!RagStatus::NotConfigured.llm_available());
    }
}
```

- [ ] **Step 2: Run** `cargo test -p kimun-tui --bins not_configured` — compile error.

- [ ] **Step 3: Implement**

`tui/src/rag.rs` — import and enum:

```rust
use kimun_server_client::{RagClient, sync::{RagSync, ServerCapability}};
```

Add variant to `RagStatus` (after `Offline`):

```rust
    /// Reachable but the server has no embedder configured (design/adr/0024): nothing
    /// works server-side, so the loop skips pushing and reconciling entirely —
    /// every call would 503 — and just reports the state.
    NotConfigured,
```

`label()` arm:

```rust
            RagStatus::NotConfigured => Some("rag: not configured"),
```

(`llm_available()` needs no change — `matches!` on the two `llm_available: true` shapes already returns false.)

Loop body — replace the probe block:

```rust
            // One probe drives reachability and capability (design/adr/0024): offline,
            // unconfigured (skip sync — the server rejects everything), or
            // semantic-only/full (llm_available gates Ask).
            let capability = match sync.probe().await {
                Some(c) => c,
                None => {
                    let _ = tx.send(AppEvent::RagStatus(RagStatus::Offline));
                    // Re-establish full consistency on the next successful tick.
                    ticks_since_reconcile = RECONCILE_EVERY_N_TICKS;
                    continue;
                }
            };
            if capability == ServerCapability::Unconfigured {
                let _ = tx.send(AppEvent::RagStatus(RagStatus::NotConfigured));
                // When an embedder appears, start with a full reconcile.
                ticks_since_reconcile = RECONCILE_EVERY_N_TICKS;
                continue;
            }
            let llm_available = capability.llm_available();
```

- [ ] **Step 4: Run** `cargo test -p kimun-tui --bins` — PASS.

---

### Task 10: Example config + smoke run + workspace green

**Files:**
- Modify: `server/config.example.toml`
- Verify: whole workspace

- [ ] **Step 1: Update `server/config.example.toml`** — replace the `[embedder]` section header comment (lines 36–41) with:

```toml
[embedder]
# Which model turns text into vectors. OPTIONAL: with no [embedder] section the
# server is UNCONFIGURED — it boots and serves the web UI, but rejects all
# indexing and search until an embedder is set (easiest from the web UI /config).
# All collections share one embedder, and the SAME model must embed documents
# and queries. Changing the embedder or model invalidates every stored vector:
# on the next start the server detects the change (embedder fingerprint) and
# wipes ALL stored collections; every vault re-indexes on its next sync.
# The vector width is detected automatically.
```

(keep the fastembed/ollama/openai examples below it unchanged).

- [ ] **Step 2: Full test suite**

Run: `cargo test --workspace`
Expected: PASS (qdrant conformance `#[ignore]`d).

- [ ] **Step 3: Smoke run** (manual verification of the unconfigured boot path):

```bash
tmp=$(mktemp -d)
cat > "$tmp/rag.conf" <<'EOF'
[server]
port = 7599
[vector_db]
type = "lance"
path = "/tmp/kimun-smoke-lance"
[reranker]
EOF
cargo run -p kimun_server --bin kimun-server -- --config "$tmp/rag.conf" &
sleep 3
curl -s http://127.0.0.1:7599/health
# Expected: {"auth_required":false,"embedder":null,"llm_provider":null,"reranker":true,"status":"ok"}
curl -s -o /dev/null -w '%{http_code}\n' -X POST http://127.0.0.1:7599/api/embeddings \
  -H 'content-type: application/json' -d '{"vault_id":"v1","query":"q"}'
# Expected: 503
curl -s http://127.0.0.1:7599/ | grep -o "unconfigured" | head -1
# Expected: unconfigured
kill %1
```

- [ ] **Step 4: Report** — summarize green tests + smoke output. Do NOT commit (user commits himself).

---

## Self-Review Notes

- ADR 0024 coverage: optional config (T1), Unconfigured error + 503 (T2, T3), absent pipeline/store (T3, T4), `/health.embedder` (T4), web form embedder+vector-db with none sentinel and fastembed dropdown (T7), banners not redirects (T3), startup pointer log (T4), client three-state capability + skip sync (T8, T9), breaking serde change documented (T1, T10).
- ADR 0025 coverage: fingerprint format (T1), store metadata seam + conformance (T5), startup enforce + wipe + loud log (T6), UI warning (T7).
- Type consistency: `AppState::new(Option<KimunRag>, RagConfig)` used in T3 webui tests, T4 main; `state.rag()` (method) vs `state.rag` (field) — webui uses the field (needs graceful rendering, not a 503), handlers use the method.
- lancedb `drop_table` call shape must be verified against the pinned version at implementation time (noted in T5).
