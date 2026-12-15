//! The Workspace registry: names, file keys and the current pointer.

#![cfg(test)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::Utc;

use crate::workspace::{RegistryError, WorkspaceEntry, WorkspaceRegistry};

fn p(name: &str) -> PathBuf {
    std::env::temp_dir().join("kimun-registry-test").join(name)
}

fn registry(names: &[&str]) -> WorkspaceRegistry {
    let mut r = WorkspaceRegistry::new();
    for n in names {
        r.add(n, p(n)).unwrap();
    }
    r
}

fn legacy_entry(path: PathBuf) -> WorkspaceEntry {
    WorkspaceEntry {
        path,
        created: Utc::now(),
        quick_note_path: None,
        inbox_path: None,
        file_key: None,
        resolved_path: None,
    }
}

fn key_of(r: &WorkspaceRegistry, name: &str) -> Option<String> {
    r.get(name).unwrap().file_key.clone()
}

#[test]
fn add_normalizes_the_name() {
    let mut r = WorkspaceRegistry::new();
    assert_eq!(r.add("  Work ", p("w")), Ok("work".to_string()));
    assert!(r.get("work").is_some());
}

#[test]
fn add_refuses_an_empty_name() {
    let mut r = WorkspaceRegistry::new();
    assert_eq!(r.add("   ", p("w")), Err(RegistryError::EmptyName));
    assert!(r.is_empty());
}

#[test]
fn add_refuses_an_invalid_name() {
    let mut r = WorkspaceRegistry::new();
    for bad in ["bad/name", "con"] {
        assert!(matches!(
            r.add(bad, p("w")),
            Err(RegistryError::InvalidName { .. })
        ));
    }
    assert!(r.is_empty());
}

#[test]
fn add_refuses_a_name_in_use() {
    let mut r = registry(&["work"]);
    assert_eq!(
        r.add("WORK", p("other")),
        Err(RegistryError::Duplicate {
            name: "work".to_string()
        })
    );
    assert_eq!(r.len(), 1);
}

#[test]
fn the_first_workspace_becomes_current() {
    let r = registry(&["a", "b"]);
    assert_eq!(r.current_name(), Some("a"));
    assert_eq!(r.current().unwrap().0, "a");
}

#[test]
fn add_replaces_a_dangling_pointer() {
    let mut r = WorkspaceRegistry::from_parts("gone".to_string(), BTreeMap::new());
    r.add("a", p("a")).unwrap();
    assert_eq!(r.current_name(), Some("a"));
}

#[test]
fn a_new_workspace_gets_a_twelve_hex_key() {
    let r = registry(&["work"]);
    let key = key_of(&r, "work").unwrap();
    assert_eq!(key.len(), 12);
    assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(key, "work");
}

#[test]
fn workspaces_never_share_a_file_key() {
    let mut r = WorkspaceRegistry::new();
    for i in 0..50 {
        r.add(&format!("w{i}"), p("w")).unwrap();
    }
    let keys: std::collections::HashSet<String> =
        r.entries().map(|(n, e)| e.file_key_or(n)).collect();
    assert_eq!(keys.len(), 50);
}

#[test]
fn rename_keeps_the_file_key() {
    let mut r = registry(&["a"]);
    let before = key_of(&r, "a");
    assert_eq!(r.rename("a", "Z"), Ok("z".to_string()));
    assert_eq!(key_of(&r, "z"), before);
    assert!(!r.contains("a"));
}

#[test]
fn rename_pins_a_legacy_name_key() {
    let mut parts = BTreeMap::new();
    parts.insert("old".to_string(), legacy_entry(p("old")));
    let mut r = WorkspaceRegistry::from_parts("old".to_string(), parts);
    r.rename("old", "new").unwrap();
    assert_eq!(key_of(&r, "new"), Some("old".to_string()));
}

#[test]
fn rename_moves_the_current_pointer() {
    let mut r = registry(&["a", "b"]);
    r.rename("a", "c").unwrap();
    assert_eq!(r.current_name(), Some("c"));
}

#[test]
fn rename_refuses_a_name_in_use() {
    let mut r = registry(&["a", "b"]);
    let before = r.clone();
    assert_eq!(
        r.rename("a", "B"),
        Err(RegistryError::Duplicate {
            name: "b".to_string()
        })
    );
    assert_eq!(r, before);
}

