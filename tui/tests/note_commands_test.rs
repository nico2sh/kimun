// tui/tests/note_commands_test.rs
//
// Integration tests for note create/append/journal CLI commands.

use kimun_notes::cli::commands::journal::JournalSubcommand;
use kimun_notes::cli::commands::{JournalArgs, NoteSubcommand};
use kimun_notes::cli::{CliCommand, run_cli};
use tempfile::TempDir;

mod common;
use common::sys;

/// Helper: write a minimal v3 config and initialise the vault index at the
/// configured cache path. The `note` CLI command only calls `validate()`
/// (not `validate_and_init()`) for speed, so tests must pre-initialise the
/// vault themselves.
async fn write_config(config_path: &std::path::Path, workspace_dir: &std::path::Path) {
    let config_dir = config_path.parent().unwrap();
    let content = format!(
        r#"config_version = 3
cache_dir = "."
history_dir = "history"
[global]
current_workspace = "default"
theme = "Nord"

[workspaces.default]
path = '{}'
last_paths = []
created = "2026-01-01T00:00:00Z"
"#,
        workspace_dir.display()
    );
    std::fs::write(config_path, content).unwrap();
    let index = kimun_core::IndexFile::in_dir(&sys(config_dir), "default");
    let vault = kimun_core::NoteVault::new(kimun_core::VaultConfig::new(
        sys(workspace_dir),
        index,
        kimun_core::EditOrigin::Person,
    ))
    .await
    .unwrap();
    vault.validate_and_init().await.unwrap();
    // Close before the CLI opens the same cache file: dropping a pool only
    // schedules the close, and Windows will not let a second handle move or
    // delete a file the first still holds.
    vault.close().await;
}

// --- note create ---

#[tokio::test]
async fn test_note_create_creates_new_note() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Create {
                path: "my-note".to_string(),
                content: Some("# My Note\n\nHello".to_string()),
            },
        },
        Some(config_path),
    )
    .await;

    assert!(result.is_ok(), "note create should succeed: {:?}", result);

    let note_file = workspace_dir.path().join("my-note.md");
    assert!(
        note_file.exists(),
        "note file should exist at {:?}",
        note_file
    );
    let content = std::fs::read_to_string(&note_file).unwrap();
    assert!(
        content.contains("Hello"),
        "note should contain the provided content"
    );
}

#[tokio::test]
async fn test_note_create_fails_if_note_exists() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    // Pre-create the note
    std::fs::write(workspace_dir.path().join("existing.md"), "# Existing").unwrap();

    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Create {
                path: "existing".to_string(),
                content: Some("new content".to_string()),
            },
        },
        Some(config_path),
    )
    .await;

    assert!(
        result.is_err(),
        "note create should fail when note already exists"
    );
    let err = format!("{:?}", result.unwrap_err());
    assert!(
        err.contains("already exists"),
        "error should mention 'already exists': {}",
        err
    );
}

#[tokio::test]
async fn test_note_create_uses_quick_note_path() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();

    let content = format!(
        r#"config_version = 3
cache_dir = "."
history_dir = "history"
[global]
current_workspace = "default"
theme = "Nord"

[workspaces.default]
path = '{}'
last_paths = []
created = "2026-01-01T00:00:00Z"
quick_note_path = "/inbox"
"#,
        workspace_dir.path().display()
    );
    std::fs::write(&config_path, content).unwrap();
    let index = kimun_core::IndexFile::in_dir(&sys(config_dir.path()), "default");
    let vault = kimun_core::NoteVault::new(kimun_core::VaultConfig::new(
        sys(workspace_dir.path()),
        index,
        kimun_core::EditOrigin::Person,
    ))
    .await
    .unwrap();
    vault.validate_and_init().await.unwrap();
    vault.close().await;

    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Create {
                path: "idea".to_string(),
                content: Some("an idea".to_string()),
            },
        },
        Some(config_path),
    )
    .await;

    assert!(result.is_ok(), "note create should succeed: {:?}", result);
    let note_file = workspace_dir.path().join("inbox").join("idea.md");
    assert!(note_file.exists(), "note should be at {:?}", note_file);
}

