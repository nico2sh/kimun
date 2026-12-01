//! Wire types mirroring the RAG server's JSON. Defined here (not shared with the
//! server crate) so the client stays independent of the server build.

use serde::{Deserialize, Serialize};

/// Body of `POST /api/index/docs`.
#[derive(Debug, Serialize)]
pub struct IndexDocsRequest {
    pub vault_id: String,
    pub docs: Vec<WireDoc>,
}

/// A note pushed to the server: its path, content hash, and heading sections.
#[derive(Debug, Clone, Serialize)]
pub struct WireDoc {
    pub path: String,
    pub hash: String,
    pub sections: Vec<WireSection>,
    /// Date-typed frontmatter properties, one per property.
    pub dates: Vec<WireDate>,
    /// The note's labels (inline `#hashtags` and frontmatter `tags`).
    pub tags: Vec<String>,
    /// As-written targets of the note's links to other notes.
    pub links: Vec<String>,
}

/// A date a note carries: the lowercased property key and its day as
/// `YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WireDate {
    pub source: String,
    pub day: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WireSection {
    pub title: String,
    pub text: String,
}

/// Body of `POST /api/index/delete`.
#[derive(Debug, Serialize)]
pub struct DeleteRequest {
    pub vault_id: String,
    pub paths: Vec<String>,
}

/// Body of `PUT /api/collections/{vault_id}/label`.
#[derive(Debug, Serialize)]
pub struct LabelRequest {
    pub label: String,
}

/// One prior Q&A pair sent as conversation history on `/api/answer`.
#[derive(Debug, Clone, Serialize)]
pub struct HistoryTurn {
    pub question: String,
    pub answer: String,
}

/// Body of `POST /api/embeddings` and `POST /api/answer`.
#[derive(Debug, Serialize)]
pub struct QueryRequest {
    pub vault_id: String,
    pub query: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_size: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<HistoryTurn>,
    /// The client's local date as `YYYY-MM-DD`; sent on `/api/answer` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today: Option<String>,
    /// Search filters; sent on `/api/embeddings` only, and only when set, so
    /// an unfiltered request is byte-identical to one from an older client.
    #[serde(flatten)]
    pub filter: SearchFilter,
    /// The wiki facts of the vault. Only `/api/answer` sends them, and only
    /// for a wiki. A request without them is byte-identical to one from an
    /// older client.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vault_context: Option<VaultContext>,
    /// Asks the server to let the model propose note actions. Sent only when
    /// true, so a request without it is byte-identical to one from an older
    /// client.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub allow_actions: bool,
    /// The capped result of a lint run. Sent only for a lint turn, so a
    /// request without it is byte-identical to one from an older client.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lint: Option<LintReport>,
    /// The note the user ingests. Sent only for an ingest turn, so a request
    /// without it is byte-identical to one from an older client.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ingest: Option<IngestSource>,
}

/// The note that the user ingests (field `ingest` of `POST /api/answer`). The
/// field names must match `server/src/ingest.rs`; the shared fixture
/// `server/src/ingest_fixture.json` pins both sides.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct IngestSource {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub text: String,
    /// True when the text is not the whole note.
    #[serde(default)]
    pub truncated: bool,
}

/// One finding of `wiki check`, as the server reads it (field `lint` of
/// `POST /api/answer`). The field names must match `server/src/lint.rs`; the
/// shared fixture `server/src/lint_fixture.json` pins both sides.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct LintFinding {
    pub rule: String,
    pub severity: String,
    pub path: String,
    pub message: String,
}

/// The capped result of one `wiki check` run.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct LintReport {
    #[serde(default)]
    pub notes_checked: usize,
    #[serde(default)]
    pub counts: Vec<RuleCount>,
    #[serde(default)]
    pub findings: Vec<LintFinding>,
    /// The findings that the report does not list.
    #[serde(default)]
    pub left_out: usize,
}

/// The wiki facts that go with one Ask question (field `vault_context` of
/// `POST /api/answer`). The server reads them as its own `VaultContext`, so the
/// field names here must match the server type.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct VaultContext {
    pub declaration: Declaration,
    /// The text of the schema note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// The result of `wiki check`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<CheckSummary>,
    /// The wiki pages as the app lists them. The server's `wiki_catalogue`
    /// tool reads them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catalogue: Option<ContextCatalogue>,
}

