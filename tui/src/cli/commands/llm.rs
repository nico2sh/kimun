// tui/src/cli/commands/llm.rs
//
// `kimun llm`: the AI provider in `llm.toml`, next to `config.toml`. `show`
// prints it, `set` writes the provider and model, `key` writes the API key.
// No command ever prints the key.

use std::io::{BufRead, IsTerminal};

use clap::Subcommand;
use color_eyre::eyre::{Result, eyre};
use kimun_core::system::SystemPath;

use crate::agent::config::{self, LlmFields};
use crate::agent::llm::Provider;

#[derive(Subcommand, Debug)]
pub enum LlmSubcommand {
    /// Show the provider, the model, the base URL and where the key comes from
    Show,
    /// Set the provider and the model. A key already in the file is kept
    Set {
        /// anthropic, openai, gemini, mistral or openrouter
        #[arg(long, value_parser = provider_arg)]
        provider: Provider,
        /// The model name, as the provider spells it
        #[arg(long)]
        model: String,
        /// The address of an OpenAI-compatible server (openai only), for
        /// example http://localhost:11434/v1
        #[arg(long)]
        base_url: Option<String>,
    },
    /// Set the API key from a hidden prompt, or from one line of standard
    /// input. An empty key removes it from the file
    Key,
}

fn provider_arg(name: &str) -> Result<Provider, String> {
    Provider::parse(name.trim()).ok_or_else(|| config::unknown_provider(name))
}

pub fn run(sub: LlmSubcommand) -> Result<()> {
    let path = config::llm_config_path().map_err(|e| eyre!("{e}"))?;
    let stdin = std::io::stdin();
    let tty = stdin.is_terminal();
    let out = run_in(
        sub,
        &path,
        &|name| std::env::var(name).ok(),
        &mut stdin.lock(),
        tty,
    )?;
    println!("{out}");
    Ok(())
}

/// The work of `run`, with the file, the environment and standard input
/// given. `tty`: standard input is a terminal, so `key` asks with a hidden
/// prompt instead of reading `stdin`. Returns the text to print.
fn run_in(
    sub: LlmSubcommand,
    path: &SystemPath,
    env: &dyn Fn(&str) -> Option<String>,
    stdin: &mut dyn BufRead,
    tty: bool,
) -> Result<String> {
    let shown = path.as_path().display();
    match sub {
        LlmSubcommand::Show => {
            let Some(view) = config::load_file_at(path)? else {
                return Ok(format!(
                    "No provider set. {shown} does not exist.\n\
                     Set one with: kimun llm set --provider <name> --model <model>"
                ));
            };
            let f = &view.fields;
            Ok(format!(
                "File:     {shown}\nProvider: {}\nModel:    {}\nBase URL: {}\n{}",
                f.provider.id(),
                f.model,
                f.base_url.as_deref().unwrap_or("(default)"),
                capitalize(&view.key_source_with(env).label()),
            ))
        }
        LlmSubcommand::Set {
            provider,
            model,
            base_url,
        } => {
            let model = model.trim();
            if model.is_empty() {
                return Err(eyre!("The model is empty. Give one with --model."));
            }
            let base_url = base_url
                .map(|u| u.trim().to_string())
                .filter(|u| !u.is_empty());
            if base_url.is_some() && provider != Provider::OpenAi {
                return Err(eyre!(
                    "--base-url works with the openai provider only (an OpenAI-compatible server)."
                ));
            }
            let new_fields = LlmFields {
                provider,
                model: model.to_string(),
                base_url,
            };
            // A change of provider or base URL drops the stored key.
            let dropped_key = config::load_file_at(path)
                .ok()
                .flatten()
                .filter(|old| old.has_file_key && !config::same_endpoint(&old.fields, &new_fields))
                .map(|old| old.fields.provider);
            config::save_fields_at(path, &new_fields)?;
            let view = config::load_file_at(path)?.expect("just written");
            let source = view.key_source_with(env);
            let mut out = format!(
                "Saved to {shown}: {} {model}. {}.",
                provider.id(),
                capitalize(&source.label())
            );
            if let Some(old) = dropped_key {
                out.push_str(&format!(
                    "\nThe {} key was removed from the file, so it never goes to {}.",
                    old.id(),
                    view.fields
                        .base_url
                        .as_deref()
                        .unwrap_or_else(|| provider.default_base_url())
                ));
            }
            if source == config::KeySource::NotSet && view.fields.needs_key() {
                out.push_str(&format!(
                    "\nSet the key with `kimun llm key`, or the {} environment variable.",
                    provider.env_var()
                ));
            }
            Ok(out)
        }
        LlmSubcommand::Key => {
            // Before the key is typed: the key alone cannot make a file.
            if !path.as_path().exists() {
                return Err(eyre!(
                    "There is no provider yet. Run `kimun llm set --provider <name> --model <model>` first."
                ));
            }
            let key = if tty {
                read_hidden("API key (hidden; leave empty to remove): ")?
            } else {
                let mut line = String::new();
                stdin.read_line(&mut line)?;
                line
            };
            let key = key.trim();
            config::set_key_at(path, key)?;
            let view = config::load_file_at(path)?.expect("just written");
            let mut out = if key.is_empty() {
                format!("Key removed from {shown}.")
            } else {
                format!("Key saved to {shown}.")
            };
            if let config::KeySource::Env(var) = view.key_source_with(env) {
                out.push_str(&format!(
                    "\n{var} is set, so it is used instead of the file's key."
                ));
            }
            Ok(out)
        }
    }
}