#[tokio::test]
async fn test_note_create_absolute_path_ignores_quick_note_path() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();

    let content = format!(
        r#"config_version = 3
cache_dir = "."
history_dir = "history"
[global]
current_workspace = "default"
theme = "Nord"

[workspaces.default]
path = '{}'
last_paths = []
created = "2026-01-01T00:00:00Z"
quick_note_path = "/inbox"
"#,
        workspace_dir.path().display()
    );
    std::fs::write(&config_path, content).unwrap();
    let index = kimun_core::IndexFile::in_dir(&sys(config_dir.path()), "default");
    let vault = kimun_core::NoteVault::new(kimun_core::VaultConfig::new(
        sys(workspace_dir.path()),
        index,
        kimun_core::EditOrigin::Person,
    ))
    .await
    .unwrap();
    vault.validate_and_init().await.unwrap();
    vault.close().await;

    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Create {
                path: "/projects/plan".to_string(),
                content: Some("a plan".to_string()),
            },
        },
        Some(config_path),
    )
    .await;

    assert!(result.is_ok(), "note create should succeed: {:?}", result);
    let note_file = workspace_dir.path().join("projects").join("plan.md");
    assert!(note_file.exists(), "note should be at {:?}", note_file);
}

// --- note append ---

#[tokio::test]
async fn test_note_append_creates_if_not_exists() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Append {
                path: "new-note".to_string(),
                content: Some("first line".to_string()),
            },
        },
        Some(config_path),
    )
    .await;

    assert!(result.is_ok(), "note append should succeed: {:?}", result);
    let note_file = workspace_dir.path().join("new-note.md");
    assert!(note_file.exists(), "note should be created");
    let content = std::fs::read_to_string(&note_file).unwrap();
    assert!(content.contains("first line"));
}

#[tokio::test]
async fn test_note_append_appends_to_existing() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    std::fs::write(workspace_dir.path().join("log.md"), "# Log\n\nFirst entry").unwrap();

    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Append {
                path: "log".to_string(),
                content: Some("Second entry".to_string()),
            },
        },
        Some(config_path),
    )
    .await;

    assert!(result.is_ok(), "note append should succeed: {:?}", result);
    let content = std::fs::read_to_string(workspace_dir.path().join("log.md")).unwrap();
    assert!(
        content.contains("First entry"),
        "original content preserved"
    );
    assert!(content.contains("Second entry"), "new content appended");
}

#[tokio::test]
async fn test_note_append_empty_content_is_noop() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    std::fs::write(workspace_dir.path().join("original.md"), "# Original").unwrap();

    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Append {
                path: "original".to_string(),
                content: Some("".to_string()),
            },
        },
        Some(config_path),
    )
    .await;

    assert!(result.is_ok());
    let content = std::fs::read_to_string(workspace_dir.path().join("original.md")).unwrap();
    assert_eq!(
        content, "# Original",
        "content should be unchanged on empty append"
    );
}

// --- journal ---

#[tokio::test]
async fn test_journal_creates_todays_entry() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    let result = run_cli(
        CliCommand::Journal(JournalArgs {
            date: None,
            content: Some("Today's thought".to_string()),
            subcommand: None,
        }),
        Some(config_path),
    )
    .await;

    assert!(result.is_ok(), "journal should succeed: {:?}", result);

    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let journal_file = workspace_dir
        .path()
        .join("journal")
        .join(format!("{}.md", today));
    assert!(
        journal_file.exists(),
        "journal entry should exist at {:?}",
        journal_file
    );
    let content = std::fs::read_to_string(&journal_file).unwrap();
    assert!(content.contains("Today's thought"));
}

