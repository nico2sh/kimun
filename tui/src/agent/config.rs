//! The per-machine LLM configuration: `llm.toml` next to `config.toml`.
//!
//! It is its own file, not a section of `config.toml`, because it holds an API
//! key: it is written with mode 0600 and is never part of anything a user
//! shares or syncs. An environment variable for the configured provider
//! overrides the key in the file.

use kimun_core::system::{self, SystemPath};
use serde::{Deserialize, Serialize};

use super::llm::{LlmSettings, Provider, ReasoningEffort};

const FILE_NAME: &str = "llm.toml";

/// Why `llm.toml` could not be loaded or saved. Every message names the file.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {path}: {message}")]
    Read { path: String, message: String },
    #[error("invalid {path}: {message}")]
    Invalid { path: String, message: String },
    #[error("cannot write {path}: {message}")]
    Write { path: String, message: String },
}

/// The on-disk shape. Holds the key, so `Debug` redacts it.
#[derive(Serialize, Deserialize)]
struct LlmFile {
    provider: String,
    model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_url: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    api_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reasoning: Option<ReasoningEffort>,
    /// Folder of a Model2Vec model for the optional embeddings (build feature
    /// `embeddings`). Kept on every save, whether or not this build reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    embedding_model_path: Option<String>,
}

impl std::fmt::Debug for LlmFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let key = if self.api_key.is_empty() {
            "<empty>"
        } else {
            "<redacted>"
        };
        f.debug_struct("LlmFile")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("api_key", &key)
            .field("reasoning", &self.reasoning)
            .field("embedding_model_path", &self.embedding_model_path)
            .finish()
    }
}

/// Where `llm.toml` lives: in kimün's app directory, beside `config.toml`.
/// The directory (and its debug/release name) belongs to `kimun_core::system`.
pub fn llm_config_path() -> Result<SystemPath, system::SystemError> {
    system::ensure_app_dir().map(|dir| dir.join(FILE_NAME))
}

fn path_error(e: system::SystemError) -> ConfigError {
    ConfigError::Read {
        path: FILE_NAME.to_string(),
        message: e.to_string(),
    }
}

/// The settings for this machine. `None` whenever there is no `llm.toml`,
/// even when a provider's key is set in the environment: the file names the
/// provider and the model, and the environment key only overrides its
/// `api_key`.
pub fn load_llm_settings() -> Result<Option<LlmSettings>, ConfigError> {
    load_settings_at(&llm_config_path().map_err(path_error)?)
}

/// [`load_llm_settings`] for the file at `path`.
pub fn load_settings_at(path: &SystemPath) -> Result<Option<LlmSettings>, ConfigError> {
    load_from(path, &|name| std::env::var(name).ok())
}

/// The `embedding_model_path` key of `llm.toml`: the folder of the Model2Vec
/// model the optional embeddings load. `None` when the file or the key is
/// missing or empty.
#[cfg(feature = "embeddings")]
pub fn load_embedding_model_path() -> Result<Option<SystemPath>, ConfigError> {
    let path = llm_config_path().map_err(path_error)?;
    let Some(file) = read_raw(&path)? else {
        return Ok(None);
    };
    let Some(folder) = file.embedding_model_path.filter(|p| !p.trim().is_empty()) else {
        return Ok(None);
    };
    let invalid = |e: system::SystemError| ConfigError::Invalid {
        path: path.as_path().display().to_string(),
        message: format!("embedding_model_path: {e}"),
    };
    match system::home_relative(folder.trim()) {
        Some(rest) => system::home().map(|home| home.join(rest)),
        None => SystemPath::try_absolute(folder.trim()),
    }
    .map(Some)
    .map_err(invalid)
}

/// Writes `settings` to `llm.toml`, readable by this user only.
pub fn save_llm_settings(settings: &LlmSettings) -> Result<(), ConfigError> {
    save_to(&write_path()?, settings)
}

