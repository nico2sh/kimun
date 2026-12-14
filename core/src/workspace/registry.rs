//! The Workspace registry: the list of Workspace entries and the pointer to
//! the current one.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Workspace, WorkspaceEntry};
use crate::error::VaultError;
use crate::nfs::filename::{validate_filename, InvalidFilenameError};
use crate::system::SystemPath;

/// Why a registry operation was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistryError {
    #[error("Workspace name is empty.")]
    EmptyName,
    #[error("Workspace {error}")]
    InvalidName {
        name: String,
        error: InvalidFilenameError,
    },
    #[error("Workspace '{name}' already exists.")]
    Duplicate { name: String },
    #[error("Workspace '{name}' does not exist.")]
    NotFound { name: String },
    #[error("Workspace '{name}' is the current workspace.")]
    IsCurrent { name: String },
}

/// The list of Workspace entries and the pointer to the current one.
///
/// Core owns it as a plain value and enforces its rules, such as the name
/// format and unique names. Core never reads or writes it to storage. Each app
/// picks the file, the format and the place.
///
/// Deserializing runs no rule, as [`Self::from_parts`] does not. Call
/// [`Self::repair_current`] after it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceRegistry {
    /// The current name. Empty means none.
    #[serde(default)]
    current: String,
    /// Keyed by name. A `BTreeMap` keeps the order stable when an app saves it.
    #[serde(default)]
    workspaces: BTreeMap<String, WorkspaceEntry>,
}

impl WorkspaceRegistry {
    /// An empty registry. It is `const`, so an app can keep a `static` one.
    pub const fn new() -> Self {
        Self {
            current: String::new(),
            workspaces: BTreeMap::new(),
        }
    }

    /// Builds a registry from an app that stores the two parts in its own
    /// layout. No rule runs. Call [`Self::repair_current`] after it.
    pub fn from_parts(current: String, workspaces: BTreeMap<String, WorkspaceEntry>) -> Self {
        Self {
            current,
            workspaces,
        }
    }

    /// The stored pointer as written, empty when unset. Use it to write the
    /// pointer back.
    pub fn current_name_raw(&self) -> &str {
        &self.current
    }

    /// The current name. `None` when unset or when it names no entry.
    pub fn current_name(&self) -> Option<&str> {
        self.workspaces
            .get_key_value(self.current.as_str())
            .map(|(name, _)| name.as_str())
    }

    /// The current name and its entry.
    pub fn current(&self) -> Option<(&str, &WorkspaceEntry)> {
        self.workspaces
            .get_key_value(self.current.as_str())
            .map(|(name, entry)| (name.as_str(), entry))
    }

    /// The entry stored under exactly `name`.
    pub fn get(&self, name: &str) -> Option<&WorkspaceEntry> {
        self.workspaces.get(name)
    }

    /// Whether an entry is stored under exactly `name`.
    pub fn contains(&self, name: &str) -> bool {
        self.workspaces.contains_key(name)
    }