#[test]
fn rename_to_the_same_name_changes_nothing() {
    let mut r = registry(&["a", "b"]);
    let before = r.clone();
    assert_eq!(r.rename("a", " A "), Ok("a".to_string()));
    assert_eq!(r, before);
}

#[test]
fn rename_of_a_missing_name_is_not_found() {
    let mut r = registry(&["a"]);
    assert_eq!(
        r.rename("nope", "x"),
        Err(RegistryError::NotFound {
            name: "nope".to_string()
        })
    );
}

#[test]
fn remove_refuses_the_current_workspace() {
    let mut r = registry(&["a", "b"]);
    assert_eq!(
        r.remove("a"),
        Err(RegistryError::IsCurrent {
            name: "a".to_string()
        })
    );
    assert!(r.contains("a"));
}

#[test]
fn remove_returns_the_entry() {
    let mut r = registry(&["a", "b"]);
    let key = key_of(&r, "b");
    let entry = r.remove("b").unwrap();
    assert_eq!(entry.file_key, key);
    assert!(!r.contains("b"));
}

#[test]
fn remove_of_a_missing_name_is_not_found() {
    let mut r = registry(&["a"]);
    assert!(matches!(
        r.remove("nope"),
        Err(RegistryError::NotFound { .. })
    ));
}

#[test]
fn switch_moves_the_pointer() {
    let mut r = registry(&["a", "b"]);
    r.switch("b").unwrap();
    assert_eq!(r.current_name(), Some("b"));
}

#[test]
fn switch_refuses_a_missing_name() {
    let mut r = registry(&["a"]);
    assert_eq!(
        r.switch("nope"),
        Err(RegistryError::NotFound {
            name: "nope".to_string()
        })
    );
    assert_eq!(r.current_name(), Some("a"));
}

#[test]
fn set_path_reports_a_move() {
    let mut r = registry(&["a"]);
    assert_eq!(r.set_path("a", p("a")), Ok(false));
    assert_eq!(r.set_path("a", p("elsewhere")), Ok(true));
    let e = r.get("a").unwrap();
    assert_eq!(e.path, p("elsewhere"));
    assert!(e.resolved_path.is_none());
    assert!(matches!(
        r.set_path("nope", p("x")),
        Err(RegistryError::NotFound { .. })
    ));
}

#[test]
fn repair_moves_a_dangling_pointer_to_the_first_name() {
    let mut parts = BTreeMap::new();
    parts.insert("b".to_string(), legacy_entry(p("b")));
    parts.insert("a".to_string(), legacy_entry(p("a")));
    let mut r = WorkspaceRegistry::from_parts("gone".to_string(), parts);
    assert_eq!(r.current_name(), None);
    assert!(r.repair_current());
    assert_eq!(r.current_name(), Some("a"));
}

#[test]
fn repair_clears_a_pointer_with_no_entries() {
    let mut r = WorkspaceRegistry::from_parts("gone".to_string(), BTreeMap::new());
    assert!(r.repair_current());
    assert_eq!(r.current_name_raw(), "");
}

#[test]
fn repair_keeps_an_empty_pointer_empty() {
    let mut r = WorkspaceRegistry::from_parts(String::new(), BTreeMap::new());
    assert!(!r.repair_current());
    let mut parts = BTreeMap::new();
    parts.insert("a".to_string(), legacy_entry(p("a")));
    let mut r = WorkspaceRegistry::from_parts(String::new(), parts);
    assert!(!r.repair_current());
    assert_eq!(r.current_name_raw(), "");
}

#[test]
fn current_is_none_when_empty() {
    let r = WorkspaceRegistry::new();
    assert!(r.current().is_none());
    assert!(r.current_name().is_none());
    assert!(r.current_workspace().is_none());
}

#[test]
fn current_workspace_opens_the_current_entry() {
    let r = registry(&["a"]);
    let ws = r.current_workspace().unwrap().unwrap();
    assert_eq!(ws.name(), "a");
}

#[test]
fn entries_come_in_name_order() {
    let r = registry(&["b", "c", "a"]);
    let names: Vec<&str> = r.entries().map(|(n, _)| n).collect();
    assert_eq!(names, ["a", "b", "c"]);
}
