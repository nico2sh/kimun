//! Evaluation runner: asks one question set of one vault under one retrieval
//! configuration and records what each configuration read, said and cost.
//!
//! ```text
//! cargo run -p kimun-notes --example eval_retrieval -- \
//!     --vault <path> --questions <file.toml> \
//!     --config <server|local|agent|agent-embeddings> [--out <file.json>]
//! ```
//!
//! The questions file is TOML and lives outside the repository:
//!
//! ```toml
//! [[question]]
//! text = "what did I decide about backpressure in the pipeline?"
//! expect = ["projects/pipeline/backpressure.md"]
//! ```
//!
//! Side effects on the vault under test: `--config server` creates
//! `.kimun/vault-id` (the server collection key) if the vault has none. The
//! search index goes to the temp dir and is rebuilt on every run. `agent` runs
//! with card writing forced off. Give the server token as `KIMUN_SERVER_TOKEN`
//! rather than `--server-token`.
//!
//! `local` searches the question with the agent's stopword-free terms; when
//! that finds nothing it runs one variant per content word (at most 10)
//! through the fused search. The row records which mode gave the hits.
//!
//! `agent-embeddings` is `agent` plus one more ranked list in the agent's
//! search: the nearest sections by a Model2Vec model. Build with
//! `--features embeddings` and set `embedding_model_path` in `llm.toml` to the
//! model folder. Its vectors are cached in the temp dir.
//!
//! Correctness of the answers is judged by the owner from the JSON. The
//! question text only goes to stdout and to `--out`.
//!
//! Rows from older runs are not comparable with new ones on two columns.
//! `matched_by` now also counts the forced first search of an `agent` run,
//! and recall counts only reads that were served: a `read` or `journal` call
//! that failed no longer counts its note as read.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use clap::{Parser, ValueEnum};
use color_eyre::eyre::{Context, Result, bail, eyre as anyhow};
use kimun_core::nfs::VaultPath;
use kimun_core::system::SystemPath;
use kimun_core::{IndexFile, NoteVault, VaultConfig};
use kimun_notes::agent::config::load_llm_settings;
use kimun_notes::agent::llm::ChatClient;
use kimun_notes::agent::run::{AgentOutcome, AskInput, first_search_query, run};
use kimun_notes::agent::tools::fused_search;
use kimun_notes::ask::agent_input::agent_context;
use kimun_notes::ask::vault_context::{CHECK_LIMIT, build};
use kimun_notes::ask::{citations, server_request};
use kimun_notes::server_client::{AnswerOptions, RagClient};
use serde::{Deserialize, Serialize};

/// Notes `local` reports as read: the top of the ranked search.
const LOCAL_TOP: usize = 10;
/// Hits asked of `search_fused` when rebuilding `matched_by`.
const FUSED_LIMIT: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Config {
    Server,
    Local,
    Agent,
    AgentEmbeddings,
}

impl Config {
    fn label(self) -> &'static str {
        match self {
            Config::Server => "server",
            Config::Local => "local",
            Config::Agent => "agent",
            Config::AgentEmbeddings => "agent-embeddings",
        }
    }
}

#[derive(Parser)]
struct Args {
    /// The vault directory.
    #[arg(long)]
    vault: PathBuf,
    /// The questions TOML file.
    #[arg(long)]
    questions: PathBuf,
    #[arg(long, value_enum)]
    config: Config,
    /// Write the full results as JSON.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Base URL of the Kimun server (`--config server`).
    #[arg(long)]
    server_url: Option<String>,
    /// Bearer token of the Kimun server. Falls back to `KIMUN_SERVER_TOKEN`,
    /// which keeps it out of the shell history.
    #[arg(long)]
    server_token: Option<String>,
}

#[derive(Deserialize)]
struct QuestionFile {
    #[serde(default)]
    question: Vec<Question>,
}

#[derive(Deserialize)]
struct Question {
    text: String,
    #[serde(default)]
    expect: Vec<String>,
}

/// How many of the expected notes are among the notes read, and how many
/// were expected. Paths compare as vault paths, so case and a leading
/// separator do not matter.
fn recall(expect: &[String], read: &[String]) -> (usize, usize) {
    let read: Vec<VaultPath> = read.iter().map(VaultPath::new).collect();
    let found = expect
        .iter()
        .map(VaultPath::new)
        .filter(|e| read.iter().any(|r| r.is_like(e)))
        .count();
    (found, expect.len())
}

