//! The provider clients. Every provider speaks "transcript and tools in, text
//! or tool calls out"; what varies is only the wire: endpoint path, auth header
//! style, and the request/response JSON shape. `ChatClient` owns the shared
//! behavior — the HTTP cycle and error shaping — and a `Wire` value carries the
//! per-provider variation. Adding a provider means describing its wire, not
//! cloning a client.
//!
//! The API key arrives in [`LlmSettings`] — the client never reads the
//! environment and never panics on a missing key.

use async_trait::async_trait;
use log::{debug, warn};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

use super::text::first_line;

/// The LLM providers the app can talk to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenAi,
    Gemini,
    Mistral,
    OpenRouter,
}

impl Provider {
    /// Every provider, in the order a list of them shows.
    pub const ALL: [Provider; 5] = [
        Self::Anthropic,
        Self::OpenAi,
        Self::Gemini,
        Self::Mistral,
        Self::OpenRouter,
    ];

    /// The name the provider has in `llm.toml`, on the command line, and in
    /// logs.
    pub fn id(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::Gemini => "gemini",
            Self::Mistral => "mistral",
            Self::OpenRouter => "openrouter",
        }
    }

    /// What the provider reads as in a list.
    pub fn label(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic",
            Self::OpenAi => "OpenAI",
            Self::Gemini => "Gemini",
            Self::Mistral => "Mistral",
            Self::OpenRouter => "OpenRouter",
        }
    }

    /// The environment variable whose key overrides the file's.
    pub fn env_var(self) -> &'static str {
        match self {
            Self::Anthropic => "ANTHROPIC_API_KEY",
            Self::OpenAi => "OPENAI_API_KEY",
            Self::Gemini => "GEMINI_API_KEY",
            Self::Mistral => "MISTRAL_API_KEY",
            Self::OpenRouter => "OPENROUTER_API_KEY",
        }
    }

    /// The endpoint used when the settings give no `base_url`.
    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::Anthropic => "https://api.anthropic.com",
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com",
            Self::Mistral => "https://api.mistral.ai/v1",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
        }
    }

    /// The provider `id` names (`anthropic`, `openai`, …).
    pub fn parse(id: &str) -> Option<Provider> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }
}

/// The reasoning efforts OpenRouter accepts in `reasoning.effort`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    Low,
    Medium,
    High,
}

impl ReasoningEffort {
    pub const ALL: [ReasoningEffort; 3] = [Self::Low, Self::Medium, Self::High];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// Which provider, which model, and how to reach it.
#[derive(Clone)]
pub struct LlmSettings {
    pub provider: Provider,
    pub model: String,
    /// Overrides the provider's default endpoint, for an OpenAI-compatible
    /// server (Ollama, llama.cpp) or a proxy.
    pub base_url: Option<String>,
    pub api_key: String,
    /// Sent as `reasoning.effort` to OpenRouter only. `None` sends no
    /// `reasoning` object, so the model keeps its own default.
    pub reasoning: Option<ReasoningEffort>,
}

/// `Debug` never prints the API key.
impl std::fmt::Debug for LlmSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let key = if self.api_key.is_empty() {
            "<empty>"
        } else {
            "<redacted>"
        };
        f.debug_struct("LlmSettings")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("api_key", &key)
            .field("reasoning", &self.reasoning)
            .finish()
    }
}

/// Tokens one model call used. A provider that reports none gives zeros.
///
/// `input + cached_input` is the whole prompt on every provider. The wires
/// report it differently, so each one is read into the same meaning:
/// - OpenAI-compatible: `prompt_tokens` counts the cached part too, so
///   `input` is `prompt_tokens - cached_tokens`.
/// - Gemini: `promptTokenCount` counts the cached part too, so `input` is
///   `promptTokenCount - cachedContentTokenCount`.
/// - Anthropic: `input_tokens` leaves out both cache reads and cache writes,
///   so `input` is `input_tokens + cache_creation_input_tokens`, and
///   `cached_input` is `cache_read_input_tokens`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// The input tokens not read from the prompt cache, written to the cache
    /// or not.
    pub input: u64,
    /// The input tokens read from the provider's prompt cache.
    pub cached_input: u64,
    pub output: u64,
}

/// A tool call the model asked for. `args` is the parsed JSON arguments; when
/// the model sent arguments that are not valid JSON, it is the raw text as a
/// [`Value::String`], for the caller to treat as a malformed call.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelToolCall {
    pub id: String,
    pub name: String,
    pub args: Value,
    /// Provider data the wire must send back with this call on the next turn,
    /// opaque to the caller. Only Gemini sets it: `{"thoughtSignature": "…"}`.
    pub extra: Option<Value>,
    /// The reply stopped at the model's length limit inside this call, so
    /// its arguments may be incomplete. The caller does not run it: see
    /// [`CUT_CALL_ERROR`].
    pub cut: bool,
}

/// The line added under a text answer that stopped at the model's length
/// limit.
pub const CUT_NOTICE: &str = "(The answer stopped here: it reached the model's length limit.)";

/// The result a cut call ([`ModelToolCall::cut`]) gets instead of running.
pub const CUT_CALL_ERROR: &str = "error: the call was cut off at the length limit of the reply, so \
     it did not run. Send it again with shorter arguments.";

/// The most tokens Anthropic may write in one reply. Every current Claude
/// model accepts it on a request that does not stream.
const ANTHROPIC_MAX_TOKENS: u32 = 16_000;

impl ModelToolCall {
    pub fn new(id: impl Into<String>, name: impl Into<String>, args: Value) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            args,
            extra: None,
            cut: false,
        }
    }
}

/// One message of a tool-calling transcript, independent of the wire.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatMessage {
    User(String),
    /// A model turn. `text` is empty when the model wrote none.
    Assistant {
        text: String,
        calls: Vec<ModelToolCall>,
    },
    /// The result of the call whose [`ModelToolCall::id`] is `call_id`.
    ToolResult {
        call_id: String,
        text: String,
    },
}

/// What the model answered in one [`LlmClient::chat`] turn.
#[derive(Debug, Clone, PartialEq)]
pub enum ModelReply {
    /// A final answer, with no tool calls.
    Text(String),
    /// At least one tool call, plus any text the model wrote with them (empty
    /// when none).
    Calls {
        text: String,
        calls: Vec<ModelToolCall>,
    },
}

/// A tool the model may call.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: String,
    /// JSON schema of the arguments.
    pub schema: Value,
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    /// The request did not complete: connection, timeout or body decoding.
    #[error("request to the model failed: {0}")]
    Http(#[from] reqwest::Error),
    /// The provider answered with an error status.
    #[error("model API error: {status}\n{body}")]
    Status { status: u16, body: String },
    /// The provider answered, but not with something usable.
    #[error("{0}")]
    Protocol(String),
    /// The endpoint or model does not accept tools. The caller can ask again
    /// with no tools.
    #[error("the model endpoint does not support tool calling")]
    ToolsUnsupported,
}

/// One turn of a tool-calling exchange: the model reads `system`, the
/// transcript and the tools it may call, and either answers or asks for tool
/// calls.
#[async_trait]
pub trait LlmClient: Send + Sync {
    async fn chat(
        &self,
        system: &str,
        messages: &[ChatMessage],
        tools: &[ToolSpec],
    ) -> Result<(ModelReply, Usage), LlmError>;
}

/// Longest time one model request takes before it fails. Slow CPU-only local
/// models take minutes on a long context, so the limit is generous.
const LLM_REQUEST_TIMEOUT: Duration = Duration::from_secs(600);

/// Longest time to open the connection to the provider. An endpoint that is
/// down or unreachable fails fast, apart from the long request timeout.
const LLM_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// The HTTP client for model requests, with a total timeout per request and
/// a short one to connect.
fn http_client(timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(LLM_CONNECT_TIMEOUT.min(timeout))
        .timeout(timeout)
        .build()
        // Fails only when no TLS backend starts, where `Client::new` panics
        // too.
        .expect("the HTTP client for the LLM provider")
}

/// The provider's wire shape — the only thing that differs between providers.
enum Wire {
    /// OpenAI chat-completions dialect: `{base}/chat/completions`, bearer auth.
    /// Speaks for OpenAI, Mistral, OpenRouter, and any OpenAI-compatible
    /// endpoint. `reasoning` is OpenRouter's `reasoning.effort` extension.
    OpenAiCompat { reasoning: Option<ReasoningEffort> },
    /// Anthropic messages API: `{base}/v1/messages`, `x-api-key` header.
    Anthropic,
    /// Gemini generateContent: the model lives in the URL, the key in the
    /// `x-goog-api-key` header.
    Gemini,
}

pub struct ChatClient {
    http: reqwest::Client,
    wire: Wire,
    /// For error messages and logs.
    provider: Provider,
    /// No trailing slash.
    base_url: String,
    model: String,
    api_key: String,
}

impl ChatClient {
    /// Maps the settings to a wire shape and endpoint. `base_url` overrides the
    /// provider's default endpoint.
    pub fn new(settings: &LlmSettings) -> Self {
        let wire = match settings.provider {
            Provider::OpenAi | Provider::Mistral => Wire::OpenAiCompat { reasoning: None },
            Provider::Anthropic => Wire::Anthropic,
            Provider::Gemini => Wire::Gemini,
            Provider::OpenRouter => Wire::OpenAiCompat {
                reasoning: settings.reasoning,
            },
        };
        let provider = settings.provider;
        let default_url = settings.provider.default_base_url();
        let base_url = settings.base_url.as_deref().unwrap_or(default_url);
        Self {
            http: http_client(LLM_REQUEST_TIMEOUT),
            wire,
            provider,
            base_url: base_url.trim_end_matches('/').to_string(),
            model: settings.model.clone(),
            api_key: settings.api_key.clone(),
        }
    }

