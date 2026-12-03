//! Who answers Ask: one rule, [`resolve`], for both apps. The in-app agent
//! answers when `llm.toml` sets one up. A broken `llm.toml` stops Ask with the
//! file's error, and the server is never asked then. With no `llm.toml`, a
//! server with a model answers. Otherwise nothing answers, and Ask needs an AI
//! provider ([`ASK_NEEDS_PROVIDER`]).
//!
//! Each app calls [`resolve`] when a vault opens and on every server status
//! change, so an edited `llm.toml` takes effect on the next status change.
//! Each of those reads `llm.toml` once ([`LlmFile::read`]), and builds the
//! server's client only when [`AskAvailability::wants_server_client`] says
//! so.
//!
//! The engine is built again on each status message, about every 10 seconds
//! while a server is set up, even when nothing changed. Reusing the engine
//! when the settings are unchanged is a known follow-up.

use std::sync::Arc;

use kimun_core::NoteVault;
use kimun_core::system::SystemPath;

use crate::agent::config::load_settings_at;
use crate::agent::llm::LlmSettings;
use crate::ask::engine::AskEngine;
use crate::rag::RagStatus;
use crate::server_client::RagClient;
use crate::settings::SharedSettings;

/// What `llm.toml` says about the in-app agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AgentState {
    /// There is no `llm.toml`: Ask goes to the server, as before.
    #[default]
    Missing,
    /// `llm.toml` sets up a model: the agent answers.
    Ready,
    /// `llm.toml` cannot be used. The text is the config error, which names
    /// the file; it is the reason Ask is unavailable.
    Broken(&'static str),
}

/// Why Ask is unavailable when nothing is set up: it needs an AI provider.
/// Both apps name their Preferences section "AI provider".
pub const ASK_NEEDS_PROVIDER: &str =
    "Ask needs an AI provider. Set one in Preferences, AI provider, or run kimun llm set.";
/// Why Ask is unavailable with no `llm.toml` and a reachable server that has
/// no model.
pub const ASK_SERVER_HAS_NO_LLM: &str =
    "Ask needs an LLM-configured server; this one is semantic-search only";

/// What [`resolve`] decided.
#[derive(Debug, Clone)]
pub struct AskAvailability {
    /// What answers questions now. `None` disables the composer; the thread
    /// stays readable. It is also `None` while a server that can answer has
    /// no client yet: `reason` is `None` then.
    pub engine: Option<AskEngine>,
    /// Why Ask is unavailable, or `None` when something can answer
    /// ([`ask_unavailable_message`]).
    pub reason: Option<&'static str>,
    /// What `llm.toml` said, for the rail's ASK entry
    /// (`crate::logic::rag_caps::Caps::with_agent`).
    pub agent: AgentState,
}

impl AskAvailability {
    /// Whether to build the server's client and [`resolve`] again with it:
    /// only when nothing answers yet, there is no `llm.toml`, and `status`
    /// says the server has a model. A ready agent or a broken file never
    /// asks the server.
    pub fn wants_server_client(&self, status: &RagStatus) -> bool {
        self.engine.is_none() && self.agent == AgentState::Missing && status.llm_available()
    }
}

/// One read of `llm.toml`: the agent's settings, `None` when there is no
/// file, or the file's error. Read it once per status and hand it to each
/// [`resolve`] of that status.
#[derive(Debug, Clone)]
pub struct LlmFile(Result<Option<LlmSettings>, String>);

impl LlmFile {
    /// Reads `llm.toml` at `llm_path`. `None` means there is no file.
    pub fn read(llm_path: Option<&SystemPath>) -> Self {
        Self(match llm_path {
            Some(path) => load_settings_at(path).map_err(|e| e.to_string()),
            None => Ok(None),
        })
    }
}

/// Who answers Ask, from one read of `llm.toml` (`llm`), the server's
/// `status`, and the server's client `server` (`None` when there is none).
///
/// If `llm.toml` loads, the agent answers. If it is broken, nothing answers
/// and the reason is the file's error. If it is missing, a server with a
/// model answers. Otherwise nothing answers, with [`ASK_NEEDS_PROVIDER`] (or
/// [`ASK_SERVER_HAS_NO_LLM`] for a reachable server without a model) as the
/// reason.
pub fn resolve(
    vault: &Arc<NoteVault>,
    status: &RagStatus,
    server: Option<&Arc<RagClient>>,
    llm: &LlmFile,
) -> AskAvailability {
    let (agent, engine) = match &llm.0 {
        Ok(Some(settings)) => (
            AgentState::Ready,
            Some(AskEngine::agent(vault.clone(), settings)),
        ),
        Ok(None) => (
            AgentState::Missing,
            server
                .filter(|_| status.llm_available())
                .map(|client| AskEngine::Server(client.clone())),
        ),
        Err(e) => {
            let (why, new) = intern(e.clone());
            if new {
                log::warn!("Ask cannot use the in-app agent: {why}");
            }
            (AgentState::Broken(why), None)
        }
    };
    AskAvailability {
        engine,
        reason: ask_unavailable_message(*status, agent),
        agent,
    }
}

