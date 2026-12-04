//! What answers an Ask question: the in-app agent, set up by `llm.toml` on
//! this machine. Both frontends hold one [`AskEngine`] for the thread, and
//! [`super::jobs::answer`] runs it.

use std::sync::Arc;

use kimun_core::NoteVault;

use crate::agent::llm::{ChatClient, LlmClient, LlmSettings};

/// What answers Ask questions.
#[derive(Clone)]
pub enum AskEngine {
    /// The in-app agent over the local index. `model` is the model name of
    /// the LLM settings: the agent stamps it on the cards it writes.
    Agent {
        vault: Arc<NoteVault>,
        llm: Arc<dyn LlmClient>,
        model: String,
    },
}

impl AskEngine {
    /// The agent engine for `vault`, with a chat client built from
    /// `settings`.
    pub fn agent(vault: Arc<NoteVault>, settings: &LlmSettings) -> Self {
        AskEngine::Agent {
            vault,
            llm: Arc::new(ChatClient::new(settings)),
            model: settings.model.clone(),
        }
    }

    /// The agent engine for `vault` over a given model, as tests build it:
    /// the scripted model of [`crate::agent::testing`], for one.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_llm(vault: Arc<NoteVault>, llm: Arc<dyn LlmClient>) -> Self {
        AskEngine::Agent {
            vault,
            llm,
            model: "test-model".to_string(),
        }
    }
}

impl std::fmt::Debug for AskEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AskEngine::Agent { model, .. } => {
                f.debug_struct("Agent").field("model", model).finish()
            }
        }
    }
}