/// The wiki pages of one question. The field names match the server type.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ContextCatalogue {
    pub entries: Vec<ContextEntry>,
    pub groups: Vec<ContextGroup>,
    /// How many pages the wiki has, as core counted them.
    pub total: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ContextEntry {
    pub path: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub group: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ContextGroup {
    pub folder: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub pages: usize,
    pub sample_titles: Vec<String>,
}

/// The five values of the wiki declaration.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Declaration {
    pub sources: String,
    pub wiki: String,
    pub log: String,
    pub schema: String,
    pub required_properties: Vec<String>,
}

/// The count for each rule and the first findings.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct CheckSummary {
    pub counts: Vec<RuleCount>,
    pub findings: Vec<Finding>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RuleCount {
    pub rule: String,
    pub count: usize,
}

/// One finding. It has no message text, because a message can quote a note.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Finding {
    pub rule: String,
    /// `problem` or `info`.
    pub severity: String,
    pub path: String,
}

/// Narrows a search to notes with a date in a range, in a folder, or with all
/// the given tags. Every part is optional; an empty filter changes nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SearchFilter {
    /// First day of the range. The server needs it together with `date_to`.
    #[serde(skip_serializing_if = "Option::is_none", with = "opt_day")]
    pub date_from: Option<chrono::NaiveDate>,
    /// Last day of the range, inclusive.
    #[serde(skip_serializing_if = "Option::is_none", with = "opt_day")]
    pub date_to: Option<chrono::NaiveDate>,
    /// Which date property the range applies to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date_key: Option<String>,
    /// Only notes under this folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Only notes carrying all of these tags.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl SearchFilter {
    /// True when no part is set.
    pub fn is_empty(&self) -> bool {
        self.date_from.is_none()
            && self.date_to.is_none()
            && self.date_key.is_none()
            && self.folder.is_none()
            && self.tags.is_empty()
    }
}

/// Serializes an optional day as `YYYY-MM-DD`.
mod opt_day {
    use serde::Serializer;

