//! Who answers Ask: one rule, [`resolve`], for both apps. The in-app agent
//! answers when `llm.toml` sets one up. A broken `llm.toml` stops Ask with the
//! file's error. With no `llm.toml`, nothing answers, and Ask needs an AI
//! provider ([`ASK_NEEDS_PROVIDER`]).
//!
//! Each app calls [`resolve`] when a vault opens and when the user goes to
//! Ask, so an edited `llm.toml` takes effect then. Each call reads
//! `llm.toml` once ([`LlmFile::read`]).

use std::sync::Arc;

use kimun_core::NoteVault;
use kimun_core::system::SystemPath;

use crate::agent::config::load_settings_at;
use crate::agent::llm::LlmSettings;
use crate::ask::engine::AskEngine;

/// What `llm.toml` says about the in-app agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AgentState {
    /// There is no `llm.toml`: nothing answers.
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

/// What [`resolve`] decided.
#[derive(Debug, Clone)]
pub struct AskAvailability {
    /// What answers questions now. `None` disables the composer; the thread
    /// stays readable.
    pub engine: Option<AskEngine>,
    /// Why Ask is unavailable, or `None` when the agent can answer
    /// ([`ask_unavailable_message`]).
    pub reason: Option<&'static str>,
    /// What `llm.toml` said, for the rail's ASK entry
    /// (`crate::logic::view_registry::Caps::from_agent`).
    pub agent: AgentState,
}

/// One read of `llm.toml`: the agent's settings, `None` when there is no
/// file, or the file's error.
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

/// Who answers Ask, from one read of `llm.toml` (`llm`).
///
/// If `llm.toml` loads, the agent answers. If it is broken, nothing answers
/// and the reason is the file's error. If it is missing, nothing answers and
/// the reason is [`ASK_NEEDS_PROVIDER`].
pub fn resolve(vault: &Arc<NoteVault>, llm: &LlmFile) -> AskAvailability {
    let (agent, engine) = match &llm.0 {
        Ok(Some(settings)) => (
            AgentState::Ready,
            Some(AskEngine::agent(vault.clone(), settings)),
        ),
        Ok(None) => (AgentState::Missing, None),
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
        reason: ask_unavailable_message(agent),
        agent,
    }
}

/// The flash for a route into ASK that nothing can serve, or `None` when the
/// in-app agent is ready. A broken `llm.toml` gives its own error. With no
/// `llm.toml`, Ask needs an AI provider.
pub fn ask_unavailable_message(agent: AgentState) -> Option<&'static str> {
    match agent {
        AgentState::Ready => None,
        AgentState::Broken(why) => Some(why),
        AgentState::Missing => Some(ASK_NEEDS_PROVIDER),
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
    use crate::logic::view_registry::Caps;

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

    #[tokio::test]
    async fn missing_file_needs_a_provider() {
        let vault = crate::test_support::temp_vault("availability").await;
        let dir = tempfile::TempDir::new().unwrap();
        let path = no_file(&dir);
        for llm_path in [None, Some(&path)] {
            let got = resolve(&vault, &LlmFile::read(llm_path));
            assert!(got.engine.is_none());
            assert_eq!(got.reason, Some(ASK_NEEDS_PROVIDER));
            assert_eq!(got.agent, AgentState::Missing);
            assert!(!Caps::from_agent(got.agent).ask);
        }
    }

    #[tokio::test]
    async fn valid_file_chooses_the_agent() {
        let vault = crate::test_support::temp_vault("availability").await;
        let dir = tempfile::TempDir::new().unwrap();
        let path = valid_file(&dir);
        let got = resolve(&vault, &LlmFile::read(Some(&path)));
        let Some(AskEngine::Agent {
            model, vault: v, ..
        }) = got.engine
        else {
            panic!("the agent answers");
        };
        assert_eq!(model, "test-model");
        assert!(Arc::ptr_eq(&v, &vault));
        assert_eq!(got.reason, None);
        assert_eq!(got.agent, AgentState::Ready);
        assert!(Caps::from_agent(got.agent).ask);
    }

    #[tokio::test]
    async fn a_broken_llm_toml_makes_ask_unavailable_with_its_error() {
        let vault = crate::test_support::temp_vault("availability").await;
        let dir = tempfile::TempDir::new().unwrap();
        let path = broken_file(&dir);
        let text = load_settings_at(&path).unwrap_err().to_string();
        let got = resolve(&vault, &LlmFile::read(Some(&path)));
        assert!(got.engine.is_none());
        assert_eq!(got.reason, Some(text.as_str()));
        assert!(text.contains("llm.toml"));
        assert_eq!(got.agent, AgentState::Broken(got.reason.unwrap()));
        assert!(!Caps::from_agent(got.agent).ask, "ASK stays off");
    }

    #[test]
    fn ask_unavailable_messages_match_each_state() {
        assert_eq!(ask_unavailable_message(AgentState::Ready), None);
        assert_eq!(
            ask_unavailable_message(AgentState::Missing),
            Some(ASK_NEEDS_PROVIDER)
        );
        assert_eq!(
            ask_unavailable_message(AgentState::Broken("bad llm.toml")),
            Some("bad llm.toml")
        );
    }
}