/// `true` when every `[n]` of the answer is the number of a source the agent
/// was shown. An answer without citations is valid: there is nothing to check.
fn citations_valid(answer: &str, source_numbers: &[usize]) -> bool {
    citations::scan(answer)
        .iter()
        .all(|c| source_numbers.contains(&c.index))
}

#[derive(Serialize, Default)]
struct Row {
    question: String,
    config: String,
    expect: Vec<String>,
    notes_read: Vec<String>,
    recall_found: usize,
    recall_expected: usize,
    answer: Option<String>,
    /// `None` when the configuration has no agent to check.
    citations_valid: Option<bool>,
    tokens_in: Option<u64>,
    tokens_cached_in: Option<u64>,
    tokens_out: Option<u64>,
    /// Cited note and the number of text search variants that found it, or
    /// the string `n/a`. The embedding list is not counted here.
    matched_by: Vec<(String, String)>,
    /// Cited note and whether an embedding list also found it (`agent-embeddings`).
    matched_by_embedding: Vec<(String, bool)>,
    /// `local` only: `sanitized` or `per-word`.
    local_mode: Option<String>,
    error: Option<String>,
}

/// Every passage shown plus every note a `read` or `journal` call served.
fn notes_read(outcome: &AgentOutcome) -> Vec<String> {
    dedup(
        outcome
            .sources
            .iter()
            .map(|s| s.path.to_string())
            .chain(outcome.reads.iter().map(|p| p.to_string())),
    )
}

fn dedup(paths: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    paths
        .into_iter()
        .filter(|p| seen.insert(VaultPath::new(p).to_string()))
        .collect()
}

async fn open_vault(path: &Path) -> Result<NoteVault> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let root = SystemPath::try_absolute(&abs)?;
    // The index goes to the temp dir, so the owner's vault stays untouched.
    let key: u64 = abs
        .to_string_lossy()
        .bytes()
        .fold(1469598103934665603, |h, b| {
            (h ^ b as u64).wrapping_mul(1099511628211)
        });
    let index =
        SystemPath::try_absolute(std::env::temp_dir().join(format!("kimun-eval-{key:x}.sqlite")))?;
    let index = IndexFile::at(index);
    // Start from no index, so edited and deleted notes are reflected.
    let _ = index.remove();
    let vault = NoteVault::new(VaultConfig::new(root).with_index(index)).await?;
    vault.validate_and_init().await?;
    Ok(vault)
}

/// Loads the section vectors of the model named by `embedding_model_path` in
/// `llm.toml` and hands them to the agent's search. The cache sits in the temp
/// dir beside the index, so the vault and the app directory stay untouched.
#[cfg(feature = "embeddings")]
async fn load_embeddings(vault: &NoteVault, vault_arg: &Path) -> Result<()> {
    use kimun_core::embeddings::SectionVectors;
    let model = kimun_notes::agent::config::load_embedding_model_path()
        .map_err(|e| anyhow!("cannot read llm.toml: {e}"))?
        .ok_or_else(|| anyhow!("set embedding_model_path in llm.toml to a Model2Vec folder"))?;
    let key: u64 = vault_arg
        .to_string_lossy()
        .bytes()
        .fold(1469598103934665603, |h, b| {
            (h ^ b as u64).wrapping_mul(1099511628211)
        });
    let cache = SystemPath::try_absolute(
        std::env::temp_dir().join(format!("kimun-eval-{key:x}.embeddings")),
    )?;
    let vectors = SectionVectors::load_or_build(&cache, &model, vault).await?;
    eprintln!(
        "embeddings: {} sections, {} encoded this run",
        vectors.len(),
        vectors.encoded_count()
    );
    kimun_notes::agent::tools::set_embeddings(vectors);
    Ok(())
}

/// Content words tried one by one when the sanitized question finds nothing.
const MAX_WORDS: usize = 10;

async fn run_local(vault: &NoteVault, q: &Question) -> Row {
    let mut row = Row::default();
    let Some(sanitized) = first_search_query(&q.text) else {
        row.local_mode = Some("sanitized".to_string());
        return row;
    };
    match vault.search_notes(&sanitized).await {
        Ok(hits) if !hits.is_empty() => {
            row.local_mode = Some("sanitized".to_string());
            row.notes_read = hits
                .into_iter()
                .take(LOCAL_TOP)
                .map(|(e, _)| e.path.to_string())
                .collect();
            return row;
        }
        Ok(_) => {}
        Err(e) => {
            row.error = Some(e.to_string());
            return row;
        }
    }
    row.local_mode = Some("per-word".to_string());
    let words: Vec<String> = sanitized
        .split_whitespace()
        .take(MAX_WORDS)
        .map(str::to_string)
        .collect();
    match vault.search_fused(&words, LOCAL_TOP).await {
        Ok(found) => {
            row.notes_read = found
                .hits
                .into_iter()
                .map(|h| h.entry.path.to_string())
                .collect();
        }
        Err(e) => row.error = Some(e.to_string()),
    }
    row
}

