use chrono::Utc;
use kimun_core::workspace::WorkspaceRegistry;
use kimun_notes::settings::workspace_config::{WorkspaceConfig, WorkspaceEntry};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A config with `current` and `workspaces`, both switches on.
fn config_of(current: &str, workspaces: BTreeMap<String, WorkspaceEntry>) -> WorkspaceConfig {
    WorkspaceConfig {
        registry: WorkspaceRegistry::from_parts(current.to_string(), workspaces),
        ..WorkspaceConfig::new_empty()
    }
}

#[test]
fn workspace_config_serializes_to_toml() {
    let config = config_of(
        "default",
        BTreeMap::from([(
            "default".to_string(),
            WorkspaceEntry {
                path: PathBuf::from("/Users/user/notes"),
                created: chrono::DateTime::parse_from_rfc3339("2024-01-15T10:30:00Z")
                    .unwrap()
                    .with_timezone(&Utc),
                quick_note_path: None,
                inbox_path: None,
                resolved_path: None,
                file_key: None,
            },
        )]),
    );

    let toml = toml::to_string(&config).unwrap();
    assert!(toml.contains("[global]"));
    assert!(toml.contains("current_workspace = \"default\""));
    assert!(toml.contains("[workspaces.default]"));
}

#[test]
fn workspace_serialization_order_is_deterministic() {
    // Workspaces are stored in a BTreeMap so the TOML output is sorted by name
    // and stable across saves. Otherwise every save reshuffles the sections
    // (the bug where running the example app kept reordering config.toml).
    let created = chrono::DateTime::parse_from_rfc3339("2024-01-15T10:30:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let entry = |path: &str| WorkspaceEntry {
        path: PathBuf::from(path),
        created,
        quick_note_path: None,
        inbox_path: None,
        resolved_path: None,
        file_key: None,
    };
    let make = || {
        config_of(
            "personal",
            // Inserted out of alphabetical order on purpose.
            BTreeMap::from([
                ("work".to_string(), entry("work")),
                ("personal".to_string(), entry("personal")),
                ("archive".to_string(), entry("archive")),
            ]),
        )
    };

    let toml = toml::to_string(&make()).unwrap();
    // Sorted by key regardless of insertion order.
    let archive = toml.find("[workspaces.archive]").unwrap();
    let personal = toml.find("[workspaces.personal]").unwrap();
    let work = toml.find("[workspaces.work]").unwrap();
    assert!(
        archive < personal && personal < work,
        "sections not sorted:\n{toml}"
    );

    // Re-serializing an equal config yields byte-identical output (no churn).
    assert_eq!(toml, toml::to_string(&make()).unwrap());
}

#[test]
fn mouse_defaults_on_when_absent() {
    // A [global] table written before the mouse setting existed must still load,
    // with mouse capture enabled (today's behavior): no silent regression.
    let toml = r#"
[global]
current_workspace = "default"

[workspaces]
"#;
    let config: WorkspaceConfig = toml::from_str(toml).unwrap();
    assert!(config.mouse, "mouse should default on when absent");
    assert!(config.update_check, "so does the update check");
}

#[test]
fn mouse_false_round_trips() {
    let config = WorkspaceConfig {
        mouse: false,
        ..WorkspaceConfig::new_empty()
    };
    let toml = toml::to_string(&config).unwrap();
    let parsed: WorkspaceConfig = toml::from_str(&toml).unwrap();
    assert!(!parsed.mouse, "mouse = false should survive a round trip");
}

#[test]
fn workspace_config_round_trip_serialization() {
    let mut config = WorkspaceConfig::new_empty();
    let path = PathBuf::from("/test/path");
    config.registry.add("test", path.clone()).unwrap();

    // Serialize to TOML
    let toml_str = toml::to_string(&config).unwrap();

    // Deserialize back from TOML
    let deserialized: WorkspaceConfig = toml::from_str(&toml_str).unwrap();

    // Verify all data is preserved
    assert_eq!(config, deserialized);
    assert_eq!(deserialized.registry.current_name(), Some("test"));
    assert_eq!(deserialized.registry.get("test").unwrap().path, path);
    // The history file, not the config, holds the last paths.
    assert!(!toml_str.contains("last_paths"));
}

#[test]
fn cache_dir_defaults_to_config_dir() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.toml");
    std::fs::write(
        &cfg_path,
        r#"
config_version = 3
cache_dir = "."
history_dir = "history"
theme = "gruvbox_dark"
"#,
    )
    .unwrap();

    let settings = kimun_notes::settings::AppSettings::load_from_file(cfg_path.clone()).unwrap();
    let resolved_cache = settings.cache_dir_resolved().as_path();
    let resolved_hist = settings.history_dir_resolved().as_path();
    assert_eq!(resolved_cache, tmp.path().canonicalize().unwrap());
    assert_eq!(
        resolved_hist,
        tmp.path().canonicalize().unwrap().join("history")
    );
}

#[test]
fn cache_dir_supports_absolute_path() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.toml");
    let abs_cache = tempfile::TempDir::new().unwrap();
    std::fs::write(
        &cfg_path,
        format!(
            r#"
config_version = 3
cache_dir = '{}'
history_dir = "history"
theme = "gruvbox_dark"
"#,
            abs_cache.path().display()
        ),
    )
    .unwrap();

    let settings = kimun_notes::settings::AppSettings::load_from_file(cfg_path.clone()).unwrap();
    assert_eq!(
        settings.cache_dir_resolved().as_path(),
        abs_cache.path().canonicalize().unwrap()
    );
}

#[test]
fn add_path_history_writes_to_history_file_not_config() {
    use kimun_core::nfs::VaultPath;
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.toml");
    std::fs::write(
        &cfg_path,
        format!(
            r#"
config_version = 3
cache_dir = "."
history_dir = "history"
theme = "gruvbox_dark"

[workspaces.notes]
path = '{}'
last_paths = []
created = "2026-01-01T00:00:00Z"

[global]
current_workspace = "notes"
"#,
            tmp.path().display()
        ),
    )
    .unwrap();
    let settings = kimun_notes::settings::AppSettings::load_from_file(cfg_path.clone()).unwrap();

    settings.add_path_history(&VaultPath::new("a.md"));
    settings.add_path_history(&VaultPath::new("b.md"));

    let history_file = tmp
        .path()
        .canonicalize()
        .unwrap()
        .join("history")
        .join("notes.txt");
    assert!(
        history_file.exists(),
        "history file should be written at {history_file:?}"
    );
    let loaded = settings.current_last_paths();
    assert_eq!(
        loaded.iter().map(|p| p.to_string()).collect::<Vec<_>>(),
        vec!["b.md".to_string(), "a.md".to_string()]
    );
}

#[test]
fn index_for_sits_in_the_cache_dir_under_the_workspace_name() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.toml");
    std::fs::write(
        &cfg_path,
        r#"
config_version = 3
cache_dir = "."
history_dir = "history"
theme = "gruvbox_dark"
"#,
    )
    .unwrap();

    let settings = kimun_notes::settings::AppSettings::load_from_file(cfg_path.clone()).unwrap();
    let index = settings.index_for("myvault");
    assert_eq!(
        index.path().as_path(),
        tmp.path()
            .canonicalize()
            .unwrap()
            .join("myvault.kimuncache")
    );
    let hist = settings.history_for("myvault");
    assert_eq!(
        hist.path().as_path(),
        tmp.path()
            .canonicalize()
            .unwrap()
            .join("history")
            .join("myvault.txt")
    );
}