    /// The same client with another request timeout.
    #[cfg(test)]
    fn with_timeout(mut self, timeout: Duration) -> Self {
        self.http = http_client(timeout);
        self
    }

    /// A transport error without its URL, on every wire. No key travels in
    /// a URL; this keeps endpoint URLs (a proxy with a token in its query, a
    /// Gemini model path) out of logs and error events all the same.
    fn scrub(&self, error: LlmError) -> LlmError {
        match error {
            LlmError::Http(e) => LlmError::Http(e.without_url()),
            other => other,
        }
    }

    /// The POST for this wire, with its endpoint and auth, carrying `body`.
    fn post<T: Serialize + ?Sized>(&self, body: &T) -> reqwest::RequestBuilder {
        match &self.wire {
            Wire::OpenAiCompat { .. } => self
                .http
                .post(format!("{}/chat/completions", self.base_url))
                .header("Authorization", format!("Bearer {}", self.api_key))
                .json(body),
            Wire::Anthropic => self
                .http
                .post(format!("{}/v1/messages", self.base_url))
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", "2023-06-01")
                .json(body),
            Wire::Gemini => self
                .http
                .post(format!(
                    "{}/v1beta/models/{}:generateContent",
                    self.base_url, self.model
                ))
                .header("x-goog-api-key", &self.api_key)
                .json(body),
        }
    }

    async fn chat_inner(
        &self,
        system: &str,
        messages: &[ChatMessage],
        tools: &[ToolSpec],
    ) -> Result<(ModelReply, Usage), LlmError> {
        let body = match &self.wire {
            Wire::OpenAiCompat { reasoning } => {
                openai_chat_body(&self.model, *reasoning, system, messages, tools)
            }
            Wire::Anthropic => anthropic_chat_body(&self.model, system, messages, tools),
            Wire::Gemini => gemini_chat_body(system, messages, tools)?,
        };

        let response = self.post(&body).send().await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await?;
            return Err(chat_api_error(self.provider, status, &body));
        }

        let (reply, usage) = match &self.wire {
            Wire::OpenAiCompat { .. } => {
                let parsed: ChatResponse = response.json().await?;
                let usage = parsed.usage();
                (openai_reply(parsed, self.provider)?, usage)
            }
            Wire::Anthropic => {
                let parsed: AnthropicResponse = response.json().await?;
                let usage = parsed.usage();
                (anthropic_reply(parsed, self.provider)?, usage)
            }
            Wire::Gemini => {
                let parsed: GeminiResponse = response.json().await?;
                let usage = parsed.usage();
                (gemini_reply(parsed, self.provider)?, usage)
            }
        };
        debug!(
            "{} tokens: {} input ({} cached), {} output",
            self.provider.id(),
            usage.input,
            usage.cached_input,
            usage.output
        );
        Ok((reply, usage))
    }
}

#[async_trait]
impl LlmClient for ChatClient {
    async fn chat(
        &self,
        system: &str,
        messages: &[ChatMessage],
        tools: &[ToolSpec],
    ) -> Result<(ModelReply, Usage), LlmError> {
        self.chat_inner(system, messages, tools)
            .await
            .map_err(|e| self.scrub(e))
    }
}

/// Most characters of a provider error line that go to the log.
const ERROR_LINE_CHARS: usize = 200;

/// The error for a failed `chat` call, except that a client error whose body
/// talks about tools or functions means the endpoint or model rejects tool
/// calling: that becomes [`LlmError::ToolsUnsupported`], so the caller falls
/// back.
fn chat_api_error(provider: Provider, status: reqwest::StatusCode, body: &str) -> LlmError {
    let client_error = matches!(status.as_u16(), 400 | 404 | 422);
    let lower = body.to_lowercase();
    // `tool` also covers `tools` and `tool_choice`.
    if client_error && (lower.contains("tool") || lower.contains("function")) {
        warn!(
            "{} rejected tools ({status}): {}",
            provider.id(),
            first_line(body, ERROR_LINE_CHARS)
        );
        return LlmError::ToolsUnsupported;
    }
    LlmError::Status {
        status: status.as_u16(),
        body: body.to_string(),
    }
}

/// The text of a reply: its non-blank parts joined, empty when there are none.
fn joined_text(parts: impl IntoIterator<Item = String>) -> String {
    let parts: Vec<String> = parts
        .into_iter()
        .filter(|text| !text.trim().is_empty())
        .collect();
    parts.join("\n")
}

/// The reply for the text and calls of one model turn. No calls and no text is
/// the "no answer text" error. A turn `cut` at the length limit marks its
/// last call cut (the one the limit stopped), or ends its text answer with
/// [`CUT_NOTICE`].
fn model_reply(
    text: String,
    mut calls: Vec<ModelToolCall>,
    provider: Provider,
    cut: bool,
) -> Result<ModelReply, LlmError> {
    if cut {
        if let Some(last) = calls.last_mut() {
            last.cut = true;
        } else if !text.is_empty() {
            return Ok(ModelReply::Text(format!("{text}\n\n{CUT_NOTICE}")));
        }
    }
    if !calls.is_empty() {
        return Ok(ModelReply::Calls { text, calls });
    }
    if text.is_empty() {
        return Err(no_answer_error(provider));
    }
    Ok(ModelReply::Text(text))
}

/// The error for a reply with no answer text.
fn no_answer_error(provider: Provider) -> LlmError {
    // Only OpenRouter has a reasoning setting to point the user at.
    let hint = if provider == Provider::OpenRouter {
        " A reasoning model can use its whole token budget thinking: set a lower `reasoning` effort or pick another model."
    } else {
        ""
    };
    LlmError::Protocol(format!(
        "{} returned no answer text (empty content).{hint}",
        provider.id()
    ))
}

/// OpenAI-compatible `chat/completions` body: the system prompt as the first
/// message, assistant calls as `tool_calls` with JSON-string `arguments`, and
/// results as `role: "tool"` messages.
fn openai_chat_body(
    model: &str,
    reasoning: Option<ReasoningEffort>,
    system: &str,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
) -> Value {
    let mut msgs = Vec::with_capacity(messages.len() + 1);
    if !system.is_empty() {
        msgs.push(json!({"role": "system", "content": system}));
    }
    for message in messages {
        msgs.push(match message {
            ChatMessage::User(text) => json!({"role": "user", "content": text}),
            ChatMessage::Assistant { text, calls } => {
                // A turn of calls alone has `null` content, as the API sends it.
                let content = if text.is_empty() && !calls.is_empty() {
                    Value::Null
                } else {
                    json!(text)
                };
                let mut m = json!({"role": "assistant", "content": content});
                if !calls.is_empty() {
                    m["tool_calls"] = calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c.id,
                                "type": "function",
                                "function": {"name": c.name, "arguments": openai_arguments(&c.args)},
                            })
                        })
                        .collect();
                }
                m
            }
            ChatMessage::ToolResult { call_id, text } => {
                json!({"role": "tool", "tool_call_id": call_id, "content": text})
            }
        });
    }
    let mut body = json!({"model": model, "messages": msgs});
    if !tools.is_empty() {
        body["tools"] = tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {"name": t.name, "description": t.description, "parameters": t.schema},
                })
            })
            .collect();
    }
    if let Some(effort) = reasoning {
        body["reasoning"] = json!({"effort": effort});
    }
    body
}

/// A call's arguments as the JSON string OpenAI expects. A malformed call
/// (raw text kept as a string) goes back exactly as the model sent it.
fn openai_arguments(args: &Value) -> String {
    match args {
        Value::String(raw) => raw.clone(),
        other => other.to_string(),
    }
}

/// Anthropic `messages` body: `system` at the top level, assistant calls as
/// `tool_use` blocks after the text, and results as `tool_result` blocks in a
/// `user` message. Consecutive user-side messages merge into one, so every
/// result of a turn sits in the message right after it.
fn anthropic_chat_body(
    model: &str,
    system: &str,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
) -> Value {
    let mut msgs: Vec<(&str, Vec<Value>)> = Vec::new();
    for message in messages {
        let (role, blocks) = match message {
            ChatMessage::User(text) => ("user", vec![json!({"type": "text", "text": text})]),
            ChatMessage::Assistant { text, calls } => {
                // Anthropic rejects an empty text block.
                let text_block =
                    (!text.trim().is_empty()).then(|| json!({"type": "text", "text": text}));
                let call_blocks = calls.iter().map(
                    |c| json!({"type": "tool_use", "id": c.id, "name": c.name, "input": c.args}),
                );
                (
                    "assistant",
                    text_block.into_iter().chain(call_blocks).collect(),
                )
            }
            ChatMessage::ToolResult { call_id, text } => (
                "user",
                vec![json!({"type": "tool_result", "tool_use_id": call_id, "content": text})],
            ),
        };
        match msgs.last_mut() {
            Some((last_role, last_blocks)) if *last_role == role => last_blocks.extend(blocks),
            _ => msgs.push((role, blocks)),
        }
    }
    // Prompt caching. Anthropic builds the cache prefix as tools, then
    // system, then messages, and takes at most 4 breakpoints. This body sets
    // up to 3: the last tool, the system prompt and the last message block.
    // The system breakpoint caches the tools and the vault context, so the
    // next question reads them from the cache. The message breakpoint caches
    // the transcript so far, so the next round of the loop reads it too.
    if let Some(block) = msgs.last_mut().and_then(|(_, blocks)| blocks.last_mut()) {
        block["cache_control"] = anthropic_cache_breakpoint();
    }
    let msgs: Vec<Value> = msgs
        .into_iter()
        .map(|(role, content)| json!({"role": role, "content": content}))
        .collect();
    let mut body = json!({"model": model, "max_tokens": ANTHROPIC_MAX_TOKENS, "messages": msgs});
    if !system.is_empty() {
        body["system"] = json!([{
            "type": "text",
            "text": system,
            "cache_control": anthropic_cache_breakpoint(),
        }]);
    }
    if !tools.is_empty() {
        let mut specs: Vec<Value> = tools
            .iter()
            .map(
                |t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}),
            )
            .collect();
        if let Some(last) = specs.last_mut() {
            last["cache_control"] = anthropic_cache_breakpoint();
        }
        body["tools"] = Value::Array(specs);
    }
    body
}