/// The flash for a route into ASK that nothing can serve, or `None` when the
/// in-app agent is ready or the server can answer questions. A broken
/// `llm.toml` gives its own error. With no `llm.toml`, the server wording is
/// kept only for a reachable server without a model; otherwise Ask needs an
/// AI provider.
pub fn ask_unavailable_message(status: RagStatus, agent: AgentState) -> Option<&'static str> {
    match agent {
        AgentState::Ready => None,
        AgentState::Broken(why) => Some(why),
        AgentState::Missing if status.llm_available() => None,
        AgentState::Missing if status.search_available() => Some(ASK_SERVER_HAS_NO_LLM),
        AgentState::Missing => Some(ASK_NEEDS_PROVIDER),
    }
}

/// The server's client for `status`: built from config when the server can
/// answer questions, else `None`. Async: it reads the vault id. The caller
/// asks [`AskAvailability::wants_server_client`] first, and hands the client
/// to [`resolve`].
pub async fn server_client(
    settings: &SharedSettings,
    vault: &NoteVault,
    status: RagStatus,
) -> Option<Arc<RagClient>> {
    if status.llm_available() {
        crate::rag::rag_client(settings, vault).await.map(Arc::new)
    } else {
        None
    }
}

/// `text` with a `'static` lifetime, for the unavailable reason that every
/// frontend passes around as `&'static str`, and whether it is new. Each
/// distinct text is leaked once: there are only as many as the config errors
/// a user makes in one run.
fn intern(text: String) -> (&'static str, bool) {
    static SEEN: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = seen.iter().find(|s| **s == text) {
        return (known, false);
    }
    let leaked: &'static str = Box::leak(text.into_boxed_str());
    seen.push(leaked);
    (leaked, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::rag_caps::Caps;

    /// Every status, with the caps it grants: `(status, semantic, ask)`.
    const TABLE: [(RagStatus, bool, bool); 8] = [
        (RagStatus::Disabled, false, false),
        (RagStatus::Offline, false, false),
        (RagStatus::Unauthorized, false, false),
        (RagStatus::NotConfigured, false, false),
        (
            RagStatus::Syncing {
                llm_available: false,
            },
            true,
            false,
        ),
        (
            RagStatus::Syncing {
                llm_available: true,
            },
            true,
            true,
        ),
        (
            RagStatus::Online {
                llm_available: false,
            },
            true,
            false,
        ),
        (
            RagStatus::Online {
                llm_available: true,
            },
            true,
            true,
        ),
    ];

    const ONLINE: RagStatus = RagStatus::Online {
        llm_available: true,
    };

    /// A valid `llm.toml` in `dir`: a local OpenAI-compatible model, which
    /// needs no key.
    fn valid_file(dir: &tempfile::TempDir) -> SystemPath {
        file(
            dir,
            "provider = \"openai\"\nmodel = \"test-model\"\nbase_url = \"http://localhost:0\"\n",
        )
    }

    /// A `llm.toml` in `dir` that cannot be used: an unknown provider.
    fn broken_file(dir: &tempfile::TempDir) -> SystemPath {
        file(dir, "provider = \"x\"\nmodel = \"m\"\n")
    }

    fn file(dir: &tempfile::TempDir, text: &str) -> SystemPath {
        let path = SystemPath::try_absolute(dir.path().join("llm.toml")).unwrap();
        std::fs::write(path.as_path(), text).unwrap();
        path
    }

    /// Where `llm.toml` would be in `dir`; nothing is there.
    fn no_file(dir: &tempfile::TempDir) -> SystemPath {
        SystemPath::try_absolute(dir.path().join("llm.toml")).unwrap()
    }

    fn server() -> Arc<RagClient> {
        Arc::new(RagClient::new("http://localhost:0", None, "vault"))
    }

    #[tokio::test]
    async fn missing_file_and_no_server_needs_a_provider() {
        let vault = crate::test_support::temp_vault("availability").await;
        let dir = tempfile::TempDir::new().unwrap();
        let path = no_file(&dir);
        for llm_path in [None, Some(&path)] {
            let got = resolve(&vault, &RagStatus::Disabled, None, &LlmFile::read(llm_path));
            assert!(got.engine.is_none());
            assert_eq!(got.reason, Some(ASK_NEEDS_PROVIDER));
            assert_eq!(got.agent, AgentState::Missing);
        }
    }

    #[tokio::test]
    async fn broken_file_blocks_the_server() {
        let vault = crate::test_support::temp_vault("availability").await;
        let dir = tempfile::TempDir::new().unwrap();
        let path = broken_file(&dir);
        let got = resolve(
            &vault,
            &ONLINE,
            Some(&server()),
            &LlmFile::read(Some(&path)),
        );
        assert!(got.engine.is_none(), "the server is never asked");
        let why = got.reason.expect("the file's error is the reason");
        assert!(why.contains("llm.toml"), "{why}");
        assert_eq!(got.agent, AgentState::Broken(why));
    }

    #[tokio::test]
    async fn valid_file_beats_the_server() {
        let vault = crate::test_support::temp_vault("availability").await;
        let dir = tempfile::TempDir::new().unwrap();
        let path = valid_file(&dir);
        let got = resolve(
            &vault,
            &ONLINE,
            Some(&server()),
            &LlmFile::read(Some(&path)),
        );
        let Some(AskEngine::Agent {
            model, vault: v, ..
        }) = got.engine
        else {
            panic!("the agent wins over the server");
        };
        assert_eq!(model, "test-model");
        assert!(Arc::ptr_eq(&v, &vault));
        assert_eq!(got.reason, None);
        assert_eq!(got.agent, AgentState::Ready);
    }

    #[tokio::test]
    async fn ask_unavailable_messages_match_each_status() {
        let vault = crate::test_support::temp_vault("availability").await;
        let dir = tempfile::TempDir::new().unwrap();
        let valid = valid_file(&dir);
        for (status, semantic, ask) in TABLE {
            // A reachable server without a model keeps the server wording;
            // with no server to speak of, Ask needs an AI provider.
            let expected = if ask {
                None
            } else if semantic {
                Some(ASK_SERVER_HAS_NO_LLM)
            } else {
                Some(ASK_NEEDS_PROVIDER)
            };
            assert_eq!(
                resolve(&vault, &status, None, &LlmFile::read(None)).reason,
                expected,
                "{status:?}"
            );
            assert_eq!(
                resolve(&vault, &status, None, &LlmFile::read(Some(&valid))).reason,
                None,
                "{status:?}"
            );
        }
    }

    #[tokio::test]
    async fn agent_engine_is_chosen_when_llm_toml_exists() {
        let vault = crate::test_support::temp_vault("availability").await;
        let dir = tempfile::TempDir::new().unwrap();
        let path = valid_file(&dir);
        for (status, _, _) in TABLE {
            let got = resolve(&vault, &status, None, &LlmFile::read(Some(&path)));
            assert!(
                got.engine.as_ref().is_some_and(AskEngine::is_agent),
                "{status:?}"
            );
        }
    }

    #[tokio::test]
    async fn server_engine_is_chosen_without_llm_toml() {
        let vault = crate::test_support::temp_vault("availability").await;
        let got = resolve(&vault, &ONLINE, Some(&server()), &LlmFile::read(None));
        assert!(matches!(got.engine, Some(AskEngine::Server(_))));
        assert!(
            resolve(&vault, &ONLINE, None, &LlmFile::read(None))
                .engine
                .is_none(),
            "neither: none"
        );
        // A server that cannot answer is not used, even with a client.
        let search_only = RagStatus::Online {
            llm_available: false,
        };
        assert!(
            resolve(&vault, &search_only, Some(&server()), &LlmFile::read(None))
                .engine
                .is_none()
        );
    }

    #[tokio::test]
    async fn the_server_client_is_wanted_only_without_llm_toml_and_with_a_model() {
        let vault = crate::test_support::temp_vault("availability").await;
        let dir = tempfile::TempDir::new().unwrap();
        let valid = LlmFile::read(Some(&valid_file(&dir)));
        let broken_dir = tempfile::TempDir::new().unwrap();
        let broken = LlmFile::read(Some(&broken_file(&broken_dir)));
        let missing = LlmFile::read(None);
        for (status, _, ask) in TABLE {
            let wants = |llm: &LlmFile, server: Option<&Arc<RagClient>>| {
                resolve(&vault, &status, server, llm).wants_server_client(&status)
            };
            assert_eq!(wants(&missing, None), ask, "no llm.toml: {status:?}");
            assert!(!wants(&valid, None), "a ready agent: {status:?}");
            assert!(!wants(&broken, None), "a broken file: {status:?}");
            assert!(
                !wants(&missing, Some(&server())),
                "a server engine already chosen: {status:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_broken_llm_toml_makes_ask_unavailable_with_its_error() {
        let vault = crate::test_support::temp_vault("availability").await;
        let dir = tempfile::TempDir::new().unwrap();
        let path = broken_file(&dir);
        let text = load_settings_at(&path).unwrap_err().to_string();
        // The error is the reason, never the server message, even with a
        // server that can answer; and ASK stays off, so no fallback.
        for (status, semantic, _) in TABLE {
            let got = resolve(
                &vault,
                &status,
                Some(&server()),
                &LlmFile::read(Some(&path)),
            );
            assert!(got.engine.is_none());
            assert_eq!(got.reason, Some(text.as_str()));
            assert!(text.contains("llm.toml"));
            assert_eq!(
                Caps::from_status(status).with_agent(got.agent),
                Caps {
                    semantic,
                    ask: false
                },
                "{status:?}"
            );
        }
    }
}