async fn run_server(vault: &NoteVault, client: &RagClient, q: &Question) -> Row {
    let mut row = Row::default();
    let context = build(vault, CHECK_LIMIT)
        .await
        .map(|c| server_request::vault_context(&c));
    let options = AnswerOptions {
        context: context.as_ref(),
        ..AnswerOptions::default()
    };
    match client.ask_with_context(&q.text, &[], None, options).await {
        Ok(r) => {
            row.notes_read = dedup(r.sources.iter().map(|s| s.path.clone()));
            let numbers: Vec<usize> = r
                .sources
                .iter()
                .enumerate()
                .map(|(i, s)| if s.ordinal == 0 { i + 1 } else { s.ordinal })
                .collect();
            row.citations_valid = Some(citations_valid(&r.answer, &numbers));
            row.answer = Some(r.answer);
        }
        Err(e) => row.error = Some(e.to_string()),
    }
    row
}

async fn run_agent(vault: &NoteVault, llm: &ChatClient, model: &str, q: &Question) -> Row {
    let mut row = Row::default();
    let context = agent_context(vault, CHECK_LIMIT).await;
    let input = AskInput {
        question: &q.text,
        history: &[],
        today: chrono::Local::now().date_naive(),
        model,
        vault_context: context.as_ref(),
        allow_actions: false,
        lint: None,
        ingest: None,
        // The run must not write cards into the vault under test.
        write_cards: Some(false),
    };
    let outcome = match run(vault, llm, input, &|_| {}).await {
        Ok(o) => o,
        Err(e) => {
            row.error = Some(e.to_string());
            return row;
        }
    };
    // Read = every passage shown (sources) plus every `read` call target.
    row.notes_read = notes_read(&outcome);
    let numbers: Vec<usize> = outcome.sources.iter().map(|s| s.n).collect();
    row.citations_valid = Some(citations_valid(&outcome.text, &numbers));
    row.tokens_in = Some(outcome.usage.input);
    row.tokens_cached_in = Some(outcome.usage.cached_input);
    row.tokens_out = Some(outcome.usage.output);

    // matched_by: rebuilt by searching again with the agent's own variants.
    let cited: BTreeSet<usize> = citations::scan(&outcome.text)
        .iter()
        .map(|c| c.index)
        .collect();
    let cited_paths = dedup(
        outcome
            .sources
            .iter()
            .filter(|s| cited.contains(&s.n))
            .map(|s| s.path.to_string()),
    );
    // Each search is already 1 to `MAX_QUERIES` queries: the agent's
    // argument reader refuses more.
    let variants = &outcome.searches;
    for path in cited_paths {
        let target = VaultPath::new(&path);
        let mut best: Option<usize> = None;
        let mut by_embedding = false;
        for v in variants {
            if let Ok(found) = fused_search(vault, v, FUSED_LIMIT).await
                && let Some(h) = found.hits.iter().find(|h| h.entry.path.is_like(&target))
            {
                let text = h.matched_by.iter().filter(|i| **i < v.len()).count();
                by_embedding |= h.matched_by.iter().any(|i| *i >= v.len());
                best = Some(best.unwrap_or(0).max(text));
            }
        }
        let value = match (variants.is_empty(), best) {
            (true, _) => "n/a".to_string(),
            (false, Some(n)) => n.to_string(),
            (false, None) => "0".to_string(),
        };
        row.matched_by_embedding.push((path.clone(), by_embedding));
        row.matched_by.push((path, value));
    }
    row.answer = Some(outcome.text);
    row
}