    pub fn serialize<S: Serializer>(
        day: &Option<chrono::NaiveDate>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match day {
            Some(d) => s.serialize_str(&d.format("%Y-%m-%d").to_string()),
            None => s.serialize_none(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct EmbeddingsResponse {
    pub chunks: Vec<ChunkResult>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChunkResult {
    pub path: String,
    pub title: String,
    pub date: Option<String>,
    pub content: String,
    pub hash: String,
    pub similarity_score: f64,
    /// The 1-based ordinal the server assigned this chunk: the `[n]` citation
    /// number for an answer's source, or the rank position for a search hit.
    /// The pairing contract — a consumer keys citations off this, never off vec
    /// position. `0` means the field was absent (an older server that predates
    /// it); the TUI normalizes 0 to the 1-based position at conversion.
    #[serde(default)]
    pub ordinal: usize,
}

/// `GET /health` capability probe.
#[derive(Debug, Clone, Deserialize)]
pub struct Health {
    pub status: String,
    #[serde(default)]
    pub reranker: bool,
    /// The configured embedder provider, or `None` on an *unconfigured* server
    /// (no embedder → no indexing, no search). Optional for the same
    /// reason as `llm_provider`: the server sends an explicit `null`.
    #[serde(default)]
    pub embedder: Option<String>,
    /// The configured LLM provider, or `None` on a semantic-only server (no LLM
    /// → search works, question-answering does not). Must be optional: the
    /// server sends an explicit `null` here, which a plain `String` field —
    /// even with `#[serde(default)]` — fails to deserialize, marking a healthy
    /// semantic-only server as offline.
    #[serde(default)]
    pub llm_provider: Option<String>,
    #[serde(default)]
    pub auth_required: bool,
    /// The server's own version. `None` means a server that predates version
    /// reporting — necessarily outdated.
    #[serde(default)]
    pub version: Option<String>,
    /// A newer stable server release, when the server's own update check found
    /// one; `None` otherwise (and on servers too old to report it).
    #[serde(default)]
    pub latest_version: Option<String>,
    /// Whether the server accepts search filters. Absent on older servers.
    #[serde(default)]
    pub search_filters: bool,
}

/// Response to any job-creating endpoint.
#[derive(Debug, Deserialize)]
pub struct JobAccepted {
    pub job_id: String,
}

/// `GET /api/job/{id}`.
#[derive(Debug, Deserialize)]
pub struct JobStatus {
    pub status: String,
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
}

/// The `result` payload of a completed answer job.
///
/// The proposals are read one by one: an element this client cannot parse (a
/// kind from a newer server, or a broken one) is counted in
/// `proposals_dropped` instead of failing the whole answer.
#[derive(Debug, Deserialize)]
#[serde(from = "AnswerResultWire")]
pub struct AnswerResult {
    pub answer: String,
    pub sources: Vec<ChunkResult>,
    /// What the assistant did, step by step. Absent from older servers.
    pub trail: Vec<String>,
    /// Note actions the model proposes. Absent from older servers.
    pub proposals: Vec<ProposedAction>,
    /// How many proposals were dropped: by the server, plus each one this
    /// client could not parse. Absent from older servers.
    pub proposals_dropped: usize,
}

/// [`AnswerResult`] as the server sends it, with the proposals still raw.
#[derive(Deserialize)]
struct AnswerResultWire {
    answer: String,
    sources: Vec<ChunkResult>,
    #[serde(default)]
    trail: Vec<String>,
    #[serde(default)]
    proposals: serde_json::Value,
    #[serde(default)]
    proposals_dropped: usize,
}

impl From<AnswerResultWire> for AnswerResult {
    fn from(w: AnswerResultWire) -> Self {
        let raw = match w.proposals {
            serde_json::Value::Null => Vec::new(),
            serde_json::Value::Array(items) => items,
            other => vec![other],
        };
        let total = raw.len();
        let proposals: Vec<ProposedAction> = raw
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect();
        AnswerResult {
            answer: w.answer,
            sources: w.sources,
            trail: w.trail,
            proposals_dropped: w.proposals_dropped + (total - proposals.len()),
            proposals,
        }
    }
}

/// One note action the server proposes. Mirrors the server `Proposal`: the
/// same `kind` tag and field names.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProposedAction {
    CreateNote {
        path: String,
        text: String,
    },
    AppendNote {
        path: String,
        text: String,
    },
    RenameNote {
        from: String,
        to: String,
    },
    SetProperty {
        path: String,
        key: String,
        value: String,
    },
    RemoveProperty {
        path: String,
        key: String,
    },
    ReviseNote {
        path: String,
        old: String,
        new: String,
    },
    StampSources,
    AddToList {
        path: String,
        key: String,
        item: String,
    },
    Regroup {
        folders: Vec<RegroupFolderWire>,
        #[serde(default)]
        parent: Option<RegroupParentWire>,
    },
}

/// One folder of a regroup proposal: its summary and the pages that move in.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct RegroupFolderWire {
    pub folder: String,
    pub summary: String,
    pub pages: Vec<String>,
}

/// The old group page of a split.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct RegroupParentWire {
    pub group_page: String,
    pub summary: String,
}

/// One event of a streamed answer (`POST /api/answer/stream`). A stream is any
/// number of `Step`s, then exactly one `Answer` or `Error`.
#[derive(Debug)]
pub enum AnswerEvent {
    /// One trail step, as the assistant takes it.
    Step(String),
    /// The finished answer; always the last event of a successful stream.
    Answer(AnswerResult),
    /// The answer failed (the server's message, or a broken stream); last.
    Error(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_request_omits_empty_history() {
        let req = QueryRequest {
            vault_id: "v".into(),
            query: "q".into(),
            context_size: None,
            history: vec![],
            today: None,
            filter: SearchFilter::default(),
            vault_context: None,
            allow_actions: false,
            lint: None,
            ingest: None,
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(
            !json.contains("history"),
            "empty history must not hit the wire: {json}"
        );
    }

    #[test]
    fn query_request_serializes_history_pairs() {
        let req = QueryRequest {
            vault_id: "v".into(),
            query: "q".into(),
            context_size: None,
            history: vec![HistoryTurn {
                question: "q1".into(),
                answer: "a1".into(),
            }],
            today: Some("2026-11-25".into()),
            filter: SearchFilter::default(),
            vault_context: None,
            allow_actions: false,
            lint: None,
            ingest: None,
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains(r#""history":[{"question":"q1","answer":"a1"}]"#));
        assert!(json.contains(r#""today":"2026-11-25""#));
    }

    #[test]
    fn query_request_omits_absent_today() {
        let req = QueryRequest {
            vault_id: "v".into(),
            query: "q".into(),
            context_size: None,
            history: vec![],
            today: None,
            filter: SearchFilter::default(),
            vault_context: None,
            allow_actions: false,
            lint: None,
            ingest: None,
        };
        assert!(!serde_json::to_string(&req).unwrap().contains("today"));
    }

    #[test]
    fn answer_result_parses_with_and_without_trail() {
        let with: AnswerResult =
            serde_json::from_str(r#"{"answer":"a","sources":[],"trail":["Searched"]}"#).unwrap();
        assert_eq!(with.trail, vec!["Searched".to_string()]);
        let without: AnswerResult = serde_json::from_str(r#"{"answer":"a","sources":[]}"#).unwrap();
        assert!(without.trail.is_empty());
    }

    #[test]
    fn answer_result_parses_without_a_proposals_field() {
        let r: AnswerResult = serde_json::from_str(r#"{"answer":"a","sources":[]}"#).unwrap();
        assert!(r.proposals.is_empty());
        assert_eq!(r.proposals_dropped, 0);
        let r: AnswerResult = serde_json::from_str(
            r#"{"answer":"a","sources":[],"proposals":[{"kind":"rename_note","from":"a","to":"b"}],"proposals_dropped":2}"#,
        )
        .unwrap();
        assert_eq!(
            r.proposals,
            vec![ProposedAction::RenameNote {
                from: "a".into(),
                to: "b".into()
            }]
        );
        assert_eq!(r.proposals_dropped, 2);
    }

    #[test]
    fn answer_result_keeps_the_answer_when_a_proposal_is_unknown_or_malformed() {
        // A newer server can send a kind this client does not know, and a
        // broken element must not cost the answer either: each one that
        // does not parse is counted as dropped.
        let r: AnswerResult = serde_json::from_str(
            r#"{"answer":"a","sources":[],"proposals":[
                {"kind":"revise_page","path":"x","text":"y"},
                {"kind":"create_note","path":"p"},
                {"kind":"create_note","path":"n","text":"t"}
            ],"proposals_dropped":1}"#,
        )
        .unwrap();
        assert_eq!(r.answer, "a");
        assert_eq!(
            r.proposals,
            vec![ProposedAction::CreateNote {
                path: "n".into(),
                text: "t".into()
            }]
        );
        assert_eq!(r.proposals_dropped, 3);
    }

    #[test]
    fn answer_result_keeps_the_answer_when_proposals_is_not_a_list() {
        let r: AnswerResult =
            serde_json::from_str(r#"{"answer":"a","sources":[],"proposals":{"kind":"x"}}"#)
                .unwrap();
        assert_eq!(r.answer, "a");
        assert!(r.proposals.is_empty());
        assert_eq!(r.proposals_dropped, 1);
        let r: AnswerResult =
            serde_json::from_str(r#"{"answer":"a","sources":[],"proposals":null}"#).unwrap();
        assert!(r.proposals.is_empty());
        assert_eq!(r.proposals_dropped, 0);
    }

    /// The server's wire form of every proposal kind. The server test
    /// `the_shared_fixture_holds_every_kind_in_the_wire_form`
    /// (server/src/proposal.rs) checks that the server writes exactly this, so
    /// a field renamed on one side only fails one of the two tests.
    const PROPOSAL_FIXTURE: &str = include_str!("../../../server/src/proposal_fixture.json");

    /// The lint report in the wire form. The server test
    /// `the_shared_fixture_parses_and_keeps_every_field` (server/src/lint.rs)
    /// reads the same file, so a field renamed on one side only fails a test.
    const LINT_FIXTURE: &str = include_str!("../../../server/src/lint_fixture.json");

    #[test]
    fn the_lint_fixture_parses_on_both_sides() {
        let report: LintReport = serde_json::from_str(LINT_FIXTURE).unwrap();
        assert_eq!(report.notes_checked, 12);
        assert_eq!(report.counts.len(), 2);
        assert_eq!(report.findings.len(), 2);
        assert_eq!(report.findings[0].message, "no page links to this page");
        assert_eq!(report.left_out, 3);
        let fixture: serde_json::Value = serde_json::from_str(LINT_FIXTURE).unwrap();
        assert_eq!(serde_json::to_value(&report).unwrap(), fixture);
    }

    /// The ingest source in the wire form. The server test
    /// `the_shared_fixture_parses_and_keeps_every_field` (server/src/ingest.rs) reads
    /// the same file, so a field renamed on one side only fails a test.
    const INGEST_FIXTURE: &str = include_str!("../../../server/src/ingest_fixture.json");

    #[test]
    fn the_ingest_fixture_parses_on_both_sides() {
        let source: IngestSource = serde_json::from_str(INGEST_FIXTURE).unwrap();
        assert_eq!(source.title, "Bees and wasps");
        assert_eq!(source.path, "/sources/bees.md");
        assert!(source.text.starts_with("Bees pollinate."));
        assert!(source.truncated);
        let fixture: serde_json::Value = serde_json::from_str(INGEST_FIXTURE).unwrap();
        assert_eq!(serde_json::to_value(&source).unwrap(), fixture);
    }

    #[test]
    fn query_request_omits_ingest_when_none() {
        let json = serde_json::to_string(&bare_request()).unwrap();
        assert!(!json.contains("ingest"), "{json}");
    }

    #[test]
    fn query_request_carries_ingest_when_set() {
        let mut req = bare_request();
        req.ingest = Some(IngestSource {
            title: "T".into(),
            path: "/sources/t.md".into(),
            text: "body".into(),
            truncated: true,
        });
        let json: serde_json::Value = serde_json::to_value(&req).unwrap();
        assert_eq!(json["ingest"]["title"], "T");
        assert_eq!(json["ingest"]["text"], "body");
        assert_eq!(json["ingest"]["truncated"], true);
    }

    #[test]
    fn the_shared_proposal_fixture_parses_the_revise_and_stamp_kinds() {
        let r: AnswerResult = serde_json::from_str(&format!(
            r#"{{"answer":"a","sources":[],"proposals":{PROPOSAL_FIXTURE}}}"#
        ))
        .unwrap();
        assert_eq!(
            &r.proposals[5..7],
            &[
                ProposedAction::ReviseNote {
                    path: "notes/idea.md".into(),
                    old: "First line".into(),
                    new: "Second line".into(),
                },
                ProposedAction::StampSources,
            ]
        );
    }

    fn bare_request() -> QueryRequest {
        QueryRequest {
            vault_id: "v".into(),
            query: "q".into(),
            context_size: None,
            history: vec![],
            today: None,
            filter: SearchFilter::default(),
            vault_context: None,
            allow_actions: false,
            lint: None,
            ingest: None,
        }
    }

    #[test]
    fn query_request_omits_lint_when_none() {
        let json = serde_json::to_string(&bare_request()).unwrap();
        assert!(!json.contains("lint"), "{json}");
    }

    #[test]
    fn query_request_carries_lint_when_set() {
        let mut req = bare_request();
        req.lint = Some(LintReport {
            notes_checked: 3,
            left_out: 1,
            ..Default::default()
        });
        let json: serde_json::Value = serde_json::to_value(&req).unwrap();
        assert_eq!(json["lint"]["notes_checked"], 3);
        assert_eq!(json["lint"]["left_out"], 1);
    }

    #[test]
    fn the_shared_fixture_parses_every_kind() {
        let r: AnswerResult = serde_json::from_str(&format!(
            r#"{{"answer":"a","sources":[],"proposals":{PROPOSAL_FIXTURE}}}"#
        ))
        .unwrap();
        assert_eq!(r.proposals_dropped, 0, "every kind of the fixture parses");
        assert_eq!(r.proposals.len(), 9);
        assert_eq!(
            r.proposals[..5],
            [
                ProposedAction::CreateNote {
                    path: "notes/idea.md".into(),
                    text: "First line".into(),
                },
                ProposedAction::AppendNote {
                    path: "notes/log.md".into(),
                    text: "More text".into(),
                },
                ProposedAction::RenameNote {
                    from: "notes/old.md".into(),
                    to: "notes/new.md".into(),
                },
                ProposedAction::SetProperty {
                    path: "notes/idea.md".into(),
                    key: "status".into(),
                    value: "draft".into(),
                },
                ProposedAction::RemoveProperty {
                    path: "notes/idea.md".into(),
                    key: "status".into(),
                },
            ]
        );
        assert_eq!(
            r.proposals[7],
            ProposedAction::AddToList {
                path: "notes/idea.md".into(),
                key: "sources".into(),
                item: "[[source]]".into(),
            }
        );
        assert_eq!(
            r.proposals[8],
            ProposedAction::Regroup {
                folders: vec![RegroupFolderWire {
                    folder: "wiki/bee-biology".into(),
                    summary: "Bee biology".into(),
                    pages: vec!["wiki/drones.md".into(), "wiki/queens.md".into()],
                }],
                parent: Some(RegroupParentWire {
                    group_page: "/wiki/bees/bees".into(),
                    summary: "All about bees".into(),
                }),
            }
        );
    }

    #[test]
    fn query_request_omits_allow_actions_when_false() {
        let mut req = QueryRequest {
            vault_id: "v".into(),
            query: "q".into(),
            context_size: None,
            history: vec![],
            today: None,
            filter: SearchFilter::default(),
            vault_context: None,
            allow_actions: false,
            lint: None,
            ingest: None,
        };
        assert!(
            !serde_json::to_string(&req)
                .unwrap()
                .contains("allow_actions")
        );
        req.allow_actions = true;
        assert!(
            serde_json::to_string(&req)
                .unwrap()
                .contains(r#""allow_actions":true"#)
        );
    }

    #[test]
    fn health_parses_semantic_only_null_llm_provider() {
        // A semantic-only server sends `llm_provider: null`. The probe must still
        // parse (server reachable → online), so search stays available even with
        // no LLM configured.
        let json = r#"{"status":"ok","reranker":true,"llm_provider":null,"auth_required":false}"#;
        let health: Health = serde_json::from_str(json).expect("must parse null llm_provider");
        assert_eq!(health.status, "ok");
        assert!(health.llm_provider.is_none());
    }

    #[test]
    fn health_parses_configured_llm_provider() {
        let json =
            r#"{"status":"ok","reranker":false,"llm_provider":"gemini","auth_required":true}"#;
        let health: Health = serde_json::from_str(json).unwrap();
        assert_eq!(health.llm_provider.as_deref(), Some("gemini"));
        assert!(health.auth_required);
    }

    #[test]
    fn health_parses_unconfigured_null_embedder() {
        // An unconfigured server (no embedder) sends embedder: null.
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
        let json =
            r#"{"status":"ok","reranker":true,"llm_provider":"gemini","auth_required":false}"#;
        let health: Health = serde_json::from_str(json).unwrap();
        assert!(health.embedder.is_none());
    }

    #[test]
    fn chunk_result_parses_the_ordinal_when_present() {
        let json = r#"{"path":"a.md","title":"t","date":null,"content":"c","hash":"h","similarity_score":0.9,"ordinal":3}"#;
        let c: ChunkResult = serde_json::from_str(json).unwrap();
        assert_eq!(c.ordinal, 3);
    }

    #[test]
    fn chunk_result_defaults_ordinal_to_zero_when_absent() {
        // An older server omits `ordinal`; parsing must still succeed and leave
        // 0 (the "absent" sentinel the TUI turns into a position fallback).
        let json = r#"{"path":"a.md","title":"t","date":null,"content":"c","hash":"h","similarity_score":0.9}"#;
        let c: ChunkResult = serde_json::from_str(json).unwrap();
        assert_eq!(c.ordinal, 0);
    }
}