/// `key: from file` as the start of a line: `Key: from file`.
fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Ask for a line on the terminal without echoing it. Enter ends it, Esc or
/// Ctrl+C cancels.
fn read_hidden(prompt: &str) -> Result<String> {
    use std::io::Write;

    eprint!("{prompt}");
    std::io::stderr().flush().ok();
    let read = {
        let _raw = RawMode::enable()?;
        hidden_line(|| {
            loop {
                if let crossterm::event::Event::Key(k) = crossterm::event::read()? {
                    return Ok(k);
                }
            }
        })
    };
    eprintln!();
    read?.ok_or_else(|| eyre!("Cancelled. The key was not changed."))
}

/// The terminal's raw mode, turned off again when dropped, a panic included.
struct RawMode;

impl RawMode {
    fn enable() -> Result<Self> {
        crossterm::terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

/// The line typed as `next` gives its keys: `Some` on Enter, `None` on Esc
/// or Ctrl+C. A key held with Ctrl or Alt types nothing.
fn hidden_line(
    mut next: impl FnMut() -> Result<crossterm::event::KeyEvent>,
) -> Result<Option<String>> {
    use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};
    let mut key = String::new();
    loop {
        let k = next()?;
        if k.kind == KeyEventKind::Release {
            continue;
        }
        let chord = k
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match k.code {
            KeyCode::Enter => return Ok(Some(key)),
            KeyCode::Esc => return Ok(None),
            KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                return Ok(None);
            }
            KeyCode::Backspace => {
                key.pop();
            }
            KeyCode::Char(c) if !chord => key.push(c),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::config;
    use kimun_core::system::SystemPath;
    use std::io::Cursor;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn llm_key_reads_stdin() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = SystemPath::try_absolute(dir.path().join("llm.toml")).unwrap();
        std::fs::write(path.as_path(), "provider = \"anthropic\"\nmodel = \"m\"\n").unwrap();
        let mut stdin = Cursor::new("sk-new-key\nnot read\n");
        let out = run_in(LlmSubcommand::Key, &path, &no_env, &mut stdin, false).unwrap();
        assert!(!out.contains("sk-new-key"), "{out}");
        let raw = std::fs::read_to_string(path.as_path()).unwrap();
        assert!(raw.contains("api_key = \"sk-new-key\""), "{raw}");
        assert!(config::load_file_at(&path).unwrap().unwrap().has_file_key);
    }

    fn path_in(dir: &tempfile::TempDir) -> SystemPath {
        SystemPath::try_absolute(dir.path().join("llm.toml")).unwrap()
    }

    fn go(sub: LlmSubcommand, path: &SystemPath) -> Result<String> {
        run_in(sub, path, &no_env, &mut Cursor::new(""), false)
    }

    fn set(provider: Provider, model: &str, base_url: Option<&str>) -> LlmSubcommand {
        LlmSubcommand::Set {
            provider,
            model: model.into(),
            base_url: base_url.map(String::from),
        }
    }

    #[test]
    fn show_without_a_file_says_how_to_set_one() {
        let dir = tempfile::TempDir::new().unwrap();
        let out = go(LlmSubcommand::Show, &path_in(&dir)).unwrap();
        assert!(out.contains("kimun llm set"), "{out}");
    }

    #[test]
    fn set_with_a_new_provider_drops_the_old_key() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = path_in(&dir);
        std::fs::write(
            path.as_path(),
            "provider = \"anthropic\"\nmodel = \"a\"\napi_key = \"s3cr3t\"\n",
        )
        .unwrap();
        let a = go(set(Provider::Gemini, " g-model ", None), &path).unwrap();
        assert!(a.contains("Key: not set"), "{a}");
        assert!(a.contains("anthropic key was removed"), "{a}");
        assert!(a.contains("kimun llm key"), "{a}");
        let b = go(LlmSubcommand::Show, &path).unwrap();
        assert!(b.contains("gemini") && b.contains("g-model"), "{b}");
        assert!(b.contains("Key: not set"), "{b}");
        let raw = std::fs::read_to_string(path.as_path()).unwrap();
        assert!(!raw.contains("s3cr3t"), "{raw}");
    }