fn save_to(path: &SystemPath, settings: &LlmSettings) -> Result<(), ConfigError> {
    let embedding_model_path = read_raw(path)
        .ok()
        .flatten()
        .and_then(|f| f.embedding_model_path);
    let file = LlmFile {
        provider: settings.provider.id().to_string(),
        model: settings.model.clone(),
        base_url: settings.base_url.clone(),
        api_key: settings.api_key.clone(),
        reasoning: settings.reasoning,
        embedding_model_path,
    };
    write_raw(path, &file)
}

/// Describes a parse failure by line, column and the parser's own message.
/// Never `e.to_string()`: that prints the offending source line, which here
/// can be the API key.
fn parse_message(text: &str, e: &toml::de::Error) -> String {
    let at = match e.span() {
        Some(span) => {
            let before = &text[..span.start.min(text.len())];
            let line = before.matches('\n').count() + 1;
            let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
            format!("line {line}, column {col}: ")
        }
        None => String::new(),
    };
    format!("{at}{}", e.message())
}

/// `env` looks a variable up; injected so tests never touch the real
/// environment.
fn load_from(
    path: &SystemPath,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<LlmSettings>, ConfigError> {
    let shown = path.as_path().display().to_string();
    let Some(file) = read_raw(path)? else {
        return Ok(None);
    };
    let provider = Provider::parse(&file.provider).ok_or_else(|| ConfigError::Invalid {
        path: shown.clone(),
        message: format!(
            "unknown provider \"{}\" (expected anthropic, openai, gemini, mistral or openrouter)",
            file.provider
        ),
    })?;
    let base_url = file.base_url.filter(|u| !u.trim().is_empty());
    // The provider's variable holds a key for the provider's own host. With
    // a base URL the requests go to another host, so only the file's key,
    // which a base URL change clears, may go there.
    let custom_host = is_other_host(provider, base_url.as_deref());
    let from_env = if custom_host {
        None
    } else {
        env(provider.env_var()).filter(|k| !k.is_empty())
    };
    let api_key = from_env.unwrap_or(file.api_key);
    if api_key.is_empty() && !(provider == Provider::OpenAi && custom_host) {
        let message = if custom_host {
            "no API key: set it with `kimun llm key` (with a base URL, the \
             environment variable is not used)"
                .to_string()
        } else {
            format!(
                "no API key: set it with `kimun llm key`, or the {} environment variable",
                provider.env_var()
            )
        };
        return Err(ConfigError::Invalid {
            path: shown,
            message,
        });
    }
    Ok(Some(LlmSettings {
        provider,
        model: file.model,
        base_url,
        api_key,
        reasoning: file.reasoning,
    }))
}

// ── The file without its key ────────────────────────────────────────────────
//
// What the Preferences rows and `kimun llm` read and write. The key is never
// part of it: only whether the file has one, and where the key in effect
// comes from.

/// Where the key for the configured provider comes from. Never the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    /// `api_key` in `llm.toml`.
    File,
    /// This environment variable, which overrides the file.
    Env(&'static str),
    /// Neither.
    NotSet,
}

impl KeySource {
    /// `key: from file`, `key: from ANTHROPIC_API_KEY` or `key: not set`.
    pub fn label(self) -> String {
        match self {
            KeySource::File => "key: from file".to_string(),
            KeySource::Env(var) => format!("key: from {var}"),
            KeySource::NotSet => "key: not set".to_string(),
        }
    }
}

/// The fields of `llm.toml` a person edits, the key left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmFields {
    pub provider: Provider,
    pub model: String,
    pub base_url: Option<String>,
}

/// What `llm.toml` holds, without the key: its fields and whether it has a
/// key of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmFileView {
    pub fields: LlmFields,
    pub has_file_key: bool,
}

impl LlmFileView {
    /// Where the key comes from, with `env` looking a variable up. The
    /// provider's variable wins over the file, as when Ask loads it, except
    /// with a base URL: the variable is then never sent, so it is not the
    /// source.
    pub fn key_source_with(&self, env: &dyn Fn(&str) -> Option<String>) -> KeySource {
        let var = self.fields.provider.env_var();
        let custom_host = is_other_host(self.fields.provider, self.fields.base_url.as_deref());
        if !custom_host && env(var).is_some_and(|k| !k.is_empty()) {
            KeySource::Env(var)
        } else if self.has_file_key {
            KeySource::File
        } else {
            KeySource::NotSet
        }
    }