#[tokio::test]
async fn test_journal_appends_to_existing_entry() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let journal_dir = workspace_dir.path().join("journal");
    std::fs::create_dir_all(&journal_dir).unwrap();
    std::fs::write(
        journal_dir.join(format!("{}.md", today)),
        format!("# {}\n\nFirst entry", today),
    )
    .unwrap();

    run_cli(
        CliCommand::Journal(JournalArgs {
            date: None,
            content: Some("Second entry".to_string()),
            subcommand: None,
        }),
        Some(config_path),
    )
    .await
    .unwrap();

    let content = std::fs::read_to_string(journal_dir.join(format!("{}.md", today))).unwrap();
    assert!(
        content.contains("First entry"),
        "original content preserved"
    );
    assert!(content.contains("Second entry"), "new content appended");
}

#[tokio::test]
async fn test_journal_empty_content_is_noop() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let journal_dir = workspace_dir.path().join("journal");
    std::fs::create_dir_all(&journal_dir).unwrap();
    let journal_file = journal_dir.join(format!("{}.md", today));
    std::fs::write(&journal_file, format!("# {}", today)).unwrap();

    run_cli(
        CliCommand::Journal(JournalArgs {
            date: None,
            content: Some("".to_string()),
            subcommand: None,
        }),
        Some(config_path),
    )
    .await
    .unwrap();

    let content = std::fs::read_to_string(&journal_file).unwrap();
    assert_eq!(
        content,
        format!("# {}", today),
        "content should be unchanged on empty journal"
    );
}

#[tokio::test]
async fn test_journal_date_creates_specific_entry() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    run_cli(
        CliCommand::Journal(JournalArgs {
            date: Some("2024-01-15".to_string()),
            content: Some("Backdated entry".to_string()),
            subcommand: None,
        }),
        Some(config_path),
    )
    .await
    .unwrap();

    let journal_file = workspace_dir.path().join("journal").join("2024-01-15.md");
    assert!(
        journal_file.exists(),
        "specific-date journal entry should exist"
    );
    let content = std::fs::read_to_string(&journal_file).unwrap();
    assert!(content.contains("Backdated entry"));
}

#[tokio::test]
async fn test_journal_invalid_date_returns_error() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    let result = run_cli(
        CliCommand::Journal(JournalArgs {
            date: Some("not-a-date".to_string()),
            content: Some("content".to_string()),
            subcommand: None,
        }),
        Some(config_path),
    )
    .await;

    assert!(result.is_err(), "invalid date should return an error");
    let msg = format!("{:?}", result.unwrap_err());
    assert!(
        msg.contains("Invalid date"),
        "error should mention invalid date, got: {}",
        msg
    );
}

#[tokio::test]
async fn test_journal_show_missing_entry_returns_error() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    let result = run_cli(
        CliCommand::Journal(JournalArgs {
            date: None,
            content: None,
            subcommand: Some(JournalSubcommand::Show {
                date: Some("1999-01-01".to_string()),
                format: kimun_notes::cli::output::OutputFormat::Text,
            }),
        }),
        Some(config_path),
    )
    .await;

    assert!(
        result.is_err(),
        "show on missing entry should return an error"
    );
    let msg = format!("{:?}", result.unwrap_err());
    assert!(msg.contains("No journal entry found"), "got: {}", msg);
}

// --- note show ---

#[tokio::test]
async fn test_note_show_text_returns_ok() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    std::fs::write(
        workspace_dir.path().join("my-note.md"),
        "# My Note\n\nHello world",
    )
    .unwrap();

    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Show {
                paths: vec!["my-note".to_string()],
                format: kimun_notes::cli::output::OutputFormat::Text,
            },
        },
        Some(config_path),
    )
    .await;

    assert!(result.is_ok(), "note show should succeed: {:?}", result);
}

#[tokio::test]
async fn test_note_show_missing_note_fails() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    // Pre-create an unrelated note so the vault initializes cleanly;
    // the test target ("does-not-exist") is intentionally absent.
    std::fs::write(workspace_dir.path().join("unrelated.md"), "# Unrelated").unwrap();

    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Show {
                paths: vec!["does-not-exist".to_string()],
                format: kimun_notes::cli::output::OutputFormat::Text,
            },
        },
        Some(config_path),
    )
    .await;

    assert!(result.is_err(), "note show on missing note should fail");
}