/// An Anthropic prompt-cache breakpoint: everything up to the block that
/// carries it is cached for a few minutes.
fn anthropic_cache_breakpoint() -> Value {
    json!({"type": "ephemeral"})
}

/// Gemini `generateContent` body: `systemInstruction`, calls as `functionCall`
/// parts, and results as `functionResponse` parts in a `user` content.
/// Gemini matches a result to its call by function NAME, and its call ids are
/// synthesized per reply (they repeat across turns), so each result takes the
/// name from the most recent assistant turn's calls.
fn gemini_chat_body(
    system: &str,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
) -> Result<Value, LlmError> {
    let mut contents: Vec<(&str, Vec<Value>)> = Vec::new();
    let mut names: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for message in messages {
        let (role, parts) = match message {
            ChatMessage::User(text) => ("user", vec![json!({"text": text})]),
            ChatMessage::Assistant { text, calls } => {
                names = calls
                    .iter()
                    .map(|c| (c.id.as_str(), c.name.as_str()))
                    .collect();
                let text_part = (!text.trim().is_empty()).then(|| json!({"text": text}));
                let call_parts = calls.iter().map(|c| {
                    let mut part = json!({"functionCall": {"name": c.name, "args": c.args}});
                    // Round-trip the part's thought signature, if it had one.
                    if let Some(sig) = c.extra.as_ref().and_then(|e| e.get(GEMINI_SIGNATURE)) {
                        part[GEMINI_SIGNATURE] = sig.clone();
                    }
                    part
                });
                ("model", text_part.into_iter().chain(call_parts).collect())
            }
            ChatMessage::ToolResult { call_id, text } => {
                let Some(name) = names.get(call_id.as_str()) else {
                    return Err(LlmError::Protocol(format!(
                        "tool result {call_id} has no matching call in the previous turn"
                    )));
                };
                (
                    "user",
                    vec![
                        json!({"functionResponse": {"name": name, "response": {"content": text}}}),
                    ],
                )
            }
        };
        match contents.last_mut() {
            Some((last_role, last_parts)) if *last_role == role => last_parts.extend(parts),
            _ => contents.push((role, parts)),
        }
    }
    let contents: Vec<Value> = contents
        .into_iter()
        .map(|(role, parts)| json!({"role": role, "parts": parts}))
        .collect();
    let mut body = json!({"contents": contents});
    if !system.is_empty() {
        body["systemInstruction"] = json!({"parts": [{"text": system}]});
    }
    if !tools.is_empty() {
        let declarations: Vec<Value> = tools
            .iter()
            .map(|t| {
                let mut declaration = json!({"name": t.name, "description": t.description});
                // Gemini has rejected `parameters` with no properties, so a
                // tool without arguments sends none.
                let has_properties = t
                    .schema
                    .get("properties")
                    .and_then(Value::as_object)
                    .is_some_and(|p| !p.is_empty());
                if has_properties {
                    declaration["parameters"] = gemini_schema(&t.schema);
                }
                declaration
            })
            .collect();
        body["tools"] = json!([{"functionDeclarations": declarations}]);
    }
    Ok(body)
}

/// The key of a Gemini thought signature, both on a reply part and in
/// [`ModelToolCall::extra`].
const GEMINI_SIGNATURE: &str = "thoughtSignature";

/// JSON-schema keywords Gemini's function declarations reject.
const GEMINI_REJECTED_KEYWORDS: [&str; 8] = [
    "additionalProperties",
    "$schema",
    "$id",
    "$ref",
    "$defs",
    "$comment",
    "definitions",
    "examples",
];

/// `schema` without the keywords Gemini rejects, at every nesting level.
/// Only schema positions are walked: the names under `properties` are
/// property names, never keywords, so a property called `additionalProperties`
/// stays.
fn gemini_schema(schema: &Value) -> Value {
    let Value::Object(map) = schema else {
        return schema.clone();
    };
    let mut out = serde_json::Map::new();
    for (key, value) in map {
        if GEMINI_REJECTED_KEYWORDS.contains(&key.as_str()) {
            continue;
        }
        let value = match (key.as_str(), value) {
            ("properties", Value::Object(props)) => Value::Object(
                props
                    .iter()
                    .map(|(name, s)| (name.clone(), gemini_schema(s)))
                    .collect(),
            ),
            ("items", s) => match s {
                Value::Array(list) => Value::Array(list.iter().map(gemini_schema).collect()),
                s => gemini_schema(s),
            },
            ("anyOf" | "oneOf" | "allOf", Value::Array(list)) => {
                Value::Array(list.iter().map(gemini_schema).collect())
            }
            (_, v) => v.clone(),
        };
        out.insert(key.clone(), value);
    }
    Value::Object(out)
}

/// An OpenAI-style reply. `arguments` is a JSON string per the API; one that
/// is not valid JSON stays a raw [`Value::String`] for the caller to count as
/// malformed, and an object (some compatible servers) is taken as is. A blank
/// string or `null` is no arguments: local servers send it for a tool that
/// takes none. Null, absent and blank content all count as "no text": a
/// reasoning model that spends its whole budget thinking returns one of them.
fn openai_reply(response: ChatResponse, provider: Provider) -> Result<ModelReply, LlmError> {
    let mut texts = Vec::new();
    let mut calls = Vec::new();
    let cut = response
        .choices
        .iter()
        .any(|c| c.finish_reason.as_deref() == Some("length"));
    for choice in response.choices {
        texts.extend(choice.message.content);
        for c in choice.message.tool_calls.unwrap_or_default() {
            let args = match c.function.arguments {
                Value::String(raw) if raw.trim().is_empty() => json!({}),
                Value::String(raw) => match serde_json::from_str(&raw) {
                    Ok(Value::Null) => json!({}),
                    Ok(parsed) => parsed,
                    Err(_) => Value::String(raw),
                },
                Value::Null => json!({}),
                other => other,
            };
            let id =
                c.id.filter(|id| !id.is_empty())
                    .unwrap_or_else(|| format!("call_{}", calls.len()));
            calls.push(ModelToolCall::new(id, c.function.name, args));
        }
    }
    model_reply(joined_text(texts), calls, provider, cut)
}

fn anthropic_reply(
    response: AnthropicResponse,
    provider: Provider,
) -> Result<ModelReply, LlmError> {
    let mut texts = Vec::new();
    let mut calls = Vec::new();
    for block in response.content {
        match block.kind.as_str() {
            "text" => texts.push(block.text),
            "tool_use" => calls.push(ModelToolCall::new(block.id, block.name, block.input)),
            _ => {}
        }
    }
    let cut = response.stop_reason.as_deref() == Some("max_tokens");
    model_reply(joined_text(texts), calls, provider, cut)
}

/// A Gemini reply. Gemini gives calls no ids, so they get `call_0`, `call_1`,
/// … in reply order.
fn gemini_reply(response: GeminiResponse, provider: Provider) -> Result<ModelReply, LlmError> {
    if let Some(reason) = response
        .prompt_feedback
        .and_then(|f| f.block_reason)
        .filter(|_| response.candidates.is_empty())
    {
        return Err(LlmError::Protocol(format!(
            "{} blocked the question ({reason}). Ask it in other words.",
            provider.id()
        )));
    }
    let finish = response
        .candidates
        .iter()
        .find_map(|c| c.finish_reason.clone())
        .filter(|r| r != "STOP");
    let cut = finish.as_deref() == Some("MAX_TOKENS");
    let mut texts = Vec::new();
    let mut calls = Vec::new();
    for part in response
        .candidates
        .into_iter()
        .filter_map(|c| c.content)
        .flat_map(|c| c.parts)
    {
        texts.extend(part.text);
        if let Some(fc) = part.function_call {
            calls.push(ModelToolCall {
                extra: part
                    .thought_signature
                    .map(|sig| json!({ GEMINI_SIGNATURE: sig })),
                id: format!("call_{}", calls.len()),
                cut: false,
                name: fc.name,
                args: if fc.args.is_null() {
                    json!({})
                } else {
                    fc.args
                },
            });
        }
    }
    let text = joined_text(texts);
    if let Some(reason) = finish.filter(|_| text.is_empty() && calls.is_empty()) {
        return Err(LlmError::Protocol(format!(
            "{} returned no answer (finish reason: {reason}).",
            provider.id()
        )));
    }
    model_reply(text, calls, provider, cut)
}

// ── Wire types ──────────────────────────────────────────────────────────────
// Minimal and tolerant: only the fields the client reads, usage optional, so a
// provider adding response fields never breaks parsing.

#[derive(Deserialize)]
struct ChatResponse {
    /// Absent on some error-shaped 200 replies; then there is no answer.
    #[serde(default)]
    choices: Vec<ChatChoice>,
    #[serde(default)]
    usage: Option<ChatUsage>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatResponseMessage,
    /// `length` when the reply stopped at the token limit.
    #[serde(default)]
    finish_reason: Option<String>,
}