    #[test]
    fn set_with_a_new_base_url_drops_the_key_and_names_the_endpoint() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = path_in(&dir);
        std::fs::write(
            path.as_path(),
            "provider = \"openai\"\nmodel = \"a\"\napi_key = \"s3cr3t\"\n",
        )
        .unwrap();
        let a = go(
            set(Provider::OpenAi, "a", Some("https://other.example/v1")),
            &path,
        )
        .unwrap();
        assert!(a.contains("removed"), "{a}");
        assert!(a.contains("https://other.example/v1"), "{a}");
        let raw = std::fs::read_to_string(path.as_path()).unwrap();
        assert!(!raw.contains("s3cr3t"), "{raw}");
        let b = go(set(Provider::OpenAi, "a", None), &path).unwrap();
        assert!(!b.contains("removed"), "no key left to remove: {b}");
    }

    #[test]
    fn set_keeps_the_key_and_show_never_prints_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = path_in(&dir);
        std::fs::write(
            path.as_path(),
            "provider = \"anthropic\"\nmodel = \"a\"\napi_key = \"s3cr3t\"\n",
        )
        .unwrap();
        let a = go(set(Provider::Anthropic, " other-model ", None), &path).unwrap();
        assert!(!a.contains("removed"), "{a}");
        let b = go(LlmSubcommand::Show, &path).unwrap();
        assert!(b.contains("anthropic") && b.contains("other-model"), "{b}");
        assert!(b.contains("Key: from file"), "{b}");
        for text in [a, b] {
            assert!(!text.contains("s3cr3t"), "{text}");
        }
        let raw = std::fs::read_to_string(path.as_path()).unwrap();
        assert!(raw.contains("s3cr3t"), "{raw}");
    }

    #[test]
    fn show_names_the_env_var_that_overrides_the_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = path_in(&dir);
        go(set(Provider::Mistral, "m", None), &path).unwrap();
        let env = |name: &str| (name == "MISTRAL_API_KEY").then(|| "k".to_string());
        let out = run_in(
            LlmSubcommand::Show,
            &path,
            &env,
            &mut Cursor::new(""),
            false,
        )
        .unwrap();
        assert!(out.contains("Key: from MISTRAL_API_KEY"), "{out}");
    }

    #[test]
    fn set_without_a_key_names_the_key_command() {
        let dir = tempfile::TempDir::new().unwrap();
        let out = go(set(Provider::Anthropic, "m", None), &path_in(&dir)).unwrap();
        assert!(out.contains("kimun llm key"), "{out}");
        assert!(out.contains("ANTHROPIC_API_KEY"), "{out}");
    }

    #[test]
    fn set_takes_a_base_url_for_openai_only() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = path_in(&dir);
        let out = go(
            set(Provider::OpenAi, "llama", Some("http://localhost:11434/v1")),
            &path,
        )
        .unwrap();
        assert!(
            !out.contains("kimun llm key"),
            "a local server needs no key: {out}"
        );
        let err = go(set(Provider::Anthropic, "m", Some("http://h")), &path).unwrap_err();
        assert!(err.to_string().contains("openai"), "{err}");
        let view = config::load_file_at(&path).unwrap().unwrap();
        assert_eq!(
            view.fields.provider,
            Provider::OpenAi,
            "a refused set writes nothing"
        );
    }

    #[test]
    fn set_shows_the_key_hint_for_openai_on_its_own_host() {
        let dir = tempfile::TempDir::new().unwrap();
        let out = go(
            set(Provider::OpenAi, "gpt", Some("https://api.openai.com/v1")),
            &path_in(&dir),
        )
        .unwrap();
        assert!(out.contains("Set the key with `kimun llm key`"), "{out}");
    }

    #[test]
    fn an_empty_key_on_stdin_removes_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = path_in(&dir);
        std::fs::write(
            path.as_path(),
            "provider = \"anthropic\"\nmodel = \"m\"\napi_key = \"old\"\n",
        )
        .unwrap();
        let out = run_in(
            LlmSubcommand::Key,
            &path,
            &no_env,
            &mut Cursor::new("\n"),
            false,
        )
        .unwrap();
        assert!(out.contains("removed"), "{out}");
        assert!(!config::load_file_at(&path).unwrap().unwrap().has_file_key);
    }

    #[test]
    fn key_before_set_is_an_error() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = path_in(&dir);
        let mut stdin = Cursor::new("k\n");
        let err = run_in(LlmSubcommand::Key, &path, &no_env, &mut stdin, false).unwrap_err();
        assert!(err.to_string().contains("kimun llm set"), "{err}");
        assert_eq!(stdin.position(), 0, "the key is not read before the check");
        assert!(!path.as_path().exists());
    }

    #[derive(clap::Parser, Debug)]
    struct Wrap {
        #[command(subcommand)]
        sub: LlmSubcommand,
    }

    #[test]
    fn clap_parses_the_llm_commands() {
        use clap::Parser;
        match Wrap::try_parse_from(["x", "set", "--provider", "openrouter", "--model", "m"])
            .unwrap()
            .sub
        {
            LlmSubcommand::Set {
                provider,
                model,
                base_url,
            } => {
                assert_eq!(provider, Provider::OpenRouter);
                assert_eq!(model, "m");
                assert!(base_url.is_none());
            }
            other => panic!("{other:?}"),
        }
        let err = Wrap::try_parse_from(["x", "set", "--provider", "nope", "--model", "m"])
            .unwrap_err()
            .to_string();
        assert!(err.contains("anthropic, openai"), "{err}");
        assert!(matches!(
            Wrap::try_parse_from(["x", "key"]).unwrap().sub,
            LlmSubcommand::Key
        ));
    }

    #[test]
    fn the_hidden_line_skips_chords_and_ends_on_enter_or_cancels() {
        use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
        fn feed(keys: Vec<KeyEvent>) -> Option<String> {
            let mut keys = keys.into_iter();
            hidden_line(|| Ok(keys.next().expect("ended"))).unwrap()
        }
        let k = |c, m| KeyEvent::new(c, m);
        let none = KeyModifiers::NONE;
        let mut release = k(KeyCode::Char('z'), none);
        release.kind = KeyEventKind::Release;
        let typed = feed(vec![
            k(KeyCode::Char('a'), none),
            k(KeyCode::Char('B'), KeyModifiers::SHIFT),
            k(KeyCode::Char('v'), KeyModifiers::CONTROL),
            k(KeyCode::Char('x'), KeyModifiers::ALT),
            release,
            k(KeyCode::Char('c'), none),
            k(KeyCode::Backspace, none),
            k(KeyCode::Enter, none),
        ]);
        assert_eq!(typed.as_deref(), Some("aB"));
        assert_eq!(
            feed(vec![k(KeyCode::Char('a'), none), k(KeyCode::Esc, none)]),
            None
        );
        assert_eq!(
            feed(vec![k(KeyCode::Char('c'), KeyModifiers::CONTROL)]),
            None
        );
    }
}
