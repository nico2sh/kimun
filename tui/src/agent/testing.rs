//! One scripted model for every test that runs the agent. Compiled for this
//! crate's tests and, through the `test-support` feature, for the GUI's tests.
//! A release build never compiles it.

use async_trait::async_trait;
use std::collections::VecDeque;
use std::sync::Mutex;

use crate::agent::llm::{ChatMessage, LlmClient, LlmError, ModelReply, ToolSpec, Usage};
use crate::agent::prompt::FALLBACK_OPENING;

/// The text the single-pass fallback answers with, unless the fake is told
/// another.
pub const CANNED_ASK: &str = "single-pass answer [1]";

/// What the fake does on one loop `chat` call.
pub enum Script {
    Reply(ModelReply, Usage),
    Unsupported,
    Fail(String),
}

/// One `chat` call as the fake received it.
#[derive(Clone)]
pub struct ChatSeen {
    pub system: String,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<&'static str>,
    /// The tools as offered, with their descriptions and schemas.
    pub specs: Vec<ToolSpec>,
}

/// A scripted model. A loop call plays the script in order; once it runs out
/// the model answers with a plain text. The fallback call (its system prompt
/// starts with [`FALLBACK_OPENING`]) is recorded apart and returns the
/// fallback reply ([`CANNED_ASK`] unless set), or fails when told to. Every
/// call, loop or fallback, is also recorded in `systems` and `prompts`.
pub struct ScriptedLlm {
    script: Mutex<VecDeque<Script>>,
    chats: Mutex<Vec<ChatSeen>>,
    asks: Mutex<Vec<ChatSeen>>,
    systems: Mutex<Vec<String>>,
    prompts: Mutex<Vec<String>>,
    /// The text the model answers with once the script has run out.
    exhausted_text: String,
    ask_reply: String,
    ask_fails: bool,
    /// The fallback fails this many times, then answers.
    ask_failures: Mutex<usize>,
    /// Reported by every call the script does not give a usage of its own:
    /// the exhausted answer and the fallback.
    usage: Usage,
}

impl ScriptedLlm {
    pub fn new(script: Vec<Script>) -> Self {
        Self {
            script: Mutex::new(script.into()),
            chats: Mutex::default(),
            asks: Mutex::default(),
            systems: Mutex::default(),
            prompts: Mutex::default(),
            exhausted_text: "final answer".to_string(),
            ask_reply: CANNED_ASK.to_string(),
            ask_fails: false,
            ask_failures: Mutex::new(0),
            usage: Usage::default(),
        }
    }

    /// A model that answers every call with `text` and reports `usage`.
    pub fn always(text: &str, usage: Usage) -> Self {
        Self {
            exhausted_text: text.to_string(),
            ask_reply: text.to_string(),
            usage,
            ..Self::new(Vec::new())
        }
    }

    /// The usage of the calls that have none of their own.
    pub fn with_usage(mut self, usage: Usage) -> Self {
        self.usage = usage;
        self
    }

    /// The text the fallback call answers with.
    pub fn with_ask_reply(mut self, text: &str) -> Self {
        self.ask_reply = text.to_string();
        self
    }

    /// Every fallback call fails.
    pub fn failing_asks(mut self) -> Self {
        self.ask_fails = true;
        self
    }

    /// The fallback fails `times` times, then answers.
    pub fn failing_asks_times(self, times: usize) -> Self {
        *self.ask_failures.lock().unwrap() = times;
        self
    }

    /// How many loop calls were made.
    pub fn chats(&self) -> usize {
        self.chats.lock().unwrap().len()
    }

    /// How many fallback calls were made.
    pub fn asks(&self) -> usize {
        self.asks.lock().unwrap().len()
    }

    /// The loop calls, as received.
    pub fn seen_chats(&self) -> Vec<ChatSeen> {
        self.chats.lock().unwrap().clone()
    }

    /// The user message of each fallback call.
    pub fn asked(&self) -> Vec<String> {
        self.asks
            .lock()
            .unwrap()
            .iter()
            .map(|c| last_user(&c.messages).expect("a user message").to_string())
            .collect()
    }

    /// The system prompt of every call.
    pub fn systems(&self) -> Vec<String> {
        self.systems.lock().unwrap().clone()
    }

    /// The system prompt and every user message of each call, joined.
    pub fn prompts(&self) -> Vec<String> {
        self.prompts.lock().unwrap().clone()
    }
}

fn last_user(messages: &[ChatMessage]) -> Option<&str> {
    messages.iter().rev().find_map(|m| match m {
        ChatMessage::User(text) => Some(text.as_str()),
        _ => None,
    })
}

#[async_trait]
impl LlmClient for ScriptedLlm {
    async fn chat(
        &self,
        system: &str,
        messages: &[ChatMessage],
        tools: &[ToolSpec],
    ) -> Result<(ModelReply, Usage), LlmError> {
        let seen = ChatSeen {
            system: system.to_string(),
            messages: messages.to_vec(),
            tools: tools.iter().map(|t| t.name).collect(),
            specs: tools.to_vec(),
        };
        self.systems.lock().unwrap().push(system.to_string());
        let users = messages.iter().filter_map(|m| match m {
            ChatMessage::User(text) => Some(text.clone()),
            _ => None,
        });
        self.prompts.lock().unwrap().push(
            std::iter::once(system.to_string())
                .chain(users)
                .collect::<Vec<_>>()
                .join("\n"),
        );
        if system.starts_with(FALLBACK_OPENING) {
            assert!(tools.is_empty(), "the fallback offers no tools");
            self.asks.lock().unwrap().push(seen);
            if self.ask_fails {
                return Err(LlmError::Protocol("single pass exploded".into()));
            }
            let mut failures = self.ask_failures.lock().unwrap();
            if *failures > 0 {
                *failures -= 1;
                return Err(LlmError::Protocol("context too long".into()));
            }
            return Ok((ModelReply::Text(self.ask_reply.clone()), self.usage));
        }
        self.chats.lock().unwrap().push(seen);
        match self.script.lock().unwrap().pop_front() {
            Some(Script::Reply(reply, usage)) => Ok((reply, usage)),
            Some(Script::Unsupported) => Err(LlmError::ToolsUnsupported),
            Some(Script::Fail(why)) => Err(LlmError::Protocol(why)),
            None => Ok((ModelReply::Text(self.exhausted_text.clone()), self.usage)),
        }
    }
}