fn print_table(rows: &[Row]) {
    println!(
        "{:>3}  {:<16} {:>9} {:>7} {:>6} {:>9} {:>9} {:>9}  question",
        "#", "config", "mode", "recall", "read", "citations", "tok_in", "tok_out"
    );
    for (i, r) in rows.iter().enumerate() {
        let opt = |v: Option<u64>| v.map_or("-".to_string(), |v| v.to_string());
        let cit = r
            .citations_valid
            .map_or("-", |v| if v { "valid" } else { "INVALID" });
        let q: String = r.question.chars().take(50).collect();
        println!(
            "{:>3}  {:<16} {:>9} {:>7} {:>6} {:>9} {:>9} {:>9}  {}{}",
            i + 1,
            r.config,
            r.local_mode.as_deref().unwrap_or("-"),
            format!("{}/{}", r.recall_found, r.recall_expected),
            r.notes_read.len(),
            cit,
            opt(r.tokens_in),
            opt(r.tokens_out),
            q,
            r.error
                .as_ref()
                .map_or(String::new(), |e| format!("  [error: {e}]")),
        );
    }
    let (f, e) = rows.iter().fold((0, 0), |(f, e), r| {
        (f + r.recall_found, e + r.recall_expected)
    });
    println!("total recall: {f}/{e}");
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    #[cfg(not(feature = "embeddings"))]
    if args.config == Config::AgentEmbeddings {
        bail!("agent-embeddings needs a build with --features embeddings");
    }
    let text = std::fs::read_to_string(&args.questions)
        .with_context(|| "cannot read the questions file")?;
    let questions: QuestionFile = toml::from_str(&text).context("invalid questions file")?;
    if questions.question.is_empty() {
        bail!("the questions file has no [[question]] entries");
    }
    let vault = open_vault(&args.vault).await?;
    #[cfg(feature = "embeddings")]
    if args.config == Config::AgentEmbeddings {
        load_embeddings(&vault, &args.vault).await?;
    }

    let agent = if matches!(args.config, Config::Agent | Config::AgentEmbeddings) {
        let settings = load_llm_settings()
            .map_err(|e| anyhow!("cannot load LLM settings: {e}"))?
            .ok_or_else(|| {
                anyhow!("no LLM settings: configure llm.toml or the provider key variable")
            })?;
        Some((ChatClient::new(&settings), settings.model))
    } else {
        None
    };
    let server = if args.config == Config::Server {
        let url = args
            .server_url
            .clone()
            .ok_or_else(|| anyhow!("--config server needs --server-url"))?;
        let id = vault.vault_id().await?.to_string();
        let token = args
            .server_token
            .clone()
            .or_else(|| std::env::var("KIMUN_SERVER_TOKEN").ok());
        Some(RagClient::new(url, token, id))
    } else {
        None
    };

    let mut rows = Vec::new();
    for q in &questions.question {
        let mut row = match (&agent, &server, args.config) {
            (Some((llm, model)), _, _) => run_agent(&vault, llm, model, q).await,
            (_, Some(client), _) => run_server(&vault, client, q).await,
            _ => run_local(&vault, q).await,
        };
        let (found, expected) = recall(&q.expect, &row.notes_read);
        row.question = q.text.clone();
        row.config = args.config.label().to_string();
        row.expect = q.expect.clone();
        row.recall_found = found;
        row.recall_expected = expected;
        rows.push(row);
    }
    print_table(&rows);
    if let Some(out) = &args.out {
        std::fs::write(out, serde_json::to_string_pretty(&rows)?)
            .context("cannot write the --out file")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn recall_counts_expected_notes_read() {
        let expect = s(&["projects/pipeline/backpressure.md", "journal/2026-01-01.md"]);
        let read = s(&["/Projects/Pipeline/Backpressure.md", "other.md"]);
        assert_eq!(recall(&expect, &read), (1, 2));
        assert_eq!(recall(&expect, &[]), (0, 2));
        assert_eq!(recall(&[], &read), (0, 0));
    }

    #[test]
    fn citation_validity_needs_every_marker_shown() {
        assert!(citations_valid("A [1] and B [2].", &[1, 2, 3]));
        assert!(!citations_valid("A [1] and B [4].", &[1, 2, 3]));
        assert!(citations_valid("no markers, a [[wikilink]]", &[]));
    }

    #[test]
    fn eval_uses_outcome_reads() {
        let outcome = AgentOutcome {
            text: String::new(),
            sources: Vec::new(),
            trail: s(&["Reading not/a/path.md"]),
            searches: vec![s(&["a b", "c"])],
            reads: vec![VaultPath::new("x/y.md"), VaultPath::new("x/z.md")],
            proposals: Vec::new(),
            proposals_dropped: 0,
            usage: Default::default(),
        };
        assert_eq!(notes_read(&outcome), s(&["x/y.md", "x/z.md"]));
    }
}
