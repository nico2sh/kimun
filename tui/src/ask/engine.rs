//! Where an Ask question goes: the in-app agent, when `llm.toml` sets up a
//! model on this machine, or the Kimün server otherwise. Both frontends hold
//! one [`AskEngine`] for the thread; [`super::jobs::answer`] matches on it.

use std::sync::Arc;

use kimun_core::NoteVault;

use crate::agent::llm::{ChatClient, LlmClient, LlmSettings};
use crate::server_client::RagClient;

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
    /// The Kimün server.
    Server(Arc<RagClient>),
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

    /// Whether the in-app agent answers.
    pub fn is_agent(&self) -> bool {
        matches!(self, AskEngine::Agent { .. })
    }
}

impl std::fmt::Debug for AskEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AskEngine::Agent { model, .. } => {
                f.debug_struct("Agent").field("model", model).finish()
            }
            AskEngine::Server(_) => f.write_str("Server"),
        }
    }
}