    /// Every entry, in name order.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &WorkspaceEntry)> {
        self.workspaces
            .iter()
            .map(|(name, entry)| (name.as_str(), entry))
    }

    /// How many workspaces there are.
    pub fn len(&self) -> usize {
        self.workspaces.len()
    }

    /// Whether there are no workspaces.
    pub fn is_empty(&self) -> bool {
        self.workspaces.is_empty()
    }

    /// Trims and lowercases `raw`, refuses an empty name, and checks it with
    /// [`validate_filename`]. It does not check whether the name is in use.
    pub fn normalize_name(raw: &str) -> Result<String, RegistryError> {
        let name = raw.trim().to_lowercase();
        if name.is_empty() {
            return Err(RegistryError::EmptyName);
        }
        validate_filename(&name).map_err(|error| RegistryError::InvalidName {
            name: name.clone(),
            error,
        })?;
        Ok(name)
    }

    /// Normalizes `raw` and refuses a name in use. For a form that checks a
    /// name before its folder is chosen.
    pub fn check_new_name(&self, raw: &str) -> Result<String, RegistryError> {
        let name = Self::normalize_name(raw)?;
        if self.workspaces.contains_key(&name) {
            return Err(RegistryError::Duplicate { name });
        }
        Ok(name)
    }

    /// Adds a workspace and returns the name it is stored under. The first
    /// entry becomes current. A dangling or empty pointer also moves to the
    /// new entry.
    pub fn add(&mut self, raw_name: &str, path: PathBuf) -> Result<String, RegistryError> {
        let name = self.check_new_name(raw_name)?;
        let entry = WorkspaceEntry {
            file_key: Some(self.fresh_file_key()),
            path,
            created: Utc::now(),
            quick_note_path: None,
            inbox_path: None,
            resolved_path: None,
        };
        self.workspaces.insert(name.clone(), entry);
        if self.current_name().is_none() {
            self.current = name.clone();
        }
        Ok(name)
    }

    /// Re-files the workspace at `old` under a new name and returns the stored
    /// name. A new name equal to `old` after normalizing changes nothing.
    ///
    /// No file on disk is touched. Renaming used to move the index file, a
    /// SQLite database, and Windows refuses to move a file while any handle is
    /// on it. Pinning [`WorkspaceEntry::file_key`] to the name the files were
    /// created under removes the move. The pin happens on the first rename
    /// only. The pointer follows when `old` is current.
    pub fn rename(&mut self, old: &str, raw_new: &str) -> Result<String, RegistryError> {
        if !self.workspaces.contains_key(old) {
            return Err(RegistryError::NotFound {
                name: old.to_string(),
            });
        }
        let new = Self::normalize_name(raw_new)?;
        if new == old {
            return Ok(new);
        }
        if self.workspaces.contains_key(&new) {
            return Err(RegistryError::Duplicate { name: new });
        }
        let mut entry = self.workspaces.remove(old).expect("checked above");
        if entry.file_key.is_none() {
            entry.file_key = Some(old.to_string());
        }
        self.workspaces.insert(new.clone(), entry);
        if self.current == old {
            self.current = new.clone();
        }
        Ok(new)
    }

    /// Removes a workspace and returns its entry. The current workspace is
    /// refused.
    pub fn remove(&mut self, name: &str) -> Result<WorkspaceEntry, RegistryError> {
        if !self.workspaces.contains_key(name) {
            return Err(RegistryError::NotFound {
                name: name.to_string(),
            });
        }
        if self.current == name {
            return Err(RegistryError::IsCurrent {
                name: name.to_string(),
            });
        }
        Ok(self.workspaces.remove(name).expect("checked above"))
    }

    /// Makes `name` the current workspace.
    pub fn switch(&mut self, name: &str) -> Result<(), RegistryError> {
        if !self.workspaces.contains_key(name) {
            return Err(RegistryError::NotFound {
                name: name.to_string(),
            });
        }
        self.current = name.to_string();
        Ok(())
    }

    /// Points the workspace at a new folder. Returns `true` when the effective
    /// path changed. Then the resolved path is cleared, so the app resolves
    /// it again.
    pub fn set_path(&mut self, name: &str, path: PathBuf) -> Result<bool, RegistryError> {
        let entry = self
            .workspaces
            .get_mut(name)
            .ok_or_else(|| RegistryError::NotFound {
                name: name.to_string(),
            })?;
        if *entry.effective_path() == path {
            return Ok(false);
        }
        entry.path = path;
        entry.resolved_path = None;
        Ok(true)
    }

    /// Fixes a pointer that names no entry. It moves to the first name, or to
    /// empty when there are no entries. An empty pointer stays empty. Returns
    /// `true` when the pointer changed.
    pub fn repair_current(&mut self) -> bool {
        if self.current.is_empty() || self.workspaces.contains_key(&self.current) {
            return false;
        }
        self.current = self.workspaces.keys().next().cloned().unwrap_or_default();
        true
    }

    /// Calls [`WorkspaceEntry::resolve_against`] on every entry.
    pub fn resolve_against(&mut self, base: &SystemPath) {
        for entry in self.workspaces.values_mut() {
            entry.resolve_against(base);
        }
    }

    /// The current entry, resolved. `None` without a current workspace.
    pub fn current_workspace(&self) -> Option<Result<Workspace, VaultError>> {
        self.current().map(|(name, entry)| entry.workspace(name))
    }

    /// A short, unused key for a new workspace's index and history files.
    ///
    /// Not the workspace's name. A name is a label the user owns. It can be
    /// renamed, freed and handed to a different workspace, and none of that
    /// should reach a file on disk. Naming files after it made a rename move
    /// an open SQLite database. It also made a reused name collide with the
    /// files of the workspace that had been renamed away from it.
    ///
    /// The key is random: the first twelve characters of a v4 UUID. It is drawn
    /// again while another entry already uses it, which also covers a key
    /// that survives from an older config.
    fn fresh_file_key(&self) -> String {
        let taken: HashSet<String> = self
            .workspaces
            .iter()
            .map(|(name, entry)| entry.file_key_or(name))
            .collect();
        loop {
            let key: String = Uuid::new_v4().simple().to_string()[..12].to_string();
            if !taken.contains(&key) {
                return key;
            }
        }
    }
}