/// A response message. `content` is `null` or absent when a reasoning model
/// spends its whole budget thinking (OpenRouter surfaces this).
#[derive(Deserialize)]
struct ChatResponseMessage {
    #[serde(default)]
    content: Option<String>,
    /// Only on a reply that asks for tool calls.
    #[serde(default)]
    tool_calls: Option<Vec<OpenAiToolCall>>,
}

#[derive(Deserialize)]
struct OpenAiToolCall {
    /// Some compatible servers leave it out or send `null`; [`openai_reply`]
    /// then makes one up.
    #[serde(default)]
    id: Option<String>,
    function: OpenAiFunctionCall,
}

#[derive(Deserialize)]
struct OpenAiFunctionCall {
    name: String,
    /// A JSON-encoded string per the OpenAI API. Some compatible servers send
    /// a plain object instead, so any JSON value is accepted here.
    #[serde(default)]
    arguments: Value,
}

#[derive(Deserialize)]
struct ChatUsage {
    #[serde(default)]
    prompt_tokens: u64,
    #[serde(default)]
    completion_tokens: u64,
    #[serde(default)]
    prompt_tokens_details: Option<PromptTokensDetails>,
}

#[derive(Deserialize)]
struct PromptTokensDetails {
    #[serde(default)]
    cached_tokens: u64,
}

impl ChatResponse {
    fn usage(&self) -> Usage {
        self.usage.as_ref().map_or_else(Usage::default, |u| {
            let cached = u
                .prompt_tokens_details
                .as_ref()
                .map_or(0, |d| d.cached_tokens);
            Usage {
                input: u.prompt_tokens.saturating_sub(cached),
                cached_input: cached,
                output: u.completion_tokens,
            }
        })
    }
}

#[derive(Deserialize)]
struct AnthropicResponse {
    content: Vec<AnthropicContent>,
    /// `max_tokens` when the reply stopped at the token limit.
    #[serde(default)]
    stop_reason: Option<String>,
    #[serde(default)]
    usage: Option<AnthropicUsage>,
}

#[derive(Deserialize)]
struct AnthropicContent {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: String,
    /// `tool_use` blocks only.
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    input: Value,
}

#[derive(Deserialize)]
struct AnthropicUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
}

impl AnthropicResponse {
    fn usage(&self) -> Usage {
        self.usage.as_ref().map_or_else(Usage::default, |u| Usage {
            input: u.input_tokens + u.cache_creation_input_tokens,
            cached_input: u.cache_read_input_tokens,
            output: u.output_tokens,
        })
    }
}

#[derive(Deserialize)]
struct GeminiResponse {
    /// Absent when Gemini blocks the prompt; `prompt_feedback` says why.
    #[serde(default)]
    candidates: Vec<GeminiCandidate>,
    #[serde(rename = "promptFeedback", default)]
    prompt_feedback: Option<GeminiPromptFeedback>,
    #[serde(rename = "usageMetadata", default)]
    usage_metadata: Option<GeminiUsage>,
}

#[derive(Deserialize)]
struct GeminiPromptFeedback {
    #[serde(rename = "blockReason", default)]
    block_reason: Option<String>,
}