    /// [`Self::key_source_with`] the process environment.
    pub fn key_source(&self) -> KeySource {
        self.key_source_with(&|name| std::env::var(name).ok())
    }
}

/// The real path, or the error a write reports.
fn write_path() -> Result<SystemPath, ConfigError> {
    llm_config_path().map_err(|e| ConfigError::Write {
        path: FILE_NAME.to_string(),
        message: e.to_string(),
    })
}

/// The raw file at `path`, `None` when there is none. A file that does not
/// parse is an error: it is never written over, since it may hold the key.
fn read_raw(path: &SystemPath) -> Result<Option<LlmFile>, ConfigError> {
    let shown = path.as_path().display().to_string();
    let text = match std::fs::read_to_string(path.as_path()) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(ConfigError::Read {
                path: shown,
                message: e.to_string(),
            });
        }
    };
    toml::from_str(&text)
        .map(Some)
        .map_err(|e| ConfigError::Invalid {
            path: shown,
            message: parse_message(&text, &e),
        })
}

fn write_raw(path: &SystemPath, file: &LlmFile) -> Result<(), ConfigError> {
    let shown = path.as_path().display().to_string();
    let text = toml::to_string(file).map_err(|e| ConfigError::Write {
        path: shown.clone(),
        message: e.to_string(),
    })?;
    system::write_private_file(path, &text).map_err(|e| ConfigError::Write {
        path: shown,
        message: e.to_string(),
    })
}

/// `llm.toml` without its key; `None` when there is no file.
pub fn load_llm_file() -> Result<Option<LlmFileView>, ConfigError> {
    load_file_at(&llm_config_path().map_err(path_error)?)
}

/// [`load_llm_file`] for the file at `path`.
pub fn load_file_at(path: &SystemPath) -> Result<Option<LlmFileView>, ConfigError> {
    let Some(file) = read_raw(path)? else {
        return Ok(None);
    };
    let provider = Provider::parse(&file.provider).ok_or_else(|| ConfigError::Invalid {
        path: path.as_path().display().to_string(),
        message: format!(
            "unknown provider \"{}\" (expected anthropic, openai, gemini, mistral or openrouter)",
            file.provider
        ),
    })?;
    Ok(Some(LlmFileView {
        fields: LlmFields {
            provider,
            model: file.model,
            base_url: file.base_url.filter(|u| !u.trim().is_empty()),
        },
        has_file_key: !file.api_key.is_empty(),
    }))
}

/// Writes `fields` to `llm.toml`. The reasoning effort already in the file is
/// kept. The stored key belongs to one endpoint, the provider together with
/// its base URL: if either changes, the key is dropped, so a key never goes to
/// another vendor or host. A change of the model keeps it. The environment key
/// is not stored, so this rule does not touch it.
pub fn save_llm_fields(fields: &LlmFields) -> Result<(), ConfigError> {
    save_fields_at(&write_path()?, fields)
}

/// Whether `old` and `new` name the same endpoint: the same provider and the
/// same base URL, compared after trimming spaces and one trailing `/`. A
/// missing base URL equals an empty one. The model plays no part.
pub fn same_endpoint(old: &LlmFields, new: &LlmFields) -> bool {
    old.provider == new.provider
        && normal_url(old.base_url.as_deref()) == normal_url(new.base_url.as_deref())
}

/// `url` trimmed and without one trailing `/`; empty for none.
fn normal_url(url: Option<&str>) -> &str {
    let url = url.unwrap_or("").trim();
    url.strip_suffix('/').unwrap_or(url)
}

/// Whether `base_url` sends the requests to a host other than `provider`'s
/// own: it is set, and it is not [`Provider::default_base_url`].
pub(crate) fn is_other_host(provider: Provider, base_url: Option<&str>) -> bool {
    let url = normal_url(base_url);
    !url.is_empty() && url != normal_url(Some(provider.default_base_url()))
}

