// tui/src/cli/mod.rs
pub mod commands;
pub mod helpers;
pub mod json_output;
pub mod output;

/// A CLI-level user error — a request about something that isn't there or
/// isn't allowed, which core has no error for (e.g. `prop get` of a property
/// the note doesn't have). Like a user-facing `VaultError`, it prints as one
/// clean line and exits with code 2 instead of a full error report.
#[derive(Debug)]
pub struct UserError(pub String);

impl std::fmt::Display for UserError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UserError {}

/// `wiki check` found a problem. It has already printed its report, so this
/// prints nothing. It exists so the command can return normally, close its
/// vault, and let the process exit with code 1.
#[derive(Debug)]
pub struct CheckFailed;

impl std::fmt::Display for CheckFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("wiki check found problems")
    }
}

impl std::error::Error for CheckFailed {}

use clap::Subcommand;
use color_eyre::eyre::{Result, eyre};
use commands::JournalArgs;
use commands::llm::LlmSubcommand;
use commands::note_ops::NoteSubcommand;
use commands::server::ServerSubcommand;
use commands::skill::SkillSubcommand;
use commands::wiki::WikiSubcommand;
use commands::workspace::WorkspaceSubcommand;
use helpers::{
    create_and_init_vault, load_and_resolve_workspace, load_settings, resolve_inbox_path,
    resolve_quick_note_path,
};
use kimun_core::{NoteVault, VaultConfig};
use output::OutputFormat;

#[derive(Subcommand)]
pub enum CliCommand {
    /// Search notes by query
    Search {
        query: String,
        #[arg(long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// List all notes
    Notes {
        #[arg(long, help = "Filter notes by path prefix")]
        path: Option<String>,
        #[arg(long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Manage workspaces
    Workspace {
        #[command(subcommand)]
        subcommand: WorkspaceSubcommand,
    },
    /// Set the Kimün server address and see its state
    Server {
        #[command(subcommand)]
        subcommand: ServerSubcommand,
    },
    /// Set the AI provider that Ask uses, without a server
    Llm {
        #[command(subcommand)]
        subcommand: LlmSubcommand,
    },
    /// Install the Kimün skills for agent apps
    Skill {
        #[command(subcommand)]
        subcommand: SkillSubcommand,
    },
    /// Note operations (create, append, show)
    Note {
        #[command(subcommand)]
        subcommand: NoteSubcommand,
    },
    /// Append to or show journal entries
    Journal(JournalArgs),
    /// Report what this terminal can deliver, and every key binding's fate
    Doctor,
    /// Start the MCP server (stdio transport)
    Mcp {
        /// Print the settings to add to an agent app, then exit
        #[arg(long)]
        print_config: bool,
    },
    /// List all hashtag labels in the vault with note counts
    Labels {
        #[arg(long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Set up and check an LLM-maintained wiki
    Wiki {
        #[command(subcommand)]
        subcommand: WikiSubcommand,
    },
    /// Check for a newer release and, where possible, self-update
    Update {
        /// Only check and report; do not download or install
        #[arg(long)]
        check: bool,
    },
}

pub async fn run_cli(command: CliCommand, config_path: Option<std::path::PathBuf>) -> Result<()> {
    match command {
        CliCommand::Workspace { subcommand } => {
            let mut settings = load_settings(config_path)?;
            commands::workspace::run(subcommand, &mut settings).await
        }
        CliCommand::Server { subcommand } => {
            let mut settings = load_settings(config_path)?;
            commands::server::run(subcommand, &mut settings).await
        }
        // Vault-independent: it reads and writes only `llm.toml`.
        CliCommand::Llm { subcommand } => commands::llm::run(subcommand),
        // Vault-independent: it writes only the skill folders it is given.
        CliCommand::Skill { subcommand } => commands::skill::run(subcommand),
        CliCommand::Note { subcommand } => {
            let (settings, workspace_path, workspace_name) =
                load_and_resolve_workspace(config_path)?;
            let quick_note_path = resolve_quick_note_path(&settings);
            let inbox_path = resolve_inbox_path(&settings);
            let cache_path = settings.index_for(&workspace_name);
            let mut vault = NoteVault::new(
                VaultConfig::new(workspace_path)
                    .with_index(cache_path)
                    .with_backup(true)
                    .with_protected_sources(true),
            )
            .await?;
            vault.set_inbox_path(kimun_core::nfs::VaultPath::new(&inbox_path));
            // Every one-shot command closes its vault before returning: the
            // command owns that vault for its whole life, and dropping a pool
            // only schedules the close, so anything the same process does next
            // (a `workspace rename`/`remove`, a test driving several commands
            // in a row) would find the cache file still open — fatal on
            // Windows, which will not move or delete an open file.
            let result = if vault.index_ready() {
                commands::note_ops::run(subcommand, &vault, &quick_note_path, &workspace_name).await
            } else {
                Err(eyre!(
                    "Workspace index is not ready.\nRun `kimun workspace reindex` to initialise it."
                ))
            };
            vault.close().await;
            result
        }
        CliCommand::Search { query, format } => {
            let (vault, workspace_name) = create_and_init_vault(config_path).await?;
            let result =
                commands::search::run(&vault, &query, format, &workspace_name, false).await;
            vault.close().await;
            result
        }
        CliCommand::Notes { path, format } => {
            let (vault, workspace_name) = create_and_init_vault(config_path).await?;
            let result =
                commands::notes::run(&vault, path.as_deref(), format, &workspace_name, false).await;
            vault.close().await;
            result
        }
        CliCommand::Journal(args) => {
            let (vault, workspace_name) = create_and_init_vault(config_path).await?;
            let result = commands::journal::run(args, &vault, &workspace_name).await;
            vault.close().await;
            result
        }
        // Vault-independent: reads the config and asks the terminal, nothing
        // more. Opening a workspace here would make a diagnostic depend on the
        // thing being diagnosed.
        CliCommand::Doctor => commands::doctor::run(config_path),
        // `--print-config` only prints text: no vault, no workspace, no settings.
        CliCommand::Mcp { print_config: true } => commands::mcp::config_print::run(),
        CliCommand::Mcp {
            print_config: false,
        } => commands::mcp::run(config_path).await,
        CliCommand::Labels { format } => {
            let (vault, workspace_name) = create_and_init_vault(config_path).await?;
            let result = commands::labels::run(&vault, format, &workspace_name).await;
            vault.close().await;
            result
        }
        CliCommand::Wiki { subcommand } => {
            let (vault, _workspace_name) = create_and_init_vault(config_path).await?;
            let result = commands::wiki::run(subcommand, &vault).await;
            vault.close().await;
            result
        }
        // Update is vault-independent: it talks to GitHub and the app config
        // dir, not a workspace.
        CliCommand::Update { check } => commands::update::run(check).await,
    }
}