#[derive(Deserialize)]
struct GeminiCandidate {
    /// Absent for some finish reasons, such as `SAFETY` or `RECITATION`.
    #[serde(default)]
    content: Option<GeminiCandidateContent>,
    #[serde(rename = "finishReason", default)]
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct GeminiCandidateContent {
    #[serde(default)]
    parts: Vec<GeminiResponsePart>,
}

/// A reply part: text, or a function call.
#[derive(Deserialize)]
struct GeminiResponsePart {
    #[serde(default)]
    text: Option<String>,
    #[serde(rename = "functionCall", default)]
    function_call: Option<GeminiFunctionCall>,
    /// Gemini thinking models sign a `functionCall` part; the signature must go
    /// back on that same part in the next request.
    #[serde(rename = "thoughtSignature", default)]
    thought_signature: Option<String>,
}

#[derive(Deserialize)]
struct GeminiFunctionCall {
    name: String,
    #[serde(default)]
    args: Value,
}

#[derive(Deserialize)]
struct GeminiUsage {
    #[serde(rename = "promptTokenCount", default)]
    prompt_token_count: u64,
    #[serde(rename = "cachedContentTokenCount", default)]
    cached_content_token_count: u64,
    #[serde(rename = "candidatesTokenCount", default)]
    candidates_token_count: u64,
    /// Thinking tokens, billed as output.
    #[serde(rename = "thoughtsTokenCount", default)]
    thoughts_token_count: u64,
}

impl GeminiResponse {
    fn usage(&self) -> Usage {
        self.usage_metadata
            .as_ref()
            .map_or_else(Usage::default, |u| Usage {
                input: u
                    .prompt_token_count
                    .saturating_sub(u.cached_content_token_count),
                cached_input: u.cached_content_token_count,
                output: u.candidates_token_count + u.thoughts_token_count,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// One request the mock provider received.
    struct Seen {
        path: String,
        headers: HashMap<String, String>,
        body: Value,
    }

    type Captured = Arc<Mutex<Option<Seen>>>;

    fn new_captured() -> Captured {
        Arc::new(Mutex::new(None))
    }

    /// Serves `status` and `response` for every request, capturing the last
    /// one. A bare HTTP/1.1 server: the tui has no web framework to lean on.
    async fn mock_provider(status: u16, response: Value, captured: Captured) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let payload = response.to_string();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let captured = captured.clone();
                let payload = payload.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let (head_end, length) = loop {
                        let n = socket.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                            continue;
                        };
                        let head = String::from_utf8_lossy(&buf[..end]).to_lowercase();
                        let length = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        break (end + 4, length);
                    };
                    while buf.len() < head_end + length {
                        let n = socket.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let mut lines = head.lines();
                    let path = lines
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("")
                        .to_string();
                    let headers = lines
                        .filter_map(|l| l.split_once(':'))
                        .map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string()))
                        .collect();
                    let body = serde_json::from_slice(&buf[head_end..head_end + length])
                        .unwrap_or(Value::Null);
                    *captured.lock().unwrap() = Some(Seen {
                        path,
                        headers,
                        body,
                    });
                    let reply = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                        payload.len()
                    );
                    let _ = socket.write_all(reply.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    fn client(wire: Wire, base_url: String) -> ChatClient {
        ChatClient {
            http: reqwest::Client::new(),
            wire,
            provider: Provider::OpenAi,
            base_url,
            model: "test-model".to_string(),
            api_key: "sk-test".to_string(),
        }
    }

    fn openai(base: String) -> ChatClient {
        client(Wire::OpenAiCompat { reasoning: None }, base)
    }

    fn user(text: &str) -> Vec<ChatMessage> {
        vec![ChatMessage::User(text.into())]
    }

    fn spec(name: &'static str, schema: Value) -> ToolSpec {
        ToolSpec {
            name,
            description: "a tool".into(),
            schema,
        }
    }

    fn call(id: &str, name: &str, args: Value) -> ModelToolCall {
        ModelToolCall::new(id, name, args)
    }

    fn signed(id: &str, name: &str, sig: &str) -> ModelToolCall {
        ModelToolCall {
            extra: Some(json!({"thoughtSignature": sig})),
            ..ModelToolCall::new(id, name, json!({}))
        }
    }

    fn search_schema() -> Value {
        json!({"type": "object", "properties": {"query": {"type": "string"}}, "required": ["query"]})
    }

    /// A user question, an assistant turn with text and two calls, both
    /// results: every message shape at once.
    fn transcript() -> Vec<ChatMessage> {
        vec![
            ChatMessage::User("what did I plant?".into()),
            ChatMessage::Assistant {
                text: "Let me look.".into(),
                calls: vec![
                    call("c1", "search", json!({"query": "plant"})),
                    call("c2", "list_date_keys", json!({})),
                ],
            },
            ChatMessage::ToolResult {
                call_id: "c1".into(),
                text: "result one".into(),
            },
            ChatMessage::ToolResult {
                call_id: "c2".into(),
                text: "result two".into(),
            },
        ]
    }

    // ── Wires over HTTP ──────────────────────────────────────────────────────

    #[tokio::test]
    async fn openai_compat_wire_sends_bearer_and_parses_choices() {
        let captured = new_captured();
        let base = mock_provider(
            200,
            json!({
                "choices": [{"message": {"role": "assistant", "content": "the answer"}}],
                "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}
            }),
            captured.clone(),
        )
        .await;
        let (reply, _) = openai(base).chat("SYS", &user("q?"), &[]).await.unwrap();
        assert_eq!(reply, ModelReply::Text("the answer".into()));

        let seen = captured.lock().unwrap().take().unwrap();
        assert_eq!(seen.path, "/chat/completions");
        assert_eq!(seen.headers["authorization"], "Bearer sk-test");
        assert_eq!(seen.body["model"], "test-model");
        assert_eq!(seen.body["messages"][0]["role"], "system");
        assert_eq!(seen.body["messages"][1]["content"], "q?");
        assert!(seen.body.get("max_tokens").is_none());
    }

    #[tokio::test]
    async fn openrouter_wire_sends_reasoning_effort_and_ignores_reasoning_trace() {
        let captured = new_captured();
        let base = mock_provider(
            200,
            json!({"choices": [{"message": {
                "role": "assistant",
                "content": "the answer",
                "reasoning": "thinking out loud"
            }}]}),
            captured.clone(),
        )
        .await;
        let c = client(
            Wire::OpenAiCompat {
                reasoning: Some(ReasoningEffort::High),
            },
            base,
        );
        let (reply, _) = c.chat("S", &user("q?"), &[]).await.unwrap();
        assert_eq!(reply, ModelReply::Text("the answer".into()));
        let seen = captured.lock().unwrap().take().unwrap();
        assert_eq!(seen.body["reasoning"], json!({"effort": "high"}));
    }

    #[tokio::test]
    async fn null_or_missing_content_is_a_clear_error() {
        for message in [
            json!({"role": "assistant", "content": null, "reasoning": "hmm"}),
            json!({"role": "assistant"}),
            json!({"role": "assistant", "content": "  \n"}),
        ] {
            let base = mock_provider(
                200,
                json!({"choices": [{"message": message}]}),
                new_captured(),
            )
            .await;
            let err = openai(base)
                .chat("S", &user("q?"), &[])
                .await
                .expect_err("no content must not be an empty answer");
            assert!(err.to_string().contains("no answer text"), "{err}");
        }
    }

    #[tokio::test]
    async fn null_content_in_one_choice_keeps_the_others() {
        let base = mock_provider(
            200,
            json!({"choices": [
                {"message": {"role": "assistant", "content": null}},
                {"message": {"role": "assistant", "content": "kept"}}
            ]}),
            new_captured(),
        )
        .await;
        let (reply, _) = openai(base).chat("S", &user("q?"), &[]).await.unwrap();
        assert_eq!(reply, ModelReply::Text("kept".into()));
    }

    #[test]
    fn empty_answer_hint_names_reasoning_only_for_openrouter() {
        let empty = || ChatResponse {
            choices: vec![],
            usage: None,
        };
        let or = openai_reply(empty(), Provider::OpenRouter)
            .unwrap_err()
            .to_string();
        assert!(or.contains("`reasoning`"), "{or}");
        let oa = openai_reply(empty(), Provider::OpenAi)
            .unwrap_err()
            .to_string();
        assert!(!oa.contains("reasoning"), "{oa}");
    }

    #[tokio::test]
    async fn anthropic_wire_sends_key_header_and_joins_text_blocks_only() {
        let captured = new_captured();
        let base = mock_provider(
            200,
            json!({"content": [
                {"type": "text", "text": "part one"},
                {"type": "thinking", "text": "ignored"},
                {"type": "text", "text": "part two"}
            ]}),
            captured.clone(),
        )
        .await;
        let (reply, _) = client(Wire::Anthropic, base)
            .chat("S", &user("q?"), &[])
            .await
            .unwrap();
        assert_eq!(reply, ModelReply::Text("part one\npart two".into()));
        let seen = captured.lock().unwrap().take().unwrap();
        assert_eq!(seen.path, "/v1/messages");
        assert_eq!(seen.headers["x-api-key"], "sk-test");
        assert_eq!(seen.headers["anthropic-version"], "2023-06-01");
        assert_eq!(seen.body["max_tokens"], ANTHROPIC_MAX_TOKENS);
    }

    #[tokio::test]
    async fn gemini_wire_sends_key_in_header_and_parses_candidate_parts() {
        let captured = new_captured();
        let base = mock_provider(
            200,
            json!({"candidates": [
                {"content": {"parts": [{"text": "gemini answer"}], "role": "model"}}
            ]}),
            captured.clone(),
        )
        .await;
        let (reply, _) = client(Wire::Gemini, base)
            .chat("S", &user("q?"), &[])
            .await
            .unwrap();
        assert_eq!(reply, ModelReply::Text("gemini answer".into()));
        let seen = captured.lock().unwrap().take().unwrap();
        assert_eq!(seen.path, "/v1beta/models/test-model:generateContent");
        assert!(!seen.headers.contains_key("authorization"));
        assert_eq!(seen.headers["x-goog-api-key"], "sk-test");
        assert_eq!(seen.body["contents"][0]["parts"][0]["text"], "q?");
    }

    #[tokio::test]
    async fn provider_error_carries_status_and_body() {
        let base = mock_provider(401, json!({"error": "bad key"}), new_captured()).await;
        let err = openai(base)
            .chat("S", &user("q?"), &[])
            .await
            .expect_err("401 must surface as an error");
        assert!(
            matches!(&err, LlmError::Status { status: 401, body } if body.contains("bad key")),
            "{err:?}"
        );
        let msg = err.to_string();
        assert!(msg.contains("401") && msg.contains("bad key"), "{msg}");
    }

    #[tokio::test]
    async fn chat_over_http_posts_the_wire_body_and_parses_the_reply() {
        let captured = new_captured();
        let base = mock_provider(
            200,
            json!({"content": [
                {"type": "tool_use", "id": "t1", "name": "search", "input": {"query": "q"}}
            ]}),
            captured.clone(),
        )
        .await;
        let (reply, _) = client(Wire::Anthropic, base)
            .chat("SYS", &user("q"), &[spec("search", search_schema())])
            .await
            .unwrap();
        assert_eq!(
            reply,
            ModelReply::Calls {
                text: String::new(),
                calls: vec![call("t1", "search", json!({"query": "q"}))],
            }
        );
        let seen = captured.lock().unwrap().take().unwrap();
        assert_eq!(seen.body["system"][0]["text"], "SYS");
        assert_eq!(seen.body["tools"][0]["name"], "search");
    }

    #[tokio::test]
    async fn chat_over_http_rejecting_tools_is_tools_unsupported() {
        let base = mock_provider(
            400,
            json!({"error": {"message": "This model does not support tools"}}),
            new_captured(),
        )
        .await;
        let err = openai(base).chat("S", &user("q"), &[]).await.unwrap_err();
        assert!(matches!(err, LlmError::ToolsUnsupported), "{err:?}");
    }

    #[test]
    fn http_400_about_tools_maps_to_tools_unsupported() {
        use reqwest::StatusCode;
        for (status, body) in [
            (
                StatusCode::BAD_REQUEST,
                r#"{"error":"tools is not supported"}"#,
            ),
            (
                StatusCode::NOT_FOUND,
                "No endpoints found that support tool use",
            ),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "unknown field TOOL_CHOICE",
            ),
            (StatusCode::BAD_REQUEST, "Function calling is not enabled"),
        ] {
            let err = chat_api_error(Provider::OpenAi, status, body);
            assert!(
                matches!(err, LlmError::ToolsUnsupported),
                "{status} {body} must map: {err:?}"
            );
        }
        for (status, body) in [
            (StatusCode::BAD_REQUEST, "context length exceeded"),
            (StatusCode::UNAUTHORIZED, "invalid tool key"),
            (StatusCode::INTERNAL_SERVER_ERROR, "tools crashed"),
        ] {
            let err = chat_api_error(Provider::OpenAi, status, body);
            assert!(
                matches!(&err, LlmError::Status { status: s, body: b }
                    if *s == status.as_u16() && b == body),
                "{status} {body} must stay ordinary: {err:?}"
            );
        }
    }

    #[test]
    fn provider_facts_round_trip() {
        for p in Provider::ALL {
            assert_eq!(Provider::parse(p.id()), Some(p));
        }
        assert_eq!(Provider::parse("nope"), None);
        let vars: Vec<&str> = Provider::ALL.iter().map(|p| p.env_var()).collect();
        assert_eq!(
            vars,
            [
                "ANTHROPIC_API_KEY",
                "OPENAI_API_KEY",
                "GEMINI_API_KEY",
                "MISTRAL_API_KEY",
                "OPENROUTER_API_KEY"
            ]
        );
    }

    #[test]
    fn new_maps_providers_to_wires_and_default_urls() {
        let settings = |provider, base_url: Option<&str>| LlmSettings {
            provider,
            model: "m".into(),
            base_url: base_url.map(str::to_string),
            api_key: "k".into(),
            reasoning: Some(ReasoningEffort::Low),
        };
        let cases = [
            (
                Provider::OpenAi,
                None,
                Provider::OpenAi.default_base_url(),
                "openai",
            ),
            (
                Provider::OpenAi,
                Some("http://localhost:11434/v1/"),
                "http://localhost:11434/v1", // trailing slash trimmed
                "openai",
            ),
            (
                Provider::Mistral,
                None,
                Provider::Mistral.default_base_url(),
                "mistral",
            ),
            (
                Provider::Anthropic,
                None,
                Provider::Anthropic.default_base_url(),
                "anthropic",
            ),
            (
                Provider::Gemini,
                None,
                Provider::Gemini.default_base_url(),
                "gemini",
            ),
            (
                Provider::OpenRouter,
                None,
                Provider::OpenRouter.default_base_url(),
                "openrouter",
            ),
            (
                Provider::Anthropic,
                Some("http://proxy.test"),
                "http://proxy.test",
                "anthropic",
            ),
        ];
        for (provider, url, expected, name) in cases {
            let c = ChatClient::new(&settings(provider, url));
            assert_eq!(c.base_url, expected, "{name}");
            assert_eq!(c.provider.id(), name);
            assert_eq!(c.model, "m");
        }
        let wire = |p| ChatClient::new(&settings(p, None)).wire;
        assert!(matches!(wire(Provider::Anthropic), Wire::Anthropic));
        assert!(matches!(wire(Provider::Gemini), Wire::Gemini));
        assert!(matches!(
            wire(Provider::OpenRouter),
            Wire::OpenAiCompat {
                reasoning: Some(ReasoningEffort::Low)
            }
        ));
        for p in [Provider::OpenAi, Provider::Mistral] {
            assert!(
                matches!(wire(p), Wire::OpenAiCompat { reasoning: None }),
                "reasoning is an OpenRouter extension"
            );
        }
    }