#[tokio::test]
async fn test_note_show_json_returns_ok() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    std::fs::write(
        workspace_dir.path().join("json-note.md"),
        "# JSON Note\n\nsome content",
    )
    .unwrap();

    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Show {
                paths: vec!["json-note".to_string()],
                format: kimun_notes::cli::output::OutputFormat::Json,
            },
        },
        Some(config_path),
    )
    .await;

    assert!(
        result.is_ok(),
        "note show --format json should succeed: {:?}",
        result
    );
}

#[tokio::test]
async fn test_note_show_multiple_notes_ok() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    std::fs::write(workspace_dir.path().join("note-a.md"), "# Note A").unwrap();
    std::fs::write(workspace_dir.path().join("note-b.md"), "# Note B").unwrap();

    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Show {
                paths: vec!["note-a".to_string(), "note-b".to_string()],
                format: kimun_notes::cli::output::OutputFormat::Text,
            },
        },
        Some(config_path),
    )
    .await;

    assert!(
        result.is_ok(),
        "note show with multiple notes should succeed: {:?}",
        result
    );
}

#[tokio::test]
async fn test_note_show_format_paths_returns_error() {
    use kimun_core::nfs::VaultPath;
    use kimun_notes::cli::output::OutputFormat;
    let dir = TempDir::new().unwrap();
    let vault = kimun_core::NoteVault::new(common::test_vault_config(dir.path()))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    vault
        .create_note(
            &VaultPath::note_path_from("test/note"),
            "# Test\n\nContent.",
        )
        .await
        .unwrap();
    vault.close().await;

    let config_path = dir.path().join("config.toml");
    write_config(&config_path, dir.path()).await;

    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Show {
                paths: vec!["test/note".to_string()],
                format: OutputFormat::Paths,
            },
        },
        Some(config_path),
    )
    .await;

    assert!(result.is_err());
    let msg = result.unwrap_err().to_string();
    assert!(
        msg.contains("--format paths is not valid for note show"),
        "got: {}",
        msg
    );
}

#[tokio::test]
async fn test_note_show_partial_failure_returns_err() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    std::fs::write(workspace_dir.path().join("exists.md"), "# Exists").unwrap();

    // One valid, one missing — should return Err (partial failure)
    let result = run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Show {
                paths: vec!["exists".to_string(), "missing".to_string()],
                format: kimun_notes::cli::output::OutputFormat::Text,
            },
        },
        Some(config_path),
    )
    .await;

    assert!(result.is_err(), "partial failure should return Err");
}

// --- note prop ---

use kimun_notes::cli::commands::properties::{PropFormat, PropSubcommand};

async fn prop(config_path: &std::path::Path, subcommand: PropSubcommand) -> color_eyre::Result<()> {
    run_cli(
        CliCommand::Note {
            subcommand: NoteSubcommand::Prop { subcommand },
        },
        Some(config_path.to_path_buf()),
    )
    .await
}

fn set(path: &str, key: &str, values: &[&str]) -> PropSubcommand {
    PropSubcommand::Set {
        path: path.to_string(),
        key: key.to_string(),
        values: values.iter().map(|v| v.to_string()).collect(),
        kind: None,
        yaml: false,
    }
}

#[tokio::test]
async fn test_note_prop_set_infers_and_writes_frontmatter() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    std::fs::write(workspace_dir.path().join("garden.md"), "# Garden\n").unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    prop(&config_path, set("/garden", "priority", &["2"]))
        .await
        .unwrap();
    prop(&config_path, set("/garden", "tags", &["garden", "spring"]))
        .await
        .unwrap();
    prop(&config_path, set("/garden", "zip", &["02134"]))
        .await
        .unwrap();

    let content = std::fs::read_to_string(workspace_dir.path().join("garden.md")).unwrap();
    assert_eq!(
        content,
        "+++\npriority = 2\ntags = [\"garden\", \"spring\"]\nzip = \"02134\"\n+++\n# Garden\n"
    );
}