/// [`save_llm_fields`] for the file at `path`: the stored key stays only while
/// [`same_endpoint`] holds for the file's provider and base URL.
pub fn save_fields_at(path: &SystemPath, fields: &LlmFields) -> Result<(), ConfigError> {
    save_fields_and_key_at(path, fields, &KeyChange::Keep)
}

/// What one save does with the stored key.
#[derive(Clone, PartialEq, Eq)]
pub enum KeyChange {
    /// Leave the key as the endpoint rule of [`save_fields_at`] has it.
    Keep,
    /// Store this key, trimmed, whatever the endpoint. Only spaces count as no
    /// key typed, so it acts as `Keep`.
    Set(String),
    /// Store no key.
    Remove,
}

impl std::fmt::Debug for KeyChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyChange::Keep => f.write_str("Keep"),
            KeyChange::Set(_) => f.write_str("Set(<redacted>)"),
            KeyChange::Remove => f.write_str("Remove"),
        }
    }
}

/// Writes `fields` and the key change in one write of the file at `path`. The
/// file is created when it does not exist. The reasoning effort and the
/// embedding model path already in it are kept. A file that does not parse is
/// an error and is not written over.
pub fn save_fields_and_key_at(
    path: &SystemPath,
    fields: &LlmFields,
    key: &KeyChange,
) -> Result<(), ConfigError> {
    let old = read_raw(path)?;
    let (kept_key, reasoning, embedding_model_path) =
        old.map_or((String::new(), None, None), |f| {
            let same = Provider::parse(&f.provider).is_some_and(|provider| {
                let old_fields = LlmFields {
                    provider,
                    model: String::new(),
                    base_url: f.base_url.clone(),
                };
                same_endpoint(&old_fields, fields)
            });
            let api_key = if same { f.api_key } else { String::new() };
            (api_key, f.reasoning, f.embedding_model_path)
        });
    let api_key = match key {
        KeyChange::Set(typed) if !typed.trim().is_empty() => typed.trim().to_string(),
        KeyChange::Remove => String::new(),
        KeyChange::Keep | KeyChange::Set(_) => kept_key,
    };
    write_raw(
        path,
        &LlmFile {
            provider: fields.provider.id().to_string(),
            model: fields.model.clone(),
            base_url: fields.base_url.clone(),
            api_key,
            reasoning,
            embedding_model_path,
        },
    )
}

/// Sets the key in `llm.toml`; an empty `key` removes it. The file must
/// exist: the provider and model come first (`kimun llm set`).
pub fn set_llm_key(key: &str) -> Result<(), ConfigError> {
    set_key_at(&write_path()?, key)
}