    #[test]
    fn gemini_request_carries_the_key_in_a_header_not_the_url() {
        let mut c = client(Wire::Gemini, "https://example.test".into());
        c.api_key = "SECRET-KEY-123".into();
        let request = c.post(&json!({})).build().unwrap();
        let url = request.url().as_str();
        assert!(
            !url.contains("SECRET-KEY-123") && !url.contains("key="),
            "{url}"
        );
        assert_eq!(
            url,
            "https://example.test/v1beta/models/test-model:generateContent"
        );
        assert_eq!(
            request.headers().get("x-goog-api-key").unwrap(),
            "SECRET-KEY-123"
        );
    }

    #[tokio::test]
    async fn gemini_transport_error_does_not_leak_the_key() {
        // A port that was free a moment ago: the connection is refused.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let mut c = client(Wire::Gemini, format!("http://{addr}"));
        c.api_key = "SECRET-KEY-123".into();
        let err = c
            .chat("system", &user("q"), &[])
            .await
            .expect_err("a closed port fails");
        for text in [format!("{err}"), format!("{err:?}"), format!("{err:#}")] {
            assert!(!text.contains("SECRET-KEY-123"), "{text}");
            assert!(!text.contains("key="), "{text}");
            // The connect error's source names the socket address, which is not
            // the URL: no scheme, no path.
            assert!(!text.contains("http://"), "no url: {text}");
        }
        assert!(
            matches!(&err, LlmError::Http(e) if e.url().is_none()),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn transport_errors_carry_no_url_on_any_wire() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        for wire in [
            Wire::OpenAiCompat { reasoning: None },
            Wire::Anthropic,
            Wire::Gemini,
        ] {
            let c = client(wire, format!("http://{addr}/proxy?token=SECRET"));
            let err = c
                .chat("system", &user("q"), &[])
                .await
                .expect_err("a closed port fails");
            for text in [format!("{err}"), format!("{err:?}")] {
                assert!(!text.contains("SECRET"), "{text}");
                assert!(!text.contains("http://"), "no url: {text}");
            }
            assert!(
                matches!(&err, LlmError::Http(e) if e.url().is_none()),
                "{err:?}"
            );
        }
    }

    #[test]
    fn the_connect_timeout_is_short_and_never_above_the_request_timeout() {
        assert_eq!(LLM_CONNECT_TIMEOUT, Duration::from_secs(15));
        assert!(LLM_CONNECT_TIMEOUT < LLM_REQUEST_TIMEOUT);
    }

    #[tokio::test]
    async fn stalled_provider_fails_at_the_request_timeout() {
        // Accepts the connection and never answers.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                held.push(socket);
            }
        });
        let c = openai(format!("http://{addr}")).with_timeout(Duration::from_millis(200));
        let started = std::time::Instant::now();
        let result =
            tokio::time::timeout(Duration::from_secs(5), c.chat("system", &user("q"), &[]))
                .await
                .expect("the request timeout fires before the test's own");
        let err = result.expect_err("a stalled call fails");
        assert!(
            matches!(&err, LlmError::Http(e) if e.is_timeout()),
            "{err:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn llm_settings_debug_redacts_key() {
        let mut s = LlmSettings {
            provider: Provider::OpenAi,
            model: "m".into(),
            base_url: None,
            api_key: "sk-SECRET".into(),
            reasoning: None,
        };
        let text = format!("{s:?} {s:#?}");
        assert!(!text.contains("sk-SECRET"), "{text}");
        assert!(
            text.contains("<redacted>") && text.contains("\"m\""),
            "{text}"
        );
        s.api_key.clear();
        assert!(format!("{s:?}").contains("<empty>"));
    }