#[tokio::test]
async fn test_note_prop_set_yaml_flag_picks_new_block_format() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    std::fs::write(workspace_dir.path().join("n.md"), "body\n").unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    let mut sub = set("/n", "status", &["open"]);
    if let PropSubcommand::Set { yaml, .. } = &mut sub {
        *yaml = true;
    }
    prop(&config_path, sub).await.unwrap();
    let content = std::fs::read_to_string(workspace_dir.path().join("n.md")).unwrap();
    assert_eq!(content, "---\nstatus: open\n---\nbody\n");
}

#[tokio::test]
async fn test_note_prop_set_refuses_vault_type_mismatch_unless_typed() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    std::fs::write(
        workspace_dir.path().join("a.md"),
        "+++\npriority = 1\n+++\n",
    )
    .unwrap();
    std::fs::write(workspace_dir.path().join("b.md"), "body\n").unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    let err = prop(&config_path, set("/b", "priority", &["high"]))
        .await
        .unwrap_err();
    let vault_err = err
        .downcast_ref::<kimun_core::error::VaultError>()
        .expect("a typed VaultError reaches the CLI boundary");
    assert!(
        vault_err
            .user_message()
            .unwrap()
            .contains("holds number values")
    );
    assert_eq!(
        std::fs::read_to_string(workspace_dir.path().join("b.md")).unwrap(),
        "body\n"
    );

    let mut typed = set("/b", "priority", &["high"]);
    if let PropSubcommand::Set { kind, .. } = &mut typed {
        *kind = Some(kimun_core::note::PropertyKind::Text);
    }
    prop(&config_path, typed).await.unwrap();
    assert!(
        std::fs::read_to_string(workspace_dir.path().join("b.md"))
            .unwrap()
            .contains("priority = \"high\"")
    );
}

#[tokio::test]
async fn test_note_prop_get_list_and_remove() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    std::fs::write(
        workspace_dir.path().join("n.md"),
        "+++\nstatus = \"done\"\nn = 1\n+++\nbody\n",
    )
    .unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    let get = |key: &str| PropSubcommand::Get {
        path: "/n".to_string(),
        key: key.to_string(),
        format: PropFormat::Json,
    };
    prop(&config_path, get("STATUS")).await.unwrap();
    let missing = prop(&config_path, get("missing")).await.unwrap_err();
    assert!(
        missing
            .downcast_ref::<kimun_notes::cli::UserError>()
            .is_some(),
        "a missing property is a user error (clean message, exit 2): {missing:?}"
    );
    prop(
        &config_path,
        PropSubcommand::List {
            path: "/n".to_string(),
            format: PropFormat::Text,
        },
    )
    .await
    .unwrap();

    let remove = |key: &str| PropSubcommand::Remove {
        path: "/n".to_string(),
        key: key.to_string(),
    };
    prop(&config_path, remove("status")).await.unwrap();
    prop(&config_path, remove("status")).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(workspace_dir.path().join("n.md")).unwrap(),
        "+++\nn = 1\n+++\nbody\n"
    );
}

// --- source protection ---

/// The real binary, so the test sees the exit code and the printed refusal.
#[tokio::test]
async fn test_note_overwrite_of_a_source_is_refused_with_exit_2() {
    let config_dir = TempDir::new().unwrap();
    let config_path = config_dir.path().join("config.toml");
    let workspace_dir = TempDir::new().unwrap();
    kimun_core::nfs::wiki_declaration::write_wiki_declaration(
        &sys(workspace_dir.path()),
        &kimun_core::WikiDeclaration::defaults(),
    )
    .await
    .unwrap();
    let source = workspace_dir
        .path()
        .join("wiki")
        .join("sources")
        .join("a.md");
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    std::fs::write(&source, "source text").unwrap();
    write_config(&config_path, workspace_dir.path()).await;

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_kimun"))
        .args(["--config", config_path.to_str().unwrap()])
        .args(["note", "overwrite", "/wiki/sources/a", "changed", "--force"])
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "stderr: {stderr}");
    assert!(
        stderr
            .contains("/wiki/sources/a.md is in the sources folder that .kimun/wiki.toml protects"),
        "stderr: {stderr}"
    );
    assert_eq!(std::fs::read_to_string(&source).unwrap(), "source text");
}