/// [`set_llm_key`] for the file at `path`.
pub fn set_key_at(path: &SystemPath, key: &str) -> Result<(), ConfigError> {
    let Some(mut file) = read_raw(path)? else {
        return Err(ConfigError::Write {
            path: path.as_path().display().to_string(),
            message: "there is no provider yet: run `kimun llm set` first".to_string(),
        });
    };
    file.api_key = key.trim().to_string();
    write_raw(path, &file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &tempfile::TempDir, text: &str) -> SystemPath {
        let path = SystemPath::try_absolute(dir.path().join(FILE_NAME)).unwrap();
        std::fs::write(path.as_path(), text).unwrap();
        path
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn env_key_overrides_file_key() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(
            &dir,
            "provider = \"anthropic\"\nmodel = \"m\"\napi_key = \"file\"\n",
        );
        let env = |name: &str| (name == "ANTHROPIC_API_KEY").then(|| "env".to_string());
        let s = load_from(&path, &env).unwrap().unwrap();
        assert_eq!(s.api_key, "env");
        // Another provider's variable is never read.
        let other = |name: &str| (name == "OPENAI_API_KEY").then(|| "env".to_string());
        assert_eq!(load_from(&path, &other).unwrap().unwrap().api_key, "file");
    }

    /// A base URL that names the provider's own host, with or without a
    /// trailing slash, is no other host: the provider's variable is used.
    #[test]
    fn the_official_base_url_keeps_the_env_key() {
        let dir = tempfile::TempDir::new().unwrap();
        let env = |name: &str| (name == "OPENAI_API_KEY").then(|| "env".to_string());
        for url in ["https://api.openai.com/v1", " https://api.openai.com/v1/ "] {
            let path = write(
                &dir,
                &format!("provider = \"openai\"\nmodel = \"m\"\nbase_url = \"{url}\"\n"),
            );
            assert_eq!(load_from(&path, &env).unwrap().unwrap().api_key, "env");
            // Without the variable, the official host needs a key.
            let err = load_from(&path, &no_env).unwrap_err().to_string();
            assert!(err.contains("OPENAI_API_KEY"), "{err}");
            let view = LlmFileView {
                fields: LlmFields {
                    provider: Provider::OpenAi,
                    model: "m".into(),
                    base_url: Some(url.to_string()),
                },
                has_file_key: true,
            };
            assert_eq!(view.key_source_with(&env), KeySource::Env("OPENAI_API_KEY"));
        }
    }

    /// A base URL sends requests to another host: the provider's variable
    /// is not used there, and Preferences says the key comes from the file.
    #[test]
    fn env_key_never_goes_to_a_base_url() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(
            &dir,
            "provider = \"openai\"\nmodel = \"m\"\nbase_url = \"https://proxy.example/v1\"\napi_key = \"file\"\n",
        );
        let env = |name: &str| (name == "OPENAI_API_KEY").then(|| "env".to_string());
        assert_eq!(load_from(&path, &env).unwrap().unwrap().api_key, "file");
        // Without a file key, a local server runs keyless: still no env key.
        let path = write(
            &dir,
            "provider = \"openai\"\nmodel = \"m\"\nbase_url = \"http://localhost:11434/v1\"\n",
        );
        assert_eq!(load_from(&path, &env).unwrap().unwrap().api_key, "");
        // A hosted provider with a base URL and no file key is an error that
        // does not point at the variable.
        let path = write(
            &dir,
            "provider = \"anthropic\"\nmodel = \"m\"\nbase_url = \"https://proxy.example\"\n",
        );
        let anthropic = |name: &str| (name == "ANTHROPIC_API_KEY").then(|| "env".to_string());
        let err = load_from(&path, &anthropic).unwrap_err().to_string();
        assert!(err.contains("`kimun llm key`"), "{err}");

        let view = |base_url: Option<&str>, has_file_key| LlmFileView {
            fields: LlmFields {
                provider: Provider::OpenAi,
                model: "m".into(),
                base_url: base_url.map(str::to_string),
            },
            has_file_key,
        };
        assert_eq!(
            view(Some("https://proxy.example/v1"), true).key_source_with(&env),
            KeySource::File
        );
        assert_eq!(
            view(Some("https://proxy.example/v1"), false).key_source_with(&env),
            KeySource::NotSet
        );
        assert_eq!(
            view(None, true).key_source_with(&env),
            KeySource::Env("OPENAI_API_KEY")
        );
    }

    #[test]
    fn saving_keeps_the_embedding_model_path() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(
            &dir,
            "provider = \"anthropic\"\nmodel = \"m\"\napi_key = \"k\"\nembedding_model_path = \"/models/m2v\"\n",
        );
        let fields = LlmFields {
            provider: Provider::Anthropic,
            model: "other".into(),
            base_url: None,
        };
        save_fields_at(&path, &fields).unwrap();
        let settings = load_from(&path, &no_env).unwrap().unwrap();
        save_to(&path, &settings).unwrap();
        let text = std::fs::read_to_string(path.as_path()).unwrap();
        assert!(
            text.contains("embedding_model_path = \"/models/m2v\""),
            "{text}"
        );
    }

    #[test]
    fn missing_file_and_env_gives_none() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = SystemPath::try_absolute(dir.path().join(FILE_NAME)).unwrap();
        assert!(load_from(&path, &no_env).unwrap().is_none());
    }

    #[test]
    fn openai_base_url_without_key_is_valid() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(
            &dir,
            "provider = \"openai\"\nmodel = \"llama\"\nbase_url = \"http://localhost:11434/v1\"\n",
        );
        let s = load_from(&path, &no_env).unwrap().unwrap();
        assert_eq!(s.provider, Provider::OpenAi);
        assert!(s.api_key.is_empty());
        assert_eq!(s.base_url.as_deref(), Some("http://localhost:11434/v1"));
    }

    #[test]
    fn keyless_hosted_provider_is_an_error() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(&dir, "provider = \"anthropic\"\nmodel = \"m\"\n");
        let err = load_from(&path, &no_env).unwrap_err().to_string();
        assert!(
            err.contains(FILE_NAME) && err.contains("ANTHROPIC_API_KEY"),
            "{err}"
        );
        assert!(err.contains("`kimun llm key`"), "{err}");
        let path = write(&dir, "provider = \"gemini\"\nmodel = \"m\"\n");
        let err = load_from(&path, &no_env).unwrap_err().to_string();
        assert!(err.contains("GEMINI_API_KEY"), "{err}");
    }

    #[test]
    fn unknown_provider_is_an_error_that_names_the_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(
            &dir,
            "provider = \"nope\"\nmodel = \"m\"\napi_key = \"k\"\n",
        );
        let err = load_from(&path, &no_env).unwrap_err().to_string();
        assert!(err.contains(FILE_NAME), "{err}");
        assert!(err.contains("nope"), "{err}");
    }

    #[test]
    fn save_then_load_round_trips_with_reasoning() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = SystemPath::try_absolute(dir.path().join(FILE_NAME)).unwrap();
        let settings = LlmSettings {
            provider: Provider::OpenRouter,
            model: "m".into(),
            base_url: None,
            api_key: "secret".into(),
            reasoning: Some(ReasoningEffort::High),
        };
        save_to(&path, &settings).unwrap();
        let back = load_from(&path, &no_env).unwrap().unwrap();
        assert_eq!(back.provider, Provider::OpenRouter);
        assert_eq!(back.api_key, "secret");
        assert_eq!(back.reasoning, Some(ReasoningEffort::High));
    }

    #[test]
    fn parse_error_does_not_echo_api_key() {
        for body in [
            "provider = \"openai\"\nmodel = \"m\"\napi_key = \"sk-secret\n",
            "provider = \"openai\"\nmodel = \"m\"\napi_key = [\"sk-secret\"]\n",
        ] {
            let dir = tempfile::TempDir::new().unwrap();
            let path = write(&dir, body);
            let err = load_from(&path, &no_env).unwrap_err().to_string();
            assert!(!err.contains("sk-secret"), "{err}");
            assert!(err.contains(FILE_NAME), "{err}");
        }
    }

    #[test]
    fn debug_of_the_file_shape_hides_the_key() {
        let file = LlmFile {
            provider: "openai".into(),
            model: "m".into(),
            base_url: None,
            api_key: "sk-secret".into(),
            reasoning: None,
            embedding_model_path: None,
        };
        assert!(!format!("{file:?}").contains("sk-secret"));
    }

    fn view(provider: Provider, has_file_key: bool) -> LlmFileView {
        LlmFileView {
            fields: LlmFields {
                provider,
                model: "m".into(),
                base_url: None,
            },
            has_file_key,
        }
    }

    #[test]
    fn key_source_prefers_the_provider_env_var() {
        let env = |name: &str| (name == "GEMINI_API_KEY").then(|| "k".to_string());
        assert_eq!(
            view(Provider::Gemini, true).key_source_with(&env),
            KeySource::Env("GEMINI_API_KEY")
        );
        assert_eq!(
            view(Provider::Mistral, true).key_source_with(&env),
            KeySource::File
        );
        assert_eq!(
            view(Provider::Mistral, false).key_source_with(&env),
            KeySource::NotSet
        );
        let empty = |_: &str| Some(String::new());
        assert_eq!(
            view(Provider::Gemini, false).key_source_with(&empty),
            KeySource::NotSet
        );
        assert_eq!(
            KeySource::Env("GEMINI_API_KEY").label(),
            "key: from GEMINI_API_KEY"
        );
    }

    #[test]
    fn save_fields_keeps_the_key_and_reasoning() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(
            &dir,
            "provider = \"openrouter\"\nmodel = \"a\"\napi_key = \"secret\"\nreasoning = \"high\"\n",
        );
        let fields = LlmFields {
            provider: Provider::OpenRouter,
            model: "b".into(),
            base_url: None,
        };
        save_fields_at(&path, &fields).unwrap();
        let back = load_file_at(&path).unwrap().unwrap();
        assert_eq!(back.fields, fields);
        assert!(back.has_file_key);
        let raw = std::fs::read_to_string(path.as_path()).unwrap();
        assert!(raw.contains("secret") && raw.contains("high"), "{raw}");
    }

    #[test]
    fn save_fields_with_a_new_provider_drops_the_old_key() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(
            &dir,
            "provider = \"anthropic\"\nmodel = \"a\"\napi_key = \"secret\"\nreasoning = \"high\"\n",
        );
        let fields = LlmFields {
            provider: Provider::OpenAi,
            model: "b".into(),
            base_url: Some("http://localhost:11434/v1".into()),
        };
        save_fields_at(&path, &fields).unwrap();
        let back = load_file_at(&path).unwrap().unwrap();
        assert_eq!(back.fields, fields);
        assert!(!back.has_file_key);
        let raw = std::fs::read_to_string(path.as_path()).unwrap();
        assert!(!raw.contains("secret"), "{raw}");
        assert!(raw.contains("high"), "{raw}");
    }

    /// Saves a new endpoint over an openai file with the key `secret`.
    fn save_over_openai_key(old_base: Option<&str>, new_base: Option<&str>, model: &str) -> String {
        let dir = tempfile::TempDir::new().unwrap();
        let base = old_base.map_or(String::new(), |u| format!("base_url = \"{u}\"\n"));
        let path = write(
            &dir,
            &format!("provider = \"openai\"\nmodel = \"a\"\n{base}api_key = \"secret\"\n"),
        );
        let fields = LlmFields {
            provider: Provider::OpenAi,
            model: model.into(),
            base_url: new_base.map(String::from),
        };
        save_fields_at(&path, &fields).unwrap();
        std::fs::read_to_string(path.as_path()).unwrap()
    }

    #[test]
    fn a_base_url_change_drops_the_stored_key() {
        let raw = save_over_openai_key(None, Some("https://other.example/v1"), "a");
        assert!(!raw.contains("secret"), "{raw}");
    }

    #[test]
    fn removing_the_base_url_drops_the_stored_key() {
        let raw = save_over_openai_key(Some("https://other.example/v1"), None, "a");
        assert!(!raw.contains("secret"), "{raw}");
    }

    #[test]
    fn a_trailing_slash_or_spaces_keep_the_key() {
        let raw = save_over_openai_key(
            Some("http://localhost:11434/v1"),
            Some(" http://localhost:11434/v1/ "),
            "a",
        );
        assert!(raw.contains("secret"), "{raw}");
    }

    #[test]
    fn a_model_change_keeps_the_key() {
        let url = Some("http://localhost:11434/v1");
        let raw = save_over_openai_key(url, url, "b");
        assert!(raw.contains("secret"), "{raw}");
    }

    #[test]
    fn save_fields_refuses_to_write_over_a_broken_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(&dir, "api_key = \"sk-secret\n");
        let fields = LlmFields {
            provider: Provider::Anthropic,
            model: "b".into(),
            base_url: None,
        };
        let err = save_fields_at(&path, &fields).unwrap_err().to_string();
        assert!(!err.contains("sk-secret"), "{err}");
        let raw = std::fs::read_to_string(path.as_path()).unwrap();
        assert!(raw.contains("sk-secret"));
    }

    fn openai_fields(base: Option<&str>) -> LlmFields {
        LlmFields {
            provider: Provider::OpenAi,
            model: "b".into(),
            base_url: base.map(String::from),
        }
    }

    const FULL_FILE: &str = "provider = \"anthropic\"\nmodel = \"a\"\napi_key = \"old\"\nreasoning = \"high\"\nembedding_model_path = \"/m\"\n";

    #[test]
    fn set_writes_the_trimmed_key_for_a_new_endpoint() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(&dir, FULL_FILE);
        let f = openai_fields(Some("http://localhost:11434/v1"));
        save_fields_and_key_at(&path, &f, &KeyChange::Set(" new\n".into())).unwrap();
        let raw = std::fs::read_to_string(path.as_path()).unwrap();
        assert!(raw.contains("api_key = \"new\""), "{raw}");
        assert!(!raw.contains("old"), "{raw}");
        assert!(raw.contains("high") && raw.contains("/m"), "{raw}");
        assert_eq!(load_file_at(&path).unwrap().unwrap().fields, f);
    }

    #[test]
    fn set_creates_the_file_when_there_is_none() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = SystemPath::try_absolute(dir.path().join(FILE_NAME)).unwrap();
        let f = openai_fields(None);
        save_fields_and_key_at(&path, &f, &KeyChange::Set("k".into())).unwrap();
        let back = load_file_at(&path).unwrap().unwrap();
        assert_eq!(back.fields, f);
        assert!(back.has_file_key);
    }

    #[test]
    fn remove_leaves_no_key_and_keeps_the_other_fields() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(&dir, FULL_FILE);
        let f = LlmFields {
            provider: Provider::Anthropic,
            model: "b".into(),
            base_url: None,
        };
        save_fields_and_key_at(&path, &f, &KeyChange::Remove).unwrap();
        let raw = std::fs::read_to_string(path.as_path()).unwrap();
        assert!(!raw.contains("api_key") && !raw.contains("old"), "{raw}");
        assert!(raw.contains("high") && raw.contains("/m"), "{raw}");
    }

    #[test]
    fn keep_and_a_blank_set_follow_the_endpoint_rule() {
        for key in [KeyChange::Keep, KeyChange::Set("  \n".into())] {
            for (f, kept) in [
                (
                    LlmFields {
                        provider: Provider::Anthropic,
                        model: "b".into(),
                        base_url: None,
                    },
                    true,
                ),
                (openai_fields(None), false),
            ] {
                let dir = tempfile::TempDir::new().unwrap();
                let path = write(&dir, FULL_FILE);
                save_fields_and_key_at(&path, &f, &key).unwrap();
                let raw = std::fs::read_to_string(path.as_path()).unwrap();
                assert_eq!(raw.contains("old"), kept, "{key:?} {raw}");
                assert!(raw.contains("high") && raw.contains("/m"), "{raw}");
            }
        }
    }

    #[test]
    fn save_with_a_key_refuses_a_broken_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(&dir, "api_key = \"sk-secret\n");
        let err = save_fields_and_key_at(&path, &openai_fields(None), &KeyChange::Set("k".into()))
            .unwrap_err()
            .to_string();
        assert!(!err.contains("sk-secret"), "{err}");
        let raw = std::fs::read_to_string(path.as_path()).unwrap();
        assert!(raw.contains("sk-secret"));
    }

    #[test]
    fn key_change_debug_hides_the_key() {
        let shown = format!("{:?}", KeyChange::Set("sk-secret".into()));
        assert!(!shown.contains("sk-secret"), "{shown}");
    }

    #[test]
    fn set_key_sets_and_an_empty_key_removes_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write(&dir, "provider = \"mistral\"\nmodel = \"m\"\n");
        set_key_at(&path, " k1\n").unwrap();
        let raw = std::fs::read_to_string(path.as_path()).unwrap();
        assert!(raw.contains("api_key = \"k1\""), "{raw}");
        set_key_at(&path, "").unwrap();
        let back = load_file_at(&path).unwrap().unwrap();
        assert!(!back.has_file_key);
        assert_eq!(back.fields.provider, Provider::Mistral);
    }

    #[test]
    fn set_key_without_a_file_says_to_set_the_provider_first() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = SystemPath::try_absolute(dir.path().join(FILE_NAME)).unwrap();
        let err = set_key_at(&path, "k").unwrap_err().to_string();
        assert!(err.contains("kimun llm set"), "{err}");
        assert!(!path.as_path().exists());
    }
}