    // ── Usage ────────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn openai_usage_is_parsed() {
        let base = mock_provider(
            200,
            json!({
                "choices": [{"message": {"role": "assistant", "content": "ok"}}],
                "usage": {"prompt_tokens": 100, "completion_tokens": 7,
                          "prompt_tokens_details": {"cached_tokens": 64}}
            }),
            new_captured(),
        )
        .await;
        let (_, usage) = openai(base).chat("S", &user("q"), &[]).await.unwrap();
        assert_eq!(
            usage,
            Usage {
                input: 36,
                cached_input: 64,
                output: 7
            }
        );
    }

    #[tokio::test]
    async fn anthropic_usage_is_parsed() {
        let base = mock_provider(
            200,
            json!({
                "content": [{"type": "text", "text": "ok"}],
                "usage": {"input_tokens": 12, "cache_read_input_tokens": 80,
                          "cache_creation_input_tokens": 30, "output_tokens": 9}
            }),
            new_captured(),
        )
        .await;
        let (_, usage) = client(Wire::Anthropic, base)
            .chat("S", &user("q"), &[])
            .await
            .unwrap();
        assert_eq!(
            usage,
            Usage {
                input: 42,
                cached_input: 80,
                output: 9
            }
        );
    }

    #[tokio::test]
    async fn gemini_usage_is_parsed() {
        let base = mock_provider(
            200,
            json!({
                "candidates": [{"content": {"role": "model", "parts": [{"text": "ok"}]}}],
                "usageMetadata": {"promptTokenCount": 50, "cachedContentTokenCount": 20,
                                  "candidatesTokenCount": 4, "thoughtsTokenCount": 6}
            }),
            new_captured(),
        )
        .await;
        let (_, usage) = client(Wire::Gemini, base)
            .chat("S", &user("q"), &[])
            .await
            .unwrap();
        assert_eq!(
            usage,
            Usage {
                input: 30,
                cached_input: 20,
                output: 10
            }
        );
    }

    #[tokio::test]
    async fn missing_usage_is_zeros_and_partial_usage_keeps_what_it_has() {
        let base = mock_provider(
            200,
            json!({"choices": [{"message": {"role": "assistant", "content": "ok"}}]}),
            new_captured(),
        )
        .await;
        let (_, usage) = openai(base).chat("S", &user("q"), &[]).await.unwrap();
        assert_eq!(usage, Usage::default());

        let base = mock_provider(
            200,
            json!({
                "choices": [{"message": {"role": "assistant", "content": "ok"}}],
                "usage": {"prompt_tokens": 3}
            }),
            new_captured(),
        )
        .await;
        let (_, usage) = openai(base).chat("S", &user("q"), &[]).await.unwrap();
        assert_eq!(
            usage,
            Usage {
                input: 3,
                ..Usage::default()
            }
        );
    }

    // ── Request bodies ───────────────────────────────────────────────────────

    #[test]
    fn openai_chat_body_carries_tools_calls_and_tool_results() {
        let body = openai_chat_body(
            "m",
            Some(ReasoningEffort::Low),
            "SYSTEM",
            &transcript(),
            &[spec("search", search_schema())],
        );
        assert_eq!(body["model"], "m");
        assert_eq!(body["reasoning"], json!({"effort": "low"}));
        assert_eq!(
            body["tools"],
            json!([{"type": "function", "function": {
                "name": "search", "description": "a tool", "parameters": search_schema()
            }}])
        );
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs[0], json!({"role": "system", "content": "SYSTEM"}));
        assert_eq!(
            msgs[1],
            json!({"role": "user", "content": "what did I plant?"})
        );
        assert_eq!(msgs[2]["role"], "assistant");
        assert_eq!(msgs[2]["content"], "Let me look.");
        assert_eq!(
            msgs[2]["tool_calls"][0],
            json!({"id": "c1", "type": "function", "function": {
                "name": "search", "arguments": "{\"query\":\"plant\"}"
            }})
        );
        assert_eq!(msgs[2]["tool_calls"][1]["function"]["arguments"], "{}");
        assert_eq!(
            msgs[3],
            json!({"role": "tool", "tool_call_id": "c1", "content": "result one"})
        );
        assert_eq!(
            msgs[4],
            json!({"role": "tool", "tool_call_id": "c2", "content": "result two"})
        );
        assert!(body.get("max_tokens").is_none());
    }

    #[test]
    fn openai_chat_body_without_reasoning_or_tools_omits_both() {
        let body = openai_chat_body("m", None, "S", &user("q"), &[]);
        assert!(body.get("reasoning").is_none());
        assert!(body.get("tools").is_none());
    }

    #[test]
    fn openai_chat_body_sends_a_malformed_call_back_as_its_raw_text() {
        let msgs = vec![ChatMessage::Assistant {
            text: String::new(),
            calls: vec![call("x", "search", json!("{\"query\": oops"))],
        }];
        let body = openai_chat_body("m", None, "S", &msgs, &[]);
        assert_eq!(
            body["messages"][1]["tool_calls"][0]["function"]["arguments"],
            "{\"query\": oops"
        );
        assert_eq!(body["messages"][1]["content"], Value::Null);
    }

    #[test]
    fn anthropic_chat_body_has_input_schema_tool_use_and_tool_result_blocks() {
        let mut msgs = transcript();
        msgs.push(ChatMessage::User("and then?".into()));
        let body = anthropic_chat_body("m", "SYSTEM", &msgs, &[spec("search", search_schema())]);
        assert_eq!(body["model"], "m");
        assert_eq!(body["max_tokens"], ANTHROPIC_MAX_TOKENS);
        assert_eq!(
            body["system"],
            json!([{"type": "text", "text": "SYSTEM", "cache_control": {"type": "ephemeral"}}])
        );
        assert_eq!(
            body["tools"],
            json!([{"name": "search", "description": "a tool", "input_schema": search_schema(),
                    "cache_control": {"type": "ephemeral"}}])
        );
        let m = body["messages"].as_array().unwrap();
        assert_eq!(
            m.len(),
            3,
            "user, assistant, user(results + follow-up): {m:?}"
        );
        assert_eq!(
            m[0],
            json!({"role": "user", "content": [{"type": "text", "text": "what did I plant?"}]})
        );
        assert_eq!(
            m[1],
            json!({"role": "assistant", "content": [
                {"type": "text", "text": "Let me look."},
                {"type": "tool_use", "id": "c1", "name": "search", "input": {"query": "plant"}},
                {"type": "tool_use", "id": "c2", "name": "list_date_keys", "input": {}}
            ]})
        );
        assert_eq!(
            m[2],
            json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "c1", "content": "result one"},
                {"type": "tool_result", "tool_use_id": "c2", "content": "result two"},
                {"type": "text", "text": "and then?", "cache_control": {"type": "ephemeral"}}
            ]})
        );
    }

    #[test]
    fn anthropic_chat_body_marks_the_cache_breakpoints() {
        let tools = [
            spec("search", search_schema()),
            spec("list_date_keys", json!({})),
        ];
        let body = anthropic_chat_body("m", "S", &transcript(), &tools);
        let breakpoint = json!({"type": "ephemeral"});
        // The system prompt: it comes after the tools in the cache prefix, so
        // this one caches the tools and the vault context for the next
        // question.
        assert_eq!(body["system"][0]["cache_control"], breakpoint);
        // Anthropic accepts at most 4 breakpoints in one request.
        let count = body.to_string().matches("\"cache_control\"").count();
        assert_eq!(count, 3, "{body}");
        // The last tool definition, and no other.
        assert!(body["tools"][0].get("cache_control").is_none());
        assert_eq!(body["tools"][1]["cache_control"], breakpoint);
        // The last block of the last message, and no other block.
        let m = body["messages"].as_array().unwrap();
        let blocks: Vec<&Value> = m
            .iter()
            .flat_map(|msg| msg["content"].as_array().unwrap())
            .collect();
        let marked: Vec<&&Value> = blocks
            .iter()
            .filter(|b| b.get("cache_control").is_some())
            .collect();
        assert_eq!(marked.len(), 1, "{blocks:?}");
        let last = m.last().unwrap()["content"]
            .as_array()
            .unwrap()
            .last()
            .unwrap();
        assert_eq!(last["cache_control"], breakpoint);
        assert_eq!(last["type"], "tool_result");
        // No tools: no tools key and still the message breakpoint.
        let body = anthropic_chat_body("m", "S", &user("q"), &[]);
        assert!(body.get("tools").is_none());
        assert_eq!(body["system"][0]["cache_control"], breakpoint);
        assert_eq!(
            body["messages"][0]["content"][0]["cache_control"],
            breakpoint
        );
    }

    #[test]
    fn gemini_chat_body_has_function_declarations_calls_and_named_responses() {
        let body =
            gemini_chat_body("SYSTEM", &transcript(), &[spec("search", search_schema())]).unwrap();
        assert_eq!(
            body["systemInstruction"],
            json!({"parts": [{"text": "SYSTEM"}]})
        );
        assert_eq!(
            body["tools"],
            json!([{"functionDeclarations": [
                {"name": "search", "description": "a tool", "parameters": search_schema()}
            ]}])
        );
        let c = body["contents"].as_array().unwrap();
        assert_eq!(c.len(), 3, "{c:?}");
        assert_eq!(
            c[0],
            json!({"role": "user", "parts": [{"text": "what did I plant?"}]})
        );
        assert_eq!(
            c[1],
            json!({"role": "model", "parts": [
                {"text": "Let me look."},
                {"functionCall": {"name": "search", "args": {"query": "plant"}}},
                {"functionCall": {"name": "list_date_keys", "args": {}}}
            ]})
        );
        assert_eq!(
            c[2],
            json!({"role": "user", "parts": [
                {"functionResponse": {"name": "search", "response": {"content": "result one"}}},
                {"functionResponse": {"name": "list_date_keys", "response": {"content": "result two"}}}
            ]})
        );
    }

    #[test]
    fn gemini_chat_body_omits_parameters_of_a_tool_without_arguments() {
        let specs = [
            spec(
                "list_date_keys",
                json!({"type": "object", "properties": {}}),
            ),
            spec("search", search_schema()),
        ];
        let body = gemini_chat_body("S", &user("q"), &specs).unwrap();
        let decls = body["tools"][0]["functionDeclarations"].as_array().unwrap();
        assert!(decls[0].get("parameters").is_none(), "{}", decls[0]);
        assert_eq!(decls[1]["parameters"]["type"], "object");
    }

    #[test]
    fn gemini_tool_result_names_follow_the_latest_assistant_turn() {
        // Gemini ids repeat across replies (`call_0` each time), so a result
        // takes its name from the turn just before it, not an earlier one.
        let msgs = vec![
            ChatMessage::User("q".into()),
            ChatMessage::Assistant {
                text: String::new(),
                calls: vec![call("call_0", "search", json!({"query": "a"}))],
            },
            ChatMessage::ToolResult {
                call_id: "call_0".into(),
                text: "r1".into(),
            },
            ChatMessage::Assistant {
                text: String::new(),
                calls: vec![call("call_0", "read_note", json!({"path": "a.md"}))],
            },
            ChatMessage::ToolResult {
                call_id: "call_0".into(),
                text: "r2".into(),
            },
        ];
        let body = gemini_chat_body("S", &msgs, &[]).unwrap();
        assert_eq!(
            body["contents"][2]["parts"][0]["functionResponse"]["name"],
            "search"
        );
        assert_eq!(
            body["contents"][4]["parts"][0]["functionResponse"]["name"],
            "read_note"
        );
        assert!(body.get("tools").is_none());
    }

    #[test]
    fn gemini_result_without_a_matching_call_is_a_protocol_error() {
        let msgs = vec![ChatMessage::ToolResult {
            call_id: "nope".into(),
            text: "r".into(),
        }];
        let err = gemini_chat_body("S", &msgs, &[]).unwrap_err();
        assert!(matches!(err, LlmError::Protocol(_)), "{err:?}");
    }

    #[test]
    fn gemini_schema_strips_rejected_keywords_at_every_level() {
        let schema = json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "object",
            "additionalProperties": false,
            "properties": {
                // A property NAMED like a keyword is a property, not a keyword.
                "additionalProperties": {"type": "string"},
                "nested": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {"x": {"type": "string"}}
                },
                "tags": {"type": "array", "items": {"type": "object", "additionalProperties": false}}
            },
            "required": ["nested"]
        });
        assert_eq!(
            gemini_schema(&schema),
            json!({
                "type": "object",
                "properties": {
                    "additionalProperties": {"type": "string"},
                    "nested": {"type": "object", "properties": {"x": {"type": "string"}}},
                    "tags": {"type": "array", "items": {"type": "object"}}
                },
                "required": ["nested"]
            })
        );
        let body = gemini_chat_body("S", &[], &[spec("t", schema)]).unwrap();
        assert!(
            !body["tools"][0]["functionDeclarations"][0]["parameters"]
                .to_string()
                .contains("\"additionalProperties\":false"),
            "the body sends the stripped schema"
        );
    }

    // ── Replies ──────────────────────────────────────────────────────────────

    #[test]
    fn openai_reply_with_calls_parses_arguments_and_keeps_text() {
        let response: ChatResponse = serde_json::from_value(json!({
            "choices": [{"message": {
                "role": "assistant",
                "content": "Searching.",
                "tool_calls": [
                    {"id": "call_a", "type": "function",
                     "function": {"name": "search", "arguments": "{\"query\":\"rosemary\"}"}},
                    {"id": "call_b", "type": "function",
                     "function": {"name": "list_date_keys", "arguments": "{}"}}
                ]
            }}]
        }))
        .unwrap();
        assert_eq!(
            openai_reply(response, Provider::OpenAi).unwrap(),
            ModelReply::Calls {
                text: "Searching.".into(),
                calls: vec![
                    call("call_a", "search", json!({"query": "rosemary"})),
                    call("call_b", "list_date_keys", json!({})),
                ],
            }
        );
    }

    #[test]
    fn openai_reply_text_only_is_text_and_blank_is_the_no_answer_error() {
        let text: ChatResponse = serde_json::from_value(json!({
            "choices": [{"message": {"role": "assistant", "content": "the answer"}}]
        }))
        .unwrap();
        assert_eq!(
            openai_reply(text, Provider::OpenAi).unwrap(),
            ModelReply::Text("the answer".into())
        );
        let blank: ChatResponse = serde_json::from_value(json!({
            "choices": [{"message": {"role": "assistant", "content": null}}]
        }))
        .unwrap();
        let err = openai_reply(blank, Provider::OpenAi)
            .unwrap_err()
            .to_string();
        assert!(err.contains("no answer text"), "{err}");
    }

    fn reply_args(arguments: Value) -> Value {
        let response: ChatResponse = serde_json::from_value(json!({
            "choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "x", "type": "function",
                 "function": {"name": "list_date_keys", "arguments": arguments}}
            ]}}]
        }))
        .unwrap();
        let ModelReply::Calls { calls, .. } = openai_reply(response, Provider::OpenAi).unwrap()
        else {
            panic!("no calls");
        };
        calls[0].args.clone()
    }

    #[test]
    fn openai_reply_with_malformed_arguments_keeps_the_raw_string() {
        assert_eq!(
            reply_args(json!("{\"query\": oops")),
            json!("{\"query\": oops")
        );
        assert_eq!(reply_args(json!(" oops ")), json!(" oops "));
        assert_eq!(reply_args(json!("{}")), json!({}));
    }

    #[test]
    fn openai_reply_with_blank_or_null_arguments_has_no_arguments() {
        assert_eq!(reply_args(json!("")), json!({}));
        assert_eq!(reply_args(json!("  \n\t ")), json!({}));
        assert_eq!(reply_args(Value::Null), json!({}));
        assert_eq!(reply_args(json!("null")), json!({}));
    }

    #[test]
    fn openai_reply_synthesizes_a_missing_or_null_call_id() {
        let response: ChatResponse = serde_json::from_value(json!({
            "choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
                {"type": "function", "function": {"name": "search", "arguments": "{}"}},
                {"id": null, "type": "function", "function": {"name": "list_date_keys", "arguments": "{}"}},
                {"id": "", "type": "function", "function": {"name": "read_note", "arguments": "{}"}},
                {"id": "kept", "type": "function", "function": {"name": "related_notes", "arguments": "{}"}}
            ]}}]
        }))
        .unwrap();
        let ModelReply::Calls { calls, .. } = openai_reply(response, Provider::OpenAi).unwrap()
        else {
            panic!("calls expected");
        };
        let ids: Vec<&str> = calls.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["call_0", "call_1", "call_2", "kept"]);
    }

    #[test]
    fn anthropic_reply_parses_tool_use_blocks_and_text() {
        let response: AnthropicResponse = serde_json::from_value(json!({
            "content": [
                {"type": "text", "text": "Let me check."},
                {"type": "tool_use", "id": "toolu_1", "name": "search", "input": {"query": "x"}}
            ],
            "stop_reason": "tool_use"
        }))
        .unwrap();
        assert_eq!(
            anthropic_reply(response, Provider::OpenAi).unwrap(),
            ModelReply::Calls {
                text: "Let me check.".into(),
                calls: vec![call("toolu_1", "search", json!({"query": "x"}))],
            }
        );
        let text: AnthropicResponse = serde_json::from_value(json!({
            "content": [{"type": "text", "text": "a"}, {"type": "text", "text": "b"}]
        }))
        .unwrap();
        assert_eq!(
            anthropic_reply(text, Provider::OpenAi).unwrap(),
            ModelReply::Text("a\nb".into())
        );
        let blank: AnthropicResponse =
            serde_json::from_value(json!({"content": [{"type": "text", "text": " "}]})).unwrap();
        let err = anthropic_reply(blank, Provider::OpenAi)
            .unwrap_err()
            .to_string();
        assert!(err.contains("no answer text"), "{err}");
    }

    #[test]
    fn gemini_reply_synthesizes_call_ids_in_order() {
        let response: GeminiResponse = serde_json::from_value(json!({
            "candidates": [{"content": {"role": "model", "parts": [
                {"text": "Looking."},
                {"functionCall": {"name": "search", "args": {"query": "a"}}},
                {"functionCall": {"name": "list_date_keys", "args": {}}}
            ]}}]
        }))
        .unwrap();
        assert_eq!(
            gemini_reply(response, Provider::OpenAi).unwrap(),
            ModelReply::Calls {
                text: "Looking.".into(),
                calls: vec![
                    call("call_0", "search", json!({"query": "a"})),
                    call("call_1", "list_date_keys", json!({})),
                ],
            }
        );
        let blank: GeminiResponse =
            serde_json::from_value(json!({"candidates": [{"content": {"parts": []}}]})).unwrap();
        let err = gemini_reply(blank, Provider::OpenAi)
            .unwrap_err()
            .to_string();
        assert!(err.contains("no answer text"), "{err}");
    }

    #[test]
    fn a_blocked_gemini_prompt_names_the_reason() {
        let response: GeminiResponse = serde_json::from_value(json!({
            "promptFeedback": {"blockReason": "SAFETY"}
        }))
        .unwrap();
        let err = gemini_reply(response, Provider::Gemini)
            .unwrap_err()
            .to_string();
        assert!(err.contains("blocked") && err.contains("SAFETY"), "{err}");
    }

    #[test]
    fn a_gemini_candidate_without_content_names_the_finish_reason() {
        let response: GeminiResponse = serde_json::from_value(json!({
            "candidates": [{"finishReason": "RECITATION"}]
        }))
        .unwrap();
        let err = gemini_reply(response, Provider::Gemini)
            .unwrap_err()
            .to_string();
        assert!(err.contains("RECITATION"), "{err}");
        assert!(!err.contains("decoding"), "{err}");
    }

    /// A reply cut at the length limit says so on every wire: a text
    /// answer ends with the notice, and the last call is marked cut.
    #[test]
    fn a_reply_cut_at_the_length_limit_is_marked() {
        let cut_text = |reply: Result<ModelReply, LlmError>| match reply.unwrap() {
            ModelReply::Text(text) => text,
            other => panic!("{other:?}"),
        };
        let cut_calls = |reply: Result<ModelReply, LlmError>| match reply.unwrap() {
            ModelReply::Calls { calls, .. } => calls.iter().map(|c| c.cut).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };

        let openai = |reason: &str, calls: Value| -> ChatResponse {
            serde_json::from_value(json!({"choices": [{
                "message": {"content": "Half an ans", "tool_calls": calls},
                "finish_reason": reason
            }]}))
            .unwrap()
        };
        let text = cut_text(openai_reply(
            openai("length", json!(null)),
            Provider::OpenAi,
        ));
        assert!(
            text.starts_with("Half an ans") && text.ends_with(CUT_NOTICE),
            "{text}"
        );
        let text = cut_text(openai_reply(openai("stop", json!(null)), Provider::OpenAi));
        assert_eq!(text, "Half an ans");
        let two = json!([
            {"id": "a", "function": {"name": "search", "arguments": "{}"}},
            {"id": "b", "function": {"name": "search", "arguments": "{\"qu"}}
        ]);
        assert_eq!(
            cut_calls(openai_reply(openai("length", two), Provider::OpenAi)),
            [false, true]
        );

        let anthropic = |stop: &str, content: Value| -> AnthropicResponse {
            serde_json::from_value(json!({"content": content, "stop_reason": stop})).unwrap()
        };
        let text = json!([{"type": "text", "text": "Half"}]);
        assert!(
            cut_text(anthropic_reply(
                anthropic("max_tokens", text.clone()),
                Provider::Anthropic
            ))
            .ends_with(CUT_NOTICE)
        );
        assert_eq!(
            cut_text(anthropic_reply(
                anthropic("end_turn", text),
                Provider::Anthropic
            )),
            "Half"
        );
        let call = json!([{"type": "tool_use", "id": "t", "name": "search", "input": {}}]);
        assert_eq!(
            cut_calls(anthropic_reply(
                anthropic("max_tokens", call),
                Provider::Anthropic
            )),
            [true]
        );

        let gemini = |reason: &str, parts: Value| -> GeminiResponse {
            serde_json::from_value(json!({"candidates": [{
                "content": {"role": "model", "parts": parts},
                "finishReason": reason
            }]}))
            .unwrap()
        };
        let text = json!([{"text": "Half"}]);
        assert!(
            cut_text(gemini_reply(gemini("MAX_TOKENS", text), Provider::Gemini))
                .ends_with(CUT_NOTICE)
        );
        let call = json!([{"functionCall": {"name": "search", "args": {}}}]);
        assert_eq!(
            cut_calls(gemini_reply(gemini("MAX_TOKENS", call), Provider::Gemini)),
            [true]
        );
    }

    #[test]
    fn a_chat_reply_without_choices_is_no_answer() {
        let response: ChatResponse = serde_json::from_value(json!({})).unwrap();
        let err = openai_reply(response, Provider::OpenAi)
            .unwrap_err()
            .to_string();
        assert!(err.contains("no answer text"), "{err}");
    }

    #[test]
    fn gemini_reply_keeps_each_parts_thought_signature_in_extra() {
        let response: GeminiResponse = serde_json::from_value(json!({
            "candidates": [{"content": {"role": "model", "parts": [
                {"functionCall": {"name": "search", "args": {}}, "thoughtSignature": "SIG_A"},
                {"functionCall": {"name": "list_date_keys", "args": {}}}
            ]}}]
        }))
        .unwrap();
        assert_eq!(
            gemini_reply(response, Provider::OpenAi).unwrap(),
            ModelReply::Calls {
                text: String::new(),
                calls: vec![
                    signed("call_0", "search", "SIG_A"),
                    call("call_1", "list_date_keys", json!({})),
                ],
            }
        );
    }

    #[test]
    fn gemini_chat_body_sends_the_signature_only_on_the_part_that_had_one() {
        let msgs = vec![
            ChatMessage::User("q".into()),
            ChatMessage::Assistant {
                text: String::new(),
                calls: vec![
                    signed("call_0", "search", "SIG_A"),
                    call("call_1", "list_date_keys", json!({})),
                ],
            },
        ];
        let body = gemini_chat_body("S", &msgs, &[]).unwrap();
        assert_eq!(
            body["contents"][1]["parts"],
            json!([
                {"functionCall": {"name": "search", "args": {}}, "thoughtSignature": "SIG_A"},
                {"functionCall": {"name": "list_date_keys", "args": {}}}
            ])
        );
    }

    #[test]
    fn openai_and_anthropic_ignore_extra() {
        let msgs = vec![ChatMessage::Assistant {
            text: String::new(),
            calls: vec![signed("c1", "search", "SIG_A")],
        }];
        let openai = openai_chat_body("m", None, "S", &msgs, &[]).to_string();
        let anthropic = anthropic_chat_body("m", "S", &msgs, &[]).to_string();
        for body in [openai, anthropic] {
            assert!(
                !body.contains("SIG_A") && !body.contains("thoughtSignature"),
                "{body}"
            );
        }
    }
}
