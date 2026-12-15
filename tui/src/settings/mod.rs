use crate::keys::action_shortcuts::ActionShortcuts;
use crate::keys::key_strike::KeyStrike;
use crate::settings::themes::Theme;
use crate::settings::workspace_config::{WorkspaceConfig, WorkspaceEntry};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use std::fs::{self, File};

/// Errors from loading and saving settings and themes. Typed at this seam so
/// callers can match on the failure; the binary's eyre top level (CLI, main)
/// wraps it automatically via `?`.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("cannot serialize settings: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("corrupt theme file: {0}")]
    CorruptTheme(toml::de::Error),
    #[error("config migration failed: {0}")]
    Migration(String),
    #[error(transparent)]
    System(#[from] kimun_core::system::SystemError),
}

/// Why [`update_registry_at`] or [`AppSettings::update_registry`] failed.
#[derive(Debug, thiserror::Error)]
pub enum RegistryUpdateError {
    /// The registry refused the change. Nothing was written.
    #[error(transparent)]
    Registry(#[from] RegistryError),
    /// The configuration could not be read or written.
    #[error("Couldn't save the workspaces: {0}")]
    Settings(#[from] SettingsError),
}

/// Reads the configuration at `path` again, applies `change` to its registry,
/// and writes it in one atomic write.
///
/// The read is the one [`AppSettings::update_gui_at`] does. The file is
/// migrated in memory. A file that does not parse is an error, and it is never
/// renamed to `.corrupt`. A missing file starts from the defaults. A `change`
/// that fails writes nothing. Returns the change's value and the
/// [`WrittenRegistry`].
pub fn update_registry_at<T>(
    path: PathBuf,
    change: impl FnOnce(&mut WorkspaceRegistry) -> Result<T, RegistryError>,
) -> Result<(T, WrittenRegistry), RegistryUpdateError> {
    let mut settings = if path.exists() {
        AppSettings::load_registry_source(path.clone())?
    } else {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            system::create_dir(parent).map_err(SettingsError::from)?;
        }
        AppSettings::defaults_for_config_file(path.clone())
    };
    let current_before = settings.registry().current_name_raw().to_string();
    let mut registry = settings.registry().clone();
    let value = change(&mut registry)?;
    settings.take_registry(registry);
    settings.write_to_disk()?;
    let mut written = settings.registry().clone();
    written.resolve_against(&AppSettings::config_base_dir(&path));
    Ok((
        value,
        WrittenRegistry {
            registry: written,
            current_before,
            switch: false,
        },
    ))
}

/// A registry as [`update_registry_at`] wrote it. A running copy takes it
/// with [`AppSettings::take_written_registry`].
#[derive(Clone, Debug, PartialEq)]
pub struct WrittenRegistry {
    /// The registry as written, with its paths resolved.
    pub registry: WorkspaceRegistry,
    /// The current pointer on disk before the change, as stored.
    pub current_before: String,
    /// The change was a switch that this copy made. This copy then takes
    /// the written pointer, also when the disk pointed there already. Set it
    /// with [`Self::as_switch`].
    pub switch: bool,
}

impl WrittenRegistry {
    /// Marks the change as a switch that this copy made.
    pub fn as_switch(mut self) -> Self {
        self.switch = true;
        self
    }
}

/// The registry of a copy without a workspace configuration.
static EMPTY_REGISTRY: WorkspaceRegistry = WorkspaceRegistry::new();

/// Shared settings handle — all screens and components reference the same instance.
pub type SharedSettings = Arc<RwLock<AppSettings>>;
use kimun_core::IndexFile;
use kimun_core::error::VaultError;
use kimun_core::workspace::{RegistryError, Workspace, WorkspaceRegistry};

use self::history::HistoryFile;
use self::session::SessionFile;
use kimun_core::nfs::{VaultPath, pinned_notes};
use kimun_core::system::{self, SystemPath};

use crate::keys::KeyBindings;
pub mod config_migration;
pub mod gui;
pub mod history;
pub mod icons;
pub mod session;
pub mod themes;
pub mod workspace_config;

// ---------------------------------------------------------------------------
// Sort settings types (shared between AppSettings and sorting UI)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortFieldSetting {
    Name,
    Title,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortOrderSetting {
    Ascending,
    Descending,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EditorBackendSetting {
    /// The built-in engine, keys applied directly.
    ///
    /// `alias` rather than a migration entry: `ConfigMigration::run` happens
    /// *after* deserialisation, so a config still saying `textarea` would fail to
    /// load before any migration could rewrite it. The alias upgrades on the next
    /// save, when the setting is written back as `plain`.
    #[default]
    #[serde(alias = "textarea")]
    Plain,
    Nvim,
    Vim,
}

/// What a bare `0x08` byte from the terminal means — see
/// [`crate::app::ctrl_h`] for why one byte has to stand for two keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CtrlHSetting {
    /// Let the session decide: the Ctrl-H chord on a terminal that can tell
    /// the two keys apart, Backspace on one whose erase character is `0x08`,
    /// the chord otherwise.
    #[default]
    Auto,
    /// Always Backspace. For a terminal whose Backspace key sends `0x08`
    /// without the tty's erase character saying so — a Konsole keytab, say.
    /// The Ctrl-H chord becomes unreachable; rebind the action to reach it.
    Backspace,
    /// Always the Ctrl-H chord, even where that leaves a `0x08` Backspace key
    /// unable to delete.
    Chord,
}

// pub mod theme;

/// Path to kimün's directory on this machine, creating it if needed — used by
/// the update module for the install marker and update-state file. The layout
/// (and the debug/release name) belongs to [`kimun_core::system`].
pub fn config_dir() -> Result<PathBuf, system::SystemError> {
    system::ensure_app_dir().map(SystemPath::into_path_buf)
}

const BASE_CONFIG_FILE: &str = "config.toml";
const THEMES_DIR: &str = "themes";

const CONFIG_HEADER: &str = "\
# ─── Kimün configuration ────────────────────────────────────────────────────
#
# KEY BINDINGS
# ────────────
# Supported combinations:
#   - ctrl and/or alt (with optional shift) + a letter (a-z)
#   - bare F-key (F1–F12, no modifier required)
# Any combo that does not follow these rules is silently ignored when loaded.
#
# Format per action:
#   ActionName = [\"<modifiers> & <letter>\", ...]
#
# Available modifiers (combine with +):  ctrl   alt   shift
#
# Examples:
#   Quit         = [\"ctrl&Q\"]            # Ctrl+Q
#   SearchNotes  = [\"ctrl&K\"]            # Ctrl+K
#   OpenNote     = [\"ctrl&O\"]            # Ctrl+O  (fuzzy file finder)
#   OpenSettings = [\"F4\", \"ctrl&,\"]     # F4 (Ctrl+, alias)
#   NewJournal   = [\"ctrl&J\"]            # Ctrl+J
#   NewEntry     = [\"ctrl&N\"]            # Ctrl+N  (menu: new note or directory)
#   NewNote      = [\"ctrl&E\"]            # unbound by default (ask for a name, create the note)
#   NewDirectory = [\"alt&N\"]             # unbound by default (ask for a name, create the directory)
#   FileOperations = [\"F2\"]              # F2  (open file-ops menu: delete/rename/move)
#   Leader       = [\"ctrl&B\"]            # Ctrl+B  (leader gateway: Ctrl+B f f, ...)
#   OpenCommandPalette = [\"ctrl&P\"]      # Ctrl+P  (every leader command, fuzzy)
#
# OTHER SETTINGS
# ──────────────
#   theme             = \"Gruvbox Dark\"   # or any built-in / custom theme name
#   leader_timeout_ms = 400               # hesitation before the which-key menu
#   ctrl_h            = \"auto\"            # auto | backspace | chord
#       What a bare 0x08 byte means. Backspace and Ctrl-H are the same byte
#       on terminals without the kitty keyboard protocol, so only one of the
#       two can work there. \"auto\" keeps the Ctrl-H chord unless the tty's
#       erase character is 0x08; set \"backspace\" if your Backspace key moves
#       focus instead of deleting, \"chord\" to always keep the chord.
#
# LEADER TREE OVERRIDES
# ─────────────────────
#   Remap, add, or remove leader sequences ([leader.bind]) and rename group
#   captions ([leader.labels]). Keys are the sequence AFTER the gateway;
#   bind values are action ids (see the cheatsheet) or \"none\" to unbind.
#   [leader.bind]
#   \"o f\" = \"find.files\"     # remap: leader o f now opens the file picker
#   \"x\"   = \"note.daily\"     # add:   leader x opens today's journal
#   \"g p\" = \"none\"           # remove the git-sync stub binding
#   [leader.labels]
#   \"f\"   = \"+search\"        # rename the +find group caption
#
# ─────────────────────────────────────────────────────────────────────────────
";

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct AppSettings {
    // Workspace layout
    #[serde(default)]
    pub config_version: u32,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub workspace_config: Option<WorkspaceConfig>,

    // Preserved fields
    #[serde(default)]
    pub theme: String,
    /// As written in the config file — may be relative, may start with `~`.
    #[serde(default = "default_cache_dir")]
    pub cache_dir: PathBuf,
    /// [`Self::cache_dir`] made absolute. Never optional: an unresolved cache
    /// dir means the index lands relative to the process's working directory,
    /// so the type does not let that state exist. `resolve_paths` overwrites
    /// it once the config file's directory is known; until then it is resolved
    /// against the default config directory.
    #[serde(skip, default = "default_cache_dir_resolved")]
    cache_dir_resolved: SystemPath,

    /// As written in the config file — see [`Self::cache_dir`].
    #[serde(default = "default_history_dir")]
    pub history_dir: PathBuf,
    /// [`Self::history_dir`] made absolute — see [`Self::cache_dir_resolved`].
    #[serde(skip, default = "default_history_dir_resolved")]
    history_dir_resolved: SystemPath,
    #[serde(skip, default = "yes")]
    needs_indexing: bool,
    #[serde(default = "default_keybindings")]
    pub key_bindings: KeyBindings,
    #[serde(default = "default_autosave_interval")]
    pub autosave_interval_secs: u64,
    /// Hesitation timeout (ms) before the which-key overlay reveals itself
    /// during a pending leader sequence. Sequences typed faster never wait.
    #[serde(default = "default_leader_timeout_ms")]
    pub leader_timeout_ms: u64,
    /// Leader-tree customization: `[leader.bind]` sequence→action-id
    /// overrides and `[leader.labels]` group captions. Applied over the
    /// built-in tree.
    #[serde(default)]
    pub leader: LeaderConfig,
    #[serde(default = "default_use_nerd_fonts")]
    pub use_nerd_fonts: bool,
    #[serde(default)]
    pub editor_backend: EditorBackendSetting,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nvim_path: Option<std::path::PathBuf>,
    #[serde(default = "default_sort_field")]
    pub default_sort_field: SortFieldSetting,
    #[serde(default = "default_sort_order")]
    pub default_sort_order: SortOrderSetting,
    #[serde(default = "default_journal_sort_field")]
    pub journal_sort_field: SortFieldSetting,
    #[serde(default = "default_journal_sort_order")]
    pub journal_sort_order: SortOrderSetting,
    #[serde(default)]
    pub group_directories: bool,
    /// What a bare `0x08` byte means: the Backspace key, or the Ctrl-H chord.
    /// Only one of the two can work on a terminal that spells them the same
    /// (see [`crate::app::ctrl_h`]); this picks which.
    #[serde(default)]
    pub ctrl_h: CtrlHSetting,
    /// The hosts the reader allowed for remote images, as plain names in lower
    /// case and ASCII form, without a port. No duplicates, in the order added.
    #[serde(default)]
    pub remote_image_hosts: Vec<String>,
    /// The `[gui]` table (ADR-0050 §5): the GUI's layout and key overrides.
    /// The TUI never reads it; it is kept as written so a TUI save
    /// round-trips it untouched, and left out of the file while empty.
    #[serde(default, skip_serializing_if = "gui::GuiSettings::is_empty")]
    pub gui: gui::GuiSettings,
    /// Custom config file path. `None` means use the default location.
    /// Not serialized — it's a runtime-only override.
    #[serde(skip)]
    pub config_file: Option<PathBuf>,
    /// This machine's `llm.toml`, found once when the app starts
    /// ([`crate::logic::preferences::llm_path`]). Ask
    /// ([`crate::ask::availability::resolve`]) and the AI provider section of
    /// Preferences read and write this file. `None` means there is no file to
    /// read or write, as in a test. Not serialized: runtime only.
    #[serde(skip)]
    pub llm_path: Option<SystemPath>,
}

fn default_keybindings() -> KeyBindings {
    let mut kb = KeyBindings::empty();
    // No formatting chords. Markdown formatting lives on the leader's `+text`
    // group (`Ctrl+B t b` / `t i` / `t s`) and nowhere else, because `Ctrl+I`
    // is byte 0x09 — Tab's byte — on every terminal without the kitty keyboard
    // protocol, and when the move was made no other Ctrl+letter was free: all
    // 26 were claimed by this table or by the editor's own clipboard and undo
    // chords, so Italic had nowhere to go. Keeping the old `Ctrl+B` and
    // `Ctrl+S` chords working while `Ctrl+I` silently indented was the
    // inconsistency worth removing, so all three moved rather than two
    // staying — which is what freed those letters again (`Ctrl+B` has since
    // been reclaimed below, for the gateway itself).
    //
    // The `Text(..)` actions are still bindable: they parse from a config file
    // and `editor_input::classify_tail` still claims them, so a user who wants
    // a direct chord back writes one line. `Text(Underline)`, `Link`, `Image`
    // and `ToggleHeader` are absent from the leader group too —
    // `emphasis_marker` implements none of them, so there is nothing yet to
    // reach.
    kb.batch_add()
        .with_ctrl()
        .add(KeyStrike::KeyK, ActionShortcuts::SearchNotes)
        .add(KeyStrike::KeyO, ActionShortcuts::OpenNote);

    // TUI navigation shortcuts (always Ctrl — terminal apps don't use Cmd/Meta).
    // NOTE: the `Quit` entry must match `crate::keys::default_quit_combo()`,
    // which the deserialize safety net uses to recover an unreachable app.
    kb.batch_add()
        .with_ctrl()
        // Ctrl-P is the command palette; settings live on Ctrl+Shift+P.
        .add(KeyStrike::KeyP, ActionShortcuts::OpenCommandPalette)
        .add(KeyStrike::KeyQ, ActionShortcuts::Quit)
        .add(KeyStrike::KeyJ, ActionShortcuts::NewJournal)
        // Drawer toggle. Deliberately not Ctrl-B: the toggle went to Ctrl-T
        // to leave Ctrl-B on Bold. Bold has since left the chord table for
        // the leader, and Ctrl-B now hosts the gateway itself — but the
        // toggle stays on Ctrl-T regardless: moving a chord people have in
        // their fingers would cost more than it gains.
        .add(KeyStrike::KeyT, ActionShortcuts::ToggleSidebar)
        .add(KeyStrike::KeyR, ActionShortcuts::OpenSortDialog)
        // Leader gateway. Not Ctrl-K, which stays the note browser. Ctrl-G
        // held the gateway until Ctrl-B freed up (formatting left for the
        // leader's own `+text` group); Ctrl-B is tmux's standard prefix, so
        // new installs get it as the gateway instead. Existing config.toml
        // files already have `Leader = ["ctrl&G"]` written from first run and
        // are unaffected — this only changes what a fresh install picks up.
        .add(KeyStrike::KeyB, ActionShortcuts::Leader)
        // FollowLink's always-works binding; Ctrl+Enter also follows on
        // kitty-protocol terminals (hardcoded in the editor screen). It sat
        // on Ctrl-N until New note took that chord (config v8 moves an
        // untouched binding along); Ctrl-U was free since the formatting
        // chords retired.
        .add(KeyStrike::KeyU, ActionShortcuts::FollowLink)
        .add(KeyStrike::KeyN, ActionShortcuts::NewEntry)
        // Save now, as in every editor; the leader's `n w` does the same.
        .add(KeyStrike::KeyS, ActionShortcuts::SaveNote)
        .add(KeyStrike::KeyH, ActionShortcuts::FocusSidebar)
        .add(KeyStrike::KeyL, ActionShortcuts::FocusEditor)
        .add(KeyStrike::KeyW, ActionShortcuts::QuickNote)
        // Ctrl-E opens (or switches the drawer to) the file browser; the
        // pure drawer toggle is Ctrl-T above. ToggleQueryPanel has no
        // default binding — FIND stays reachable via the rail and leader.
        .add(KeyStrike::KeyE, ActionShortcuts::OpenFileBrowser)
        .add(KeyStrike::KeyF, ActionShortcuts::FindInBuffer)
        // Copy the selected list row. Shares Ctrl-Y with the editor's redo,
        // resolved by focus: the shortcut tier only claims it away from the
        // editor. Sourced from `default_yank_combo` so SearchList,
        // which claims the same chord internally, cannot drift from it.
        .add(
            crate::keys::default_yank_combo().key,
            ActionShortcuts::YankRow,
        );

    // Settings — F4 (no modifier, reliable in all terminals) plus the classic
    // Ctrl+, kept as an alias. Ctrl+, doesn't transmit a distinct code on many
    // terminals outside the kitty protocol, so F4 is the dependable default.
    // (Ctrl+Shift+P collides with kitty's default hints-kitten chord prefix,
    // which holds the screen mid-chord, so it isn't used.)
    kb.batch_add()
        .add(KeyStrike::F4, ActionShortcuts::OpenPreferences);
    kb.batch_add()
        .with_ctrl()
        .add(KeyStrike::Comma, ActionShortcuts::OpenPreferences);

    // File operations menu (F2 — no modifier, reliable in all terminals).
    kb.batch_add()
        .add(KeyStrike::F2, ActionShortcuts::FileOperations);

    kb.batch_add()
        .add(KeyStrike::F3, ActionShortcuts::OpenSavedSearches);

    // Ask workspace (F6 — free key; the feature is inert without an AI provider).
    kb.batch_add().add(KeyStrike::F6, ActionShortcuts::OpenAsk);

    // Workspace switcher — F5 (moved off F4, which is now Settings).
    kb.batch_add()
        .add(KeyStrike::F5, ActionShortcuts::SwitchWorkspace);

    // Ctrl+D — save the current query to saved searches. Ctrl-only by design:
    // Ctrl+Shift is unreliable on some terminals and Ctrl+{A,C,V,X,Y,Z} are
    // claimed by the editor's own clipboard and undo chords. Ctrl+D was the
    // only free, terminal-safe combo when it was chosen; retiring the
    // formatting chords has since freed Ctrl+{I,S,U} as well (Ctrl+B is
    // taken again — it now hosts the leader gateway, above).
    kb.batch_add()
        .with_ctrl()
        .add(KeyStrike::KeyD, ActionShortcuts::SaveCurrentQuery);

    kb
}

/// Deletes a removed workspace's artifacts, returning the ones that would not
/// go, each with the reason.
///
/// A free function rather than a method so the caller can pull the artifacts
/// out with [`AppSettings::workspace_artifacts`], release the settings lock,
/// and delete outside it: `system::remove_file` waits out a handle another
/// process holds, and parking every settings reader for that wait is what the
/// "filesystem work before the lock" rule exists to avoid.
///
/// Best-effort by design. Whoever calls this has already decided the workspace
/// is going, so a stuck file is a leftover to report rather than a reason to
/// fail — and it is *returned*, because `tracing::warn!` in a CLI with no
/// subscriber attached goes nowhere.
pub fn delete_artifacts(index: &IndexFile, history: &HistoryFile) -> Vec<String> {
    let mut leftovers = Vec::new();
    // Every file the index is made of, not just the first that failed: a held
    // handle is normally on a sidecar, and naming only that one would send the
    // user to delete one file out of three.
    let stuck = index.remove();
    if stuck.is_empty() {
        tracing::info!("removed index {}", index);
    }
    for (path, e) in stuck {
        tracing::warn!("failed to remove {}: {}", path, e);
        leftovers.push(format!("  {path}\n    {e}"));
    }
    if let Err(e) = history.remove() {
        tracing::warn!("failed to remove history {}: {}", history, e);
        leftovers.push(format!("  {history}\n    {e}"));
    } else {
        tracing::info!("removed history {}", history);
    }
    // The session file rides along with the history (same directory, same
    // name), so every caller that deletes a workspace's artifacts clears it
    // without a signature change.
    let session = SessionFile::beside(history);
    if let Err(e) = session.remove() {
        tracing::warn!("failed to remove session {}: {}", session, e);
        leftovers.push(format!("  {session}\n    {e}"));
    } else {
        tracing::info!("removed session {}", session);
    }
    leftovers
}

fn yes() -> bool {
    true
}

fn default_autosave_interval() -> u64 {
    5
}

fn default_leader_timeout_ms() -> u64 {
    400
}

/// The `[leader]` config section: binding overrides + group captions.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LeaderConfig {
    /// `[leader.bind]`: sequence (after the gateway, e.g. `"o f"` / `"x"`) →
    /// action id (see the cheatsheet) or `"none"` to unbind.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub bind: std::collections::BTreeMap<String, String>,
    /// `[leader.labels]`: group sequence (e.g. `"f"`) → caption shown in the
    /// which-key overlay and cheatsheet.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub labels: std::collections::BTreeMap<String, String>,
}

impl AppSettings {
    /// Suggested directory for a first workspace (`~/kimun-notes`). `None`
    /// when the home directory cannot be determined.
    pub fn default_workspace_suggestion() -> Option<PathBuf> {
        system::home()
            .ok()
            .map(|h| h.join("kimun-notes").into_path_buf())
    }

    /// The leader tree with this config's `[leader]` overrides applied — the
    /// ONE constructor every surface (engine, which-key, cheatsheet, palette)
    /// must use, so they can never disagree.
    pub fn leader_tree(&self) -> crate::keys::leader::LeaderNode {
        let tree = crate::keys::leader::apply_overrides(
            crate::keys::leader::leader_tree(),
            self.leader
                .bind
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str())),
        );
        crate::keys::leader::apply_labels(
            tree,
            self.leader
                .labels
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str())),
        )
    }
}

fn default_cache_dir() -> PathBuf {
    PathBuf::from(".")
}

fn default_history_dir() -> PathBuf {
    PathBuf::from("history")
}

/// What relative `cache_dir` / `history_dir` values resolve against when no
/// config file anchors them: the default config directory, read *without*
/// creating it (settings that were never loaded from a file must not
/// materialise directories as a side effect of `Default`).
///
/// Anything absolute beats the alternative. The one thing these paths must
/// never fall back to is the raw relative form, which anchors on the process's
/// working directory: every kimün started from the same directory would then
/// share one index, and a first run would drop its index wherever the binary
/// happened to be launched. Hence the temp-dir fallback when even the home
/// directory is unknown.
fn default_settings_base_dir() -> SystemPath {
    system::app_dir().unwrap_or_else(|_| {
        let fallback = std::env::temp_dir().join("kimun");
        SystemPath::try_absolute(&fallback).unwrap_or_else(|_| system::log_dir())
    })
}

/// Resolved form of [`default_cache_dir`] for settings with no config file.
/// Also the `serde` default, so deserializing a config never yields an
/// unresolved path even before `resolve_paths` runs.
fn default_cache_dir_resolved() -> SystemPath {
    SystemPath::resolve(default_cache_dir(), &default_settings_base_dir())
}

/// Resolved form of [`default_history_dir`] — see [`default_cache_dir_resolved`].
fn default_history_dir_resolved() -> SystemPath {
    SystemPath::resolve(default_history_dir(), &default_settings_base_dir())
}

fn default_use_nerd_fonts() -> bool {
    false
}

fn default_sort_field() -> SortFieldSetting {
    SortFieldSetting::Name
}

fn default_sort_order() -> SortOrderSetting {
    SortOrderSetting::Ascending
}

fn default_journal_sort_field() -> SortFieldSetting {
    SortFieldSetting::Name
}

fn default_journal_sort_order() -> SortOrderSetting {
    SortOrderSetting::Descending
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            config_version: 0,
            workspace_config: None,
            theme: Default::default(),
            cache_dir: default_cache_dir(),
            cache_dir_resolved: default_cache_dir_resolved(),
            history_dir: default_history_dir(),
            history_dir_resolved: default_history_dir_resolved(),
            needs_indexing: true,
            key_bindings: default_keybindings(),
            autosave_interval_secs: default_autosave_interval(),
            leader_timeout_ms: default_leader_timeout_ms(),
            leader: LeaderConfig::default(),
            use_nerd_fonts: false,
            editor_backend: EditorBackendSetting::Plain,
            nvim_path: None,
            default_sort_field: default_sort_field(),
            default_sort_order: default_sort_order(),
            journal_sort_field: default_journal_sort_field(),
            journal_sort_order: default_journal_sort_order(),
            group_directories: false,
            ctrl_h: CtrlHSetting::default(),
            remote_image_hosts: Vec::new(),
            gui: gui::GuiSettings::default(),
            config_file: None,
            llm_path: None,
        }
    }
}

impl AppSettings {
    /// Whether the reader allowed remote images from `host`. The rule is the
    /// core one: an exact match, so a parent domain never allows a subdomain.
    pub fn host_allowed(&self, host: &str) -> bool {
        kimun_core::toolkit::host_listed(&self.remote_image_hosts, host)
    }

    /// Allow remote images from `host`. Stores the normalized name. Returns
    /// true when the list changed. A blank or invalid host is ignored.
    pub fn allow_host(&mut self, host: &str) -> bool {
        kimun_core::toolkit::allow_host(&mut self.remote_image_hosts, host)
    }

    /// Stop allowing remote images from `host`. Returns true when the list
    /// changed.
    pub fn forget_host(&mut self, host: &str) -> bool {
        kimun_core::toolkit::forget_host(&mut self.remote_image_hosts, host)
    }

    pub fn theme_list(&self) -> Vec<Theme> {
        let mut list = Theme::builtins();
        list.append(&mut Self::load_custom_themes());
        // Merge the user's default.toml override if present.
        if let Ok(custom_default) = Self::load_default_theme() {
            list.push(custom_default);
        }
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    }

    fn default_config_file_path() -> Result<PathBuf, SettingsError> {
        Ok(system::ensure_app_dir()?
            .join(BASE_CONFIG_FILE)
            .into_path_buf())
    }

    fn get_config_file_path(&self) -> Result<PathBuf, SettingsError> {
        if let Some(ref path) = self.config_file {
            Ok(path.clone())
        } else {
            Self::default_config_file_path()
        }
    }

    fn get_themes_path() -> Result<PathBuf, SettingsError> {
        Ok(system::ensure_app_dir()?.join(THEMES_DIR).into_path_buf())
    }

    fn load_theme_from_path(path: &std::path::Path) -> Result<Theme, SettingsError> {
        let theme_string = fs::read_to_string(path)?;
        match toml::from_str::<Theme>(&theme_string) {
            Ok(theme) => Ok(theme),
            Err(e) => {
                // Never delete a user-authored file over a typo — warn and
                // skip, exactly like load_custom_themes does.
                tracing::warn!("Skipping unparsable theme file {:?}: {}", path, e);
                Err(SettingsError::CorruptTheme(e))
            }
        }
    }

    fn load_default_theme() -> Result<Theme, SettingsError> {
        let theme_path = AppSettings::get_themes_path()?.join("default.toml");
        Self::load_theme_from_path(&theme_path)
    }

    fn load_custom_themes() -> Vec<Theme> {
        let mut themes = Vec::new();

        // Get themes directory, return empty vec if it fails
        let themes_path = match Self::get_themes_path() {
            Ok(path) => path,
            Err(_) => return themes,
        };

        // Read directory entries, return empty vec if it fails
        let entries =
            match SystemPath::try_absolute(&themes_path).and_then(|dir| system::read_dir(&dir)) {
                Ok(entries) => entries,
                Err(_) => return themes,
            };

        // Iterate through all entries in the themes directory
        for entry in entries {
            let path = entry.into_path_buf();

            // Skip if not a file
            if !path.is_file() {
                continue;
            }

            // Skip if not a .toml file
            if path.extension().and_then(|s| s.to_str()) != Some("toml") {
                continue;
            }

            // Skip default.toml
            if path.file_name().and_then(|s| s.to_str()) == Some("default.toml") {
                continue;
            }

            // Try to read and deserialize the theme file
            match fs::read_to_string(&path)
                .and_then(|s| toml::from_str::<Theme>(&s).map_err(std::io::Error::other))
            {
                Ok(theme) => themes.push(theme),
                Err(e) => tracing::warn!("Skipping theme file {:?}: {}", path, e),
            }
        }

        themes
    }

    /// Whether the startup update check is enabled. Lives in `[global]`.
    /// Defaults to on when no workspace config exists yet. Single source for
    /// the four read sites (startup, preferences, onboarding).
    pub fn update_check(&self) -> bool {
        self.workspace_config
            .as_ref()
            .map(|wc| wc.update_check)
            .unwrap_or(true)
    }

    /// Whether kimün captures the mouse for in-app use; defaults on when no
    /// workspace config exists yet. Read at startup (`app::run_tui`) and in preferences.
    pub fn mouse(&self) -> bool {
        self.workspace_config
            .as_ref()
            .map(|wc| wc.mouse)
            .unwrap_or(true)
    }

    /// Saves the settings. Two parts are taken from the file as it is now,
    /// not from this copy. The `[gui]` table is the GUI's (ADR-0050 §5), so
    /// a TUI that loaded before the GUI's last layout change does not revert
    /// it. The registry changes only through [`Self::update_registry`]
    /// (ADR-0090), so a save never brings back or drops a workspace. This
    /// copy takes the registry on disk too, with the pointer rule of
    /// [`Self::take_written_registry`]. A file that is missing or does not
    /// parse keeps this copy's table and registry.
    pub fn save_to_disk(&mut self) -> Result<(), SettingsError> {
        let path = self.get_config_file_path()?;
        self.with_disk_tables(&path).write_to_disk()
    }

    /// [`Self::save_to_disk`], refusing to replace a config file that exists
    /// but does not parse. For a frontend that loaded the config read-only
    /// (the GUI): what it could not read the user may still fix by hand, so
    /// it is never overwritten (nor renamed to `.corrupt`) on its behalf. A
    /// missing file is written.
    pub fn save_to_disk_if_parsable(&mut self) -> Result<(), SettingsError> {
        self.save_to_disk_if_parsable_with_gui(|_| {})
    }

    /// [`Self::save_to_disk_if_parsable`] with `edit` applied to the `[gui]`
    /// table written (the one on disk, as [`Self::save_to_disk`] keeps it;
    /// this copy's when the file is missing): for a desktop-app setting
    /// that lives in `[gui]` and is saved with the preferences. One write.
    /// The registry comes from the file, as in [`Self::save_to_disk`].
    pub fn save_to_disk_if_parsable_with_gui(
        &mut self,
        edit: impl FnOnce(&mut gui::GuiSettings),
    ) -> Result<(), SettingsError> {
        let path = self.get_config_file_path()?;
        if path.exists() {
            let body = std::fs::read_to_string(&path)?;
            if let Err(e) = toml::from_str::<AppSettings>(&body) {
                return Err(SettingsError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("{} does not parse ({e}); not overwritten", path.display()),
                )));
            }
            Self::check_workspace_tables(&path, &body)?;
        }
        let mut fresh = self.with_disk_tables(&path);
        edit(&mut fresh.gui);
        fresh.write_to_disk()
    }

    /// What a whole save writes: this copy, with the `[gui]` table and the
    /// registry of the file at `path` when it exists and parses. This copy
    /// takes that registry as well.
    ///
    /// A whole save does not move the pointer. So the disk pointer is passed
    /// as both the pointer before and the pointer after, and this copy keeps
    /// its own current workspace while that workspace is still on disk.
    fn with_disk_tables(&mut self, path: &std::path::Path) -> AppSettings {
        let mut fresh = self.clone();
        if let Some(gui) = Self::gui_on_disk(path) {
            fresh.gui = gui;
        }
        if let Some(disk) = Self::registry_on_disk(path)
            && disk != *self.registry()
        {
            fresh.take_registry(disk.clone());
            let current_before = disk.current_name_raw().to_string();
            self.take_written_registry(WrittenRegistry {
                registry: disk,
                current_before,
                switch: false,
            });
        }
        fresh
    }

    /// The `[gui]` table of the config at `path`, when it exists and parses.
    fn gui_on_disk(path: &std::path::Path) -> Option<gui::GuiSettings> {
        #[derive(serde::Deserialize)]
        struct GuiOnly {
            #[serde(default)]
            gui: gui::GuiSettings,
        }
        let body = std::fs::read_to_string(path).ok()?;
        toml::from_str::<GuiOnly>(&body).ok().map(|g| g.gui)
    }

    /// The registry of the config at `path`, read as [`update_registry_at`]
    /// reads it, when the file exists and parses. `None` also for a file
    /// whose workspace tables do not parse, so that a save keeps this copy's
    /// registry and not an empty one.
    fn registry_on_disk(path: &std::path::Path) -> Option<WorkspaceRegistry> {
        if !path.exists() {
            return None;
        }
        let settings = Self::load_registry_source(path.to_path_buf()).ok()?;
        Some(settings.registry().clone())
    }

    /// [`Self::load_read_only_migrated_from`] for a read whose registry is
    /// written back. A file with `[global]` or `[workspaces]` tables that
    /// do not parse is an error here, see [`Self::check_workspace_tables`].
    fn load_registry_source(path: PathBuf) -> Result<Self, SettingsError> {
        if path.exists() {
            let body = std::fs::read_to_string(&path)?;
            Self::check_workspace_tables(&path, &body)?;
        }
        Self::load_read_only_migrated_from(path)
    }

    /// Fails when `body` has a `[global]` or a `[workspaces]` table that does
    /// not parse. `workspace_config` is a flattened `Option`, so serde reads
    /// such a file as one without workspaces, with no error. Writing that
    /// copy back would empty the registry on disk.
    fn check_workspace_tables(path: &std::path::Path, body: &str) -> Result<(), SettingsError> {
        // A body that is not TOML at all fails the full parse, which reports it.
        let Ok(table) = toml::from_str::<toml::Table>(body) else {
            return Ok(());
        };
        if !table.contains_key("global") && !table.contains_key("workspaces") {
            return Ok(());
        }
        match toml::from_str::<WorkspaceConfig>(body) {
            Ok(_) => Ok(()),
            Err(e) => Err(SettingsError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "the workspaces in {} do not parse ({e}); not overwritten",
                    path.display()
                ),
            ))),
        }
    }

    /// Writes exactly these settings, `[gui]` included.
    fn write_to_disk(&self) -> Result<(), SettingsError> {
        tracing::debug!("Saving settings to disk");
        let settings_file_path = self.get_config_file_path()?;
        // Atomic: the config is rewritten on every preference change and on
        // every migration, and a truncated one is what the corrupt-config
        // branch below exists to clean up after.
        let body = format!("{CONFIG_HEADER}{}", toml::to_string(&self)?);
        system::replace_atomically(&settings_file_path, body.as_bytes())?;
        Ok(())
    }

    pub fn load_from_disk() -> Result<Self, SettingsError> {
        let settings_file_path = Self::default_config_file_path()?;

        if !settings_file_path.exists() {
            let default_settings = Self::defaults_for_config_file(settings_file_path);
            default_settings.write_to_disk()?;
            Ok(default_settings)
        } else {
            let mut settings_file = File::open(&settings_file_path)?;

            let mut toml = String::new();
            settings_file.read_to_string(&mut toml)?;

            match toml::from_str::<AppSettings>(toml.as_ref()) {
                Ok(mut setting) => {
                    setting.config_file = Some(settings_file_path.clone());
                    // Resolve ~ and relative paths against the config file's
                    // directory (see `config_base_dir` for why it is canonicalized).
                    setting.resolve_paths(&Self::config_base_dir(&settings_file_path));
                    // Exactly this copy: the migration may have repaired the
                    // pointer, and a save would take the old one from the file.
                    if config_migration::ConfigMigration::run(&mut setting)? {
                        setting.write_to_disk()?;
                    }
                    setting.merge_missing_default_bindings();
                    Ok(setting)
                }
                Err(e) => {
                    tracing::warn!(
                        "Config file at {:?} could not be parsed ({}). \
                         Renaming to .corrupt and starting with defaults.",
                        settings_file_path,
                        e
                    );
                    let corrupt_path = settings_file_path.with_extension("toml.corrupt");
                    let _ = system::move_file(&settings_file_path, &corrupt_path);
                    let defaults = Self::defaults_for_config_file(settings_file_path);
                    defaults.write_to_disk()?;
                    Ok(defaults)
                }
            }
        }
    }

    /// Reads the default config file without touching the disk: no file
    /// creation, no migration write-back, no `.corrupt` rename. A missing file
    /// yields in-memory defaults; an unparsable one is an error. For
    /// frontends that only consume settings (the GUI skeleton, ADR-0049 §6);
    /// anything that owns the config uses [`Self::load_from_disk`].
    ///
    /// **The result is NOT migrated**: neither `ConfigMigration::run` nor
    /// `merge_missing_default_bindings` is applied, so for an old-format file
    /// `workspace_config` and `key_bindings` may differ from what the TUI
    /// sees. Callers must only rely on fields whose meaning did not change
    /// across config versions (the GUI skeleton reads `theme` only).
    pub fn load_read_only() -> Result<Self, SettingsError> {
        Self::load_read_only_from(system::app_dir()?.join(BASE_CONFIG_FILE).into_path_buf())
    }

    /// [`Self::load_read_only`] plus what the TUI's load does in memory: the
    /// config migrations and the missing default bindings. Still writes
    /// nothing and renames nothing, so an old file stays as it is on disk
    /// (the TUI migrates it on its own start). For the GUI, which consumes
    /// `workspace_config` and `key_bindings`, not just the theme.
    pub fn load_read_only_migrated() -> Result<Self, SettingsError> {
        Self::load_read_only_migrated_from(
            system::app_dir()?.join(BASE_CONFIG_FILE).into_path_buf(),
        )
    }

    fn load_read_only_migrated_from(path: PathBuf) -> Result<Self, SettingsError> {
        let mut settings = Self::load_read_only_from(path)?;
        config_migration::ConfigMigration::run(&mut settings)?;
        settings.merge_missing_default_bindings();
        Ok(settings)
    }

    fn load_read_only_from(path: PathBuf) -> Result<Self, SettingsError> {
        if !path.exists() {
            return Ok(Self::defaults_for_config_file(path));
        }
        let mut toml_str = String::new();
        File::open(&path)?.read_to_string(&mut toml_str)?;
        let mut setting = toml::from_str::<AppSettings>(&toml_str)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        setting.config_file = Some(path.clone());
        setting.resolve_paths(&Self::config_base_dir(&path));
        Ok(setting)
    }

    /// Rewrites the `[gui]` table of the default config file with `edit`
    /// applied, through the same load, migrate and save path the TUI uses
    /// for any preference ([`Self::update_gui_at`]). For the GUI, whose own
    /// copy of the settings is read-only and unmigrated.
    pub fn update_gui(edit: impl FnOnce(&mut gui::GuiSettings)) -> Result<(), SettingsError> {
        Self::update_gui_at(Self::default_config_file_path()?, edit)
    }

    /// Rewrites the `[gui]` table of the config at `path`: the file is read
    /// fresh (so whatever the TUI saved meanwhile is kept), migrated and
    /// completed as [`Self::load_from_file`] does, edited, and saved
    /// atomically. A file that does not parse is left alone and reported,
    /// never renamed to `.corrupt` on the GUI's behalf.
    ///
    /// The file is read once. A missing one is created with the defaults
    /// plus the edit, in one write.
    pub fn update_gui_at(
        path: PathBuf,
        edit: impl FnOnce(&mut gui::GuiSettings),
    ) -> Result<(), SettingsError> {
        let mut settings = if path.exists() {
            // Parse errors come back as errors: no `.corrupt` rename here.
            // What `load_from_file` does after parsing; the write below
            // saves the migration along with the edit. Workspace tables
            // that do not parse are an error too: the write would drop them.
            Self::load_registry_source(path)?
        } else {
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                system::create_dir(parent)?;
            }
            Self::defaults_for_config_file(path)
        };
        edit(&mut settings.gui);
        // Not `save_to_disk`: that keeps the `[gui]` on disk, and this edit
        // is the one that must land.
        settings.write_to_disk()
    }

    pub fn load_from_file(path: PathBuf) -> Result<Self, SettingsError> {
        // A bare filename (`--config kimun.toml`) has an *empty* parent, not
        // no parent. Creating it is a no-op the OS accepts, but canonicalizing
        // "" fails, so the empty case has to be filtered out here — otherwise
        // every such invocation aborts before the config is even read.
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            system::create_dir(parent)?;
        }
        if !path.exists() {
            let default_settings = Self::defaults_for_config_file(path);
            default_settings.write_to_disk()?;
            return Ok(default_settings);
        }
        let mut toml_str = String::new();
        File::open(&path)?.read_to_string(&mut toml_str)?;
        match toml::from_str::<AppSettings>(&toml_str) {
            Ok(mut setting) => {
                setting.config_file = Some(path.clone());

                // Resolve ~ and relative paths against the config file's
                // directory (see `config_base_dir` for why it is canonicalized).
                setting.resolve_paths(&Self::config_base_dir(&path));

                // Run config migrations (keybinding moves, v3 onwards).
                // Exactly this copy: the migration may have repaired the
                // pointer, and a save would take the old one from the file.
                if config_migration::ConfigMigration::run(&mut setting)? {
                    setting.write_to_disk()?;
                }

                setting.merge_missing_default_bindings();
                Ok(setting)
            }
            Err(e) => {
                tracing::warn!(
                    "Config file at {:?} could not be parsed ({}). \
                     Renaming to .corrupt and starting with defaults.",
                    path,
                    e
                );
                let corrupt_path = path.with_extension("toml.corrupt");
                let _ = system::move_file(&path, &corrupt_path);
                let defaults = Self::defaults_for_config_file(path);
                defaults.write_to_disk()?;
                Ok(defaults)
            }
        }
    }

    /// Fills in defaults from `default_keybindings()` that are absent in the
    /// loaded config: actions with no binding at all, plus default combos
    /// added in newer versions (e.g. Ctrl-B for the drawer toggle) — as long
    /// as the combo is not already bound to *any* action. Existing
    /// user-customised bindings are never overwritten.
    fn merge_missing_default_bindings(&mut self) {
        let defaults = default_keybindings().to_hashmap();
        let mut current = self.key_bindings.to_hashmap();
        let mut bound: std::collections::HashSet<_> = current.values().flatten().cloned().collect();
        for (action, combos) in defaults {
            match current.entry(action) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    // Never steal a combo the user has bound to something
                    // else — insert only the free ones, and claim them so a
                    // later default in this pass cannot double-bind.
                    let free: Vec<_> = combos.into_iter().filter(|c| !bound.contains(c)).collect();
                    if !free.is_empty() {
                        bound.extend(free.iter().copied());
                        e.insert(free);
                    }
                }
                std::collections::hash_map::Entry::Occupied(mut e) => {
                    for combo in combos {
                        if !bound.contains(&combo) && !e.get().contains(&combo) {
                            bound.insert(combo);
                            e.get_mut().push(combo);
                        }
                    }
                }
            }
        }
        self.key_bindings = KeyBindings::from_hashmap(current);
    }

    /// The registry, or an empty one without a workspace configuration.
    pub fn registry(&self) -> &WorkspaceRegistry {
        self.workspace_config
            .as_ref()
            .map_or(&EMPTY_REGISTRY, |wc| &wc.registry)
    }

    /// Replaces this copy's registry, current pointer included. For a
    /// registry a change wrote, use [`Self::take_written_registry`]. Creates
    /// the workspace configuration, with `config_version` set to
    /// [`CURRENT_CONFIG_VERSION`], when there is none.
    ///
    /// Flags a reindex when the current workspace keeps its name and its
    /// folder changed.
    ///
    /// [`CURRENT_CONFIG_VERSION`]: config_migration::CURRENT_CONFIG_VERSION
    pub fn take_registry(&mut self, registry: WorkspaceRegistry) {
        let before = Self::current_folder(self.registry());
        let after = Self::current_folder(&registry);
        if let (Some(before), Some(after)) = (before, after)
            && before.0 == after.0
            && before.1 != after.1
        {
            self.needs_indexing = true;
        }
        match self.workspace_config.as_mut() {
            Some(wc) => wc.registry = registry,
            None => {
                self.config_version = config_migration::CURRENT_CONFIG_VERSION;
                self.workspace_config = Some(WorkspaceConfig {
                    registry,
                    ..WorkspaceConfig::new_empty()
                });
            }
        }
    }

    /// The current name and folder of `registry`.
    fn current_folder(registry: &WorkspaceRegistry) -> Option<(String, PathBuf)> {
        registry
            .current()
            .map(|(name, entry)| (name.to_string(), entry.effective_path().clone()))
    }

    /// [`update_registry_at`] on this copy's config file, then
    /// [`Self::take_written_registry`]. A failure changes nothing in this copy.
    pub fn update_registry<T>(
        &mut self,
        change: impl FnOnce(&mut WorkspaceRegistry) -> Result<T, RegistryError>,
    ) -> Result<T, RegistryUpdateError> {
        // A unit test without a config file would write the developer's own.
        #[cfg(test)]
        assert!(
            self.config_file.is_some(),
            "a test changes the registry of its own config file"
        );
        let path = self.get_config_file_path()?;
        let (value, written) = update_registry_at(path, change)?;
        self.take_written_registry(written);
        Ok(value)
    }

    /// Makes `name` the current workspace, on disk and in this copy. Use it
    /// for every switch, not [`Self::update_registry`]. The disk can point at
    /// `name` already, because another app switched there. A plain change
    /// then looks like no switch, and this copy keeps its own workspace.
    pub fn switch_workspace(&mut self, name: &str) -> Result<(), RegistryUpdateError> {
        #[cfg(test)]
        assert!(
            self.config_file.is_some(),
            "a test changes the registry of its own config file"
        );
        let path = self.get_config_file_path()?;
        let ((), written) = update_registry_at(path, |r| r.switch(name))?;
        self.take_written_registry(written.as_switch());
        Ok(())
    }

    /// Takes a registry that a change wrote, but keeps this copy's own
    /// current workspace: the one this app has open. Another app can move the
    /// pointer on disk, and this copy must not follow it silently.
    ///
    /// This copy takes the pointer from the written registry in four cases.
    /// The change was a switch that this copy made
    /// ([`WrittenRegistry::switch`]). The change pointed the disk at another
    /// workspace (a switch, the first add). This copy's current workspace is
    /// gone from the written registry. This copy has no current workspace.
    ///
    /// A rename keeps the file key of a workspace. So when this copy's
    /// current name is gone, the entry with the same file key is the same
    /// workspace under its new name, and this copy keeps it open. A rename
    /// of the workspace current on disk moves the pointer on disk too, but
    /// it is no switch. This copy keeps its own workspace then.
    ///
    /// Only memory follows this rule. The pointer on disk is the one written.
    pub fn take_written_registry(&mut self, written: WrittenRegistry) {
        let WrittenRegistry {
            mut registry,
            current_before,
            switch,
        } = written;
        // A switch leaves the old target in the registry. A rename does not.
        let switched_on_disk = current_before != registry.current_name_raw()
            && (current_before.is_empty() || registry.contains(&current_before));
        if !switch
            && !switched_on_disk
            && let Some((own, entry)) = self.registry().current()
            && registry.switch(own).is_err()
        {
            let own_key = entry.file_key_or(own);
            let renamed = registry
                .entries()
                .find(|(name, entry)| entry.file_key_or(name) == own_key)
                .map(|(name, _)| name.to_string());
            // Without a match the workspace is gone. The disk pointer stays.
            if let Some(renamed) = renamed {
                let _ = registry.switch(&renamed);
            }
        }
        self.take_registry(registry);
    }

    /// The path of this copy's config file: the one it was loaded from, or
    /// the default location.
    pub fn config_file_path(&self) -> Result<PathBuf, SettingsError> {
        self.get_config_file_path()
    }

    /// The current workspace, resolved. `None` without a current workspace.
    /// `Err` when the entry's path cannot be used.
    pub fn current_workspace(&self) -> Option<Result<Workspace, VaultError>> {
        self.registry().current_workspace()
    }

    /// Resolve the active workspace's path. Returns `None` if no workspace is
    /// configured.
    pub fn resolve_workspace_path(&self) -> Option<SystemPath> {
        let raw = self
            .registry()
            .current()
            .map(|(_, entry)| entry.effective_path().clone())?;
        // Config paths are made absolute by `resolve_paths` on load. One that
        // still is not cannot name a vault on this machine, so it is reported
        // as "no workspace" rather than opened relative to wherever the
        // process happens to be running.
        match SystemPath::try_absolute(&raw) {
            Ok(path) => Some(path),
            Err(e) => {
                tracing::warn!("ignoring unusable workspace path {raw:?}: {e}");
                None
            }
        }
    }

    /// Resolve `~` and relative paths in workspace entries.
    /// Relative paths are resolved against `base` (typically the config file's
    /// parent directory). Called once after deserialization.
    fn resolve_paths(&mut self, base: &SystemPath) {
        // Workspace entries — populate resolved_path, keep original path intact.
        if let Some(ref mut wc) = self.workspace_config {
            wc.registry.resolve_against(base);
        }
        self.cache_dir_resolved = SystemPath::resolve(&self.cache_dir, base);
        self.history_dir_resolved = SystemPath::resolve(&self.history_dir, base);
    }

    /// Freshly defaulted settings for a config file that could not be loaded —
    /// one that does not exist yet, or one too corrupt to parse — with
    /// `config_file` pointing at it and its relative paths resolved against
    /// its directory.
    ///
    /// The resolve is the whole point: `cache_dir` / `history_dir` default to
    /// `.` and `history`, and [`Self::default`] can only anchor them on the
    /// *default* config directory. A config file elsewhere (`--config`) must
    /// re-anchor them on its own directory, or its workspaces' indexes land
    /// next to somebody else's.
    fn defaults_for_config_file(path: PathBuf) -> Self {
        let base = Self::config_base_dir(&path);
        let mut settings = Self {
            config_file: Some(path),
            ..Self::default()
        };
        settings.resolve_paths(&base);
        settings
    }

    /// The directory a config file's relative paths resolve against, in the
    /// canonical form [`Self::resolve_paths`] expects as its `base`.
    ///
    /// Canonicalized up front (the directory exists — we only ever ask this of
    /// a config file we just read): `expand_path` canonicalizes a relative
    /// path's *result* only when that exact target already exists on disk (e.g.
    /// `cache_dir = "."`), so an as-yet-uncreated one (e.g. `history_dir`
    /// before its first write) would otherwise resolve against this
    /// directory's raw form and silently disagree with the paths resolved once
    /// the target does exist (`/var/...` vs macOS's real `/private/var/...`).
    ///
    /// [`Path::parent`] yields `Some("")` — not `None` — for a bare filename
    /// (`--config kimun.toml`), so the empty parent falls back to `.` next to
    /// the no-parent case; without that, `base` would be empty and relative
    /// settings paths would never become absolute.
    ///
    /// [`Path::parent`]: std::path::Path::parent
    fn config_base_dir(config_file: &std::path::Path) -> SystemPath {
        let dir = config_file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        // `.` (a bare `--config kimun.toml`) is the one place resolving
        // against the working directory is what the user meant: they named
        // the file from there moments ago.
        SystemPath::canonical(dir)
            .or_else(|_| {
                let cwd = std::env::current_dir().unwrap_or_default();
                SystemPath::try_absolute(cwd.join(dir))
            })
            .unwrap_or_else(|_| default_settings_base_dir())
    }

    pub fn set_theme(&mut self, theme: String) {
        self.theme = theme;
    }

    pub fn report_indexed(&mut self) {
        self.needs_indexing = false;
    }

    pub fn needs_indexing(&self) -> bool {
        self.needs_indexing
    }

    pub fn add_path_history(&self, note_path: &VaultPath) {
        if !note_path.is_note() {
            return;
        }
        let Some(history) = self.current_history() else {
            return;
        };
        if let Err(e) = history.push(note_path) {
            tracing::warn!("failed to write history {history}: {e}");
        }
    }

    /// Follows a rename or move done inside kimün — of a note, or of a
    /// directory and every note beneath it — so the history keeps pointing
    /// at the notes. Same rules as pinned notes.
    pub fn follow_rename_in_history(&self, from: &VaultPath, to: &VaultPath) {
        self.edit_path_history(|paths| {
            if from.is_note() {
                pinned_notes::rewrite_note_rename(paths, from, to)
            } else {
                pinned_notes::rewrite_directory_rename(paths, from, to)
            }
        });
    }

    /// Follows a delete done inside kimün — of a note, or of a directory and
    /// every note beneath it — so the history stops offering it.
    pub fn follow_delete_in_history(&self, path: &VaultPath) {
        self.edit_path_history(|paths| {
            if path.is_note() {
                pinned_notes::remove(paths, path)
            } else {
                pinned_notes::remove_under_directory(paths, path)
            }
        });
    }

    /// Applies `f` to the current workspace's history, writing it back when
    /// `f` reports a change. Read and rewritten in one go, so an edit never
    /// lands on a list loaded before some other write.
    pub fn edit_path_history(&self, f: impl FnOnce(&mut Vec<VaultPath>) -> bool) {
        let Some(history) = self.current_history() else {
            return;
        };
        if let Err(e) = history.edit(f) {
            tracing::warn!("failed to write history {history}: {e}");
        }
    }

    /// The current workspace's history file; `None` with no workspace.
    fn current_history(&self) -> Option<HistoryFile> {
        self.current_workspace_name()
            .map(|name| self.history_for(&name))
    }

    /// The stored current name, `None` when it is unset.
    pub fn current_workspace_name(&self) -> Option<String> {
        let raw = self.registry().current_name_raw();
        (!raw.is_empty()).then(|| raw.to_string())
    }

    /// The directory workspace cache files live in.
    pub fn cache_dir_resolved(&self) -> &SystemPath {
        &self.cache_dir_resolved
    }

    /// The directory workspace history files live in.
    pub fn history_dir_resolved(&self) -> &SystemPath {
        &self.history_dir_resolved
    }

    /// What the named workspace's files are called on disk.
    ///
    /// Its name, until the workspace is renamed — from then on the name it had
    /// when its files were created (see [`WorkspaceEntry::file_key`]). Falling
    /// back to the name when there is no entry is what lets `workspace init`
    /// name the index before the entry exists.
    ///
    /// [`WorkspaceEntry::file_key`]: workspace_config::WorkspaceEntry::file_key
    fn file_key_for(&self, workspace_name: &str) -> String {
        self.registry()
            .get(workspace_name)
            .map(|entry| entry.file_key_or(workspace_name))
            .unwrap_or_else(|| workspace_name.to_string())
    }

    /// The named workspace's index file.
    ///
    /// Returns the artifact, not a path: what the file is called, and which
    /// journal siblings it carries, is [`IndexFile`]'s business. Caller
    /// must have already validated `workspace_name` via
    /// `kimun_core::nfs::filename::validate_filename`.
    pub fn index_for(&self, workspace_name: &str) -> IndexFile {
        IndexFile::in_dir(&self.cache_dir_resolved, &self.file_key_for(workspace_name))
    }

    /// The named workspace's history file — the artifact, not a path, for the
    /// same reason as [`Self::index_for`]. Caller must have already validated
    /// `workspace_name`.
    pub fn history_for(&self, workspace_name: &str) -> HistoryFile {
        HistoryFile::in_dir(
            &self.history_dir_resolved,
            &self.file_key_for(workspace_name),
        )
    }

    /// The named workspace's session file, beside its history and under the
    /// same `file_key`, so a rename keeps it exactly as it keeps the history.
    pub fn session_for(&self, workspace_name: &str) -> SessionFile {
        SessionFile::in_dir(
            &self.history_dir_resolved,
            &self.file_key_for(workspace_name),
        )
    }

    /// Everything on disk that belongs to the named workspace.
    ///
    /// Must be read *before* the entry is dropped from `workspace_config`:
    /// both file names come from its [`file_key`], so removing the entry first
    /// strands them under a name nothing can map back to a workspace. Pure and
    /// cheap, so the caller can take these, release the settings lock, and do
    /// the deleting outside it — see [`delete_artifacts`].
    ///
    /// [`file_key`]: workspace_config::WorkspaceEntry::file_key
    pub fn workspace_artifacts(&self, workspace_name: &str) -> (IndexFile, HistoryFile) {
        (
            self.index_for(workspace_name),
            self.history_for(workspace_name),
        )
    }

    /// The Index and History files of a removed entry, from its file key.
    /// For the entry a registry change returned, after it left the registry.
    pub fn artifacts_of(&self, name: &str, entry: &WorkspaceEntry) -> (IndexFile, HistoryFile) {
        let key = entry.file_key_or(name);
        (
            IndexFile::in_dir(&self.cache_dir_resolved, &key),
            HistoryFile::in_dir(&self.history_dir_resolved, &key),
        )
    }

    /// Returns the last-visited paths for the current workspace.
    pub fn current_last_paths(&self) -> Vec<VaultPath> {
        self.current_history()
            .map(|history| history.load())
            .unwrap_or_default()
    }

    /// Defaults with `name` as the current workspace (rooted at `workspace`),
    /// and both the history files and the config file kept in `scratch_dir`,
    /// so a test never touches the real config directory — opening a note
    /// saves the settings, and with no `config_file` that save lands in the
    /// developer's own `config.toml`.
    #[cfg(test)]
    pub(crate) fn for_test_workspace(
        name: &str,
        workspace: &SystemPath,
        scratch_dir: SystemPath,
    ) -> Self {
        let mut wc = WorkspaceConfig::new_empty();
        wc.registry
            .add(name, workspace.clone().into_path_buf())
            .unwrap();
        Self {
            workspace_config: Some(wc),
            config_file: Some(scratch_dir.join("config.toml").into_path_buf()),
            history_dir_resolved: scratch_dir,
            ..Self::default()
        }
    }

    /// Seeds the current workspace's history with `paths`, newest first.
    #[cfg(test)]
    pub(crate) fn seed_test_history(&self, paths: &[&str]) {
        let paths: Vec<VaultPath> = paths.iter().map(|p| VaultPath::new(*p)).collect();
        self.current_history().unwrap().write(&paths).unwrap();
    }

    /// Build the icon set for the current `use_nerd_fonts` setting.
    pub fn icons(&self) -> icons::Icons {
        icons::Icons::new(self.use_nerd_fonts)
    }

    /// The chords bound to [`ActionShortcuts::YankRow`], for handing to a
    /// [`SearchList`](crate::components::search_list::SearchList) so a rebinding
    /// reaches the list surfaces. Empty when the user unbound it.
    pub fn yank_combos(&self) -> Vec<crate::keys::key_combo::KeyCombo> {
        self.key_bindings.combos_for(&ActionShortcuts::YankRow)
    }

    /// Name of the theme the app is effectively using: the configured name,
    /// or the default theme's name when none is configured. Single owner of
    /// the empty-name fallback rule — use this instead of re-deriving it.
    pub fn effective_theme_name(&self) -> String {
        if self.theme.is_empty() {
            Theme::default().name
        } else {
            self.theme.clone()
        }
    }

    /// Resolve the active theme by name, falling back to the default.
    ///
    /// The resolved theme is adapted to the terminal's color depth (truecolor
    /// themes are quantized on 256-color terminals and mapped to role-semantic
    /// ANSI slots on 16-color terminals).
    pub fn get_theme(&self) -> Theme {
        let theme = if self.theme.is_empty() {
            Theme::default()
        } else {
            self.theme_list()
                .into_iter()
                .find(|t| t.name == self.theme)
                .unwrap_or_default()
        };
        theme.adapt_to_terminal()
    }
}

/// Path helpers shared by this file's test modules.
#[cfg(test)]
mod test_paths {
    use std::path::PathBuf;

    /// Builds a genuinely absolute path for the host from `/`-separated
    /// components.
    ///
    /// A literal like `"/config/dir"` is absolute on Unix but merely *rooted*
    /// on Windows, where [`Path::is_absolute`] also wants a prefix (`C:\`).
    /// Passing the literal straight in doesn't just weaken these tests there,
    /// it inverts them: `expand_path` sees a relative path, rebases it onto
    /// `base`, and the `is_absolute` assertion then fails on behavior that is
    /// in fact correct.
    ///
    /// [`Path::is_absolute`]: std::path::Path::is_absolute
    pub(super) fn absolute(unix_style: &str) -> PathBuf {
        let trimmed = unix_style.trim_start_matches('/');
        if cfg!(windows) {
            PathBuf::from(format!("C:\\{}", trimmed.replace('/', "\\")))
        } else {
            PathBuf::from(format!("/{trimmed}"))
        }
    }

    /// The same path as a TOML string literal's contents — Windows separators
    /// have to survive TOML's own escaping.
    pub(super) fn absolute_toml(unix_style: &str) -> String {
        absolute(unix_style).to_string_lossy().replace('\\', "\\\\")
    }
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    #[test]
    fn default_workspace_suggestion_is_under_home() {
        let suggestion = AppSettings::default_workspace_suggestion();
        if let Some(p) = suggestion {
            assert!(p.ends_with("kimun-notes"));
            assert!(p.is_absolute());
        }
        // None is acceptable only when the platform has no home dir.
    }

    #[test]
    fn load_theme_from_nonexistent_path_returns_err_without_creating_file() {
        // RED: fails to compile because load_theme_from_path doesn't exist.
        // GREEN: method exists, returns Err, and does NOT create the file.
        let path = std::env::temp_dir().join("kimun_tdd_test_theme_absent.toml");
        let _ = std::fs::remove_file(&path); // ensure clean state

        let result = AppSettings::load_theme_from_path(&path);

        assert!(result.is_err(), "should return Err when file is absent");
        assert!(!path.exists(), "must not create the file as a side effect");
    }

    #[test]
    fn load_theme_from_corrupt_path_returns_err_without_recreating_file() {
        // After a corrupt file is removed, no replacement must be written.
        let path = std::env::temp_dir().join("kimun_tdd_test_theme_corrupt.toml");
        std::fs::write(&path, b"not valid toml {{{{").unwrap();

        let result = AppSettings::load_theme_from_path(&path);

        assert!(result.is_err(), "should return Err for corrupt TOML");
        // The user's file must SURVIVE a parse error (a typo must never
        // delete a hand-authored theme).
        assert!(path.exists(), "corrupt theme file must not be deleted");
        std::fs::remove_file(&path).ok();
    }

    /// New note takes the chord FollowLink used to hold, so both are pinned:
    /// a default table cannot bind one chord twice (the builder panics), and
    /// this fixes which action got which.
    #[test]
    fn new_note_and_directory_have_defaults_and_follow_link_moved() {
        use crate::keys::key_combo::{KeyCombo, KeyModifiers};
        use crate::keys::key_strike::KeyStrike;

        let kb = default_keybindings();
        let ctrl = KeyModifiers::new().and_ctrl();
        let alt = KeyModifiers::new().and_alt();
        assert_eq!(
            kb.get_action(&KeyCombo::new(ctrl, KeyStrike::KeyN)),
            Some(ActionShortcuts::NewEntry)
        );
        assert_eq!(
            kb.get_action(&KeyCombo::new(ctrl, KeyStrike::KeyU)),
            Some(ActionShortcuts::FollowLink)
        );
        assert_eq!(kb.get_action(&KeyCombo::new(alt, KeyStrike::KeyN)), None);
    }

    #[test]
    fn default_keybindings_quit_matches_canonical_combo() {
        let kb = default_keybindings();
        let combo = crate::keys::default_quit_combo();
        assert_eq!(
            kb.get_action(&combo),
            Some(ActionShortcuts::Quit),
            "default_keybindings() must bind default_quit_combo() to Quit so the \
             deserialize safety net can recover an unreachable app"
        );
    }

    #[test]
    fn autosave_interval_defaults_to_five() {
        let settings = AppSettings::default();
        assert_eq!(settings.autosave_interval_secs, 5);
    }

    #[test]
    fn autosave_interval_deserializes_from_toml() {
        let toml = "autosave_interval_secs = 30\n";
        let settings: AppSettings = toml::from_str(toml).unwrap();
        assert_eq!(settings.autosave_interval_secs, 30);
    }

    #[test]
    fn autosave_interval_defaults_when_missing_from_toml() {
        let toml = ""; // no autosave_interval_secs key
        let settings: AppSettings = toml::from_str(toml).unwrap();
        assert_eq!(settings.autosave_interval_secs, 5);
    }

    /// Verify the full load path: TOML with FileOperations = ["F2"] → keybinding lookup.
    #[test]
    fn f2_file_operations_survives_toml_deserialize() {
        use crate::keys::key_combo::{KeyCombo, KeyModifiers};
        use crate::keys::key_strike::KeyStrike;

        let toml = r#"
[key_bindings]
FileOperations = ["F2"]
"#;
        let settings: AppSettings = toml::from_str(toml).unwrap();
        let f2 = KeyCombo::new(KeyModifiers::default(), KeyStrike::F2);
        let action = settings.key_bindings.get_action(&f2);
        assert_eq!(
            action,
            Some(ActionShortcuts::FileOperations),
            "F2 should survive deserialization and map to FileOperations"
        );
    }

    /// Verify merge_missing_default_bindings adds F2 when absent from config.
    #[test]
    fn merge_adds_f2_when_absent() {
        use crate::keys::key_combo::{KeyCombo, KeyModifiers};
        use crate::keys::key_strike::KeyStrike;

        // Settings with no FileOperations binding
        let toml = r#"
[key_bindings]
Quit = ["ctrl&Q"]
"#;
        let mut settings: AppSettings = toml::from_str(toml).unwrap();
        settings.merge_missing_default_bindings();

        let f2 = KeyCombo::new(KeyModifiers::default(), KeyStrike::F2);
        let action = settings.key_bindings.get_action(&f2);
        assert_eq!(
            action,
            Some(ActionShortcuts::FileOperations),
            "merge_missing_default_bindings should add F2 → FileOperations"
        );
    }

    /// The `[global]` and `[workspaces.*]` tables of the TOML file at `path`.
    fn registry_tables(path: &std::path::Path) -> (toml::Value, toml::Value) {
        let value: toml::Value = toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        (value["global"].clone(), value["workspaces"].clone())
    }

    /// A config written by kimün 0.26 keeps its workspaces, its file keys and
    /// its global switches, and a save writes the same two tables back.
    #[test]
    fn a_026_config_keeps_its_workspaces_and_keys() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let work = test_paths::absolute_toml("/notes/work");
        let legacy = test_paths::absolute_toml("/notes/legacy");
        std::fs::write(
            &path,
            format!(
                "config_version = 8\n\
                 [global]\n\
                 current_workspace = \"work\"\n\
                 update_check = false\n\
                 mouse = false\n\
                 [workspaces.work]\n\
                 path = \"{work}\"\n\
                 created = \"2025-01-01T00:00:00Z\"\n\
                 file_key = \"a1b2c3d4e5f6\"\n\
                 [workspaces.legacy]\n\
                 path = \"{legacy}\"\n\
                 created = \"2025-01-02T00:00:00Z\"\n\
                 [gui]\n\
                 layout_preset = \"mine\"\n\
                 [key_bindings]\n\
                 Quit = [\"ctrl&Q\"]\n"
            ),
        )
        .unwrap();
        let before = registry_tables(&path);

        let mut s = AppSettings::load_from_file(path.clone()).unwrap();
        assert_eq!(s.registry().current_name(), Some("work"));
        assert_eq!(
            s.registry().get("work").unwrap().file_key.as_deref(),
            Some("a1b2c3d4e5f6")
        );
        assert_eq!(s.registry().get("legacy").unwrap().file_key, None);
        assert!(!s.update_check() && !s.mouse());

        s.save_to_disk().unwrap();
        assert_eq!(registry_tables(&path), before);
    }

    /// Two copies of the settings loaded from one file: each registry change
    /// starts from the file, so neither loses the other's workspace.
    #[test]
    fn two_copies_keep_each_others_workspaces() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let dir1 = test_paths::absolute("/notes/one");
        let dir2 = test_paths::absolute("/notes/two");
        let mut a = AppSettings::load_from_file(path.clone()).unwrap();
        let mut b = AppSettings::load_from_file(path.clone()).unwrap();

        a.update_registry(|r| r.add("one", dir1)).unwrap();
        b.update_registry(|r| r.add("two", dir2)).unwrap();

        let disk = AppSettings::load_from_file(path).unwrap();
        assert!(disk.registry().contains("one") && disk.registry().contains("two"));
        assert!(b.registry().contains("one"), "b took the written registry");
    }

    /// A config at `path` with "one" and "two", "one" current.
    fn one_and_two(path: &std::path::Path) {
        let mut s = AppSettings::load_from_file(path.to_path_buf()).unwrap();
        s.update_registry(|r| r.add("one", test_paths::absolute("/notes/one")))
            .unwrap();
        s.update_registry(|r| r.add("two", test_paths::absolute("/notes/two")))
            .unwrap();
    }

    /// Another copy switching on disk does not move this copy off the
    /// workspace it has open.
    #[test]
    fn a_change_keeps_this_copys_open_workspace() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        one_and_two(&path);
        let mut a = AppSettings::load_from_file(path.clone()).unwrap();
        let mut b = AppSettings::load_from_file(path.clone()).unwrap();

        b.update_registry(|r| r.switch("two")).unwrap();
        a.update_registry(|r| r.add("three", test_paths::absolute("/notes/three")))
            .unwrap();

        assert_eq!(a.registry().current_name(), Some("one"));
        assert!(a.registry().contains("three"));
        let disk = AppSettings::load_from_file(path).unwrap();
        assert_eq!(disk.registry().current_name(), Some("two"));
    }

    /// A switch made through this copy moves its own pointer.
    #[test]
    fn a_switch_through_this_copy_moves_its_pointer() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        one_and_two(&path);
        let mut a = AppSettings::load_from_file(path).unwrap();

        a.update_registry(|r| r.switch("two")).unwrap();

        assert_eq!(a.registry().current_name(), Some("two"));
    }

    /// When this copy's current workspace is gone from the file, it takes
    /// the pointer on disk.
    #[test]
    fn a_removed_current_falls_back_to_the_disk_pointer() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        one_and_two(&path);
        let mut a = AppSettings::load_from_file(path.clone()).unwrap();
        let mut b = AppSettings::load_from_file(path).unwrap();

        b.update_registry(|r| r.switch("two")).unwrap();
        b.update_registry(|r| r.remove("one")).unwrap();
        a.update_registry(|r| r.add("three", test_paths::absolute("/notes/three")))
            .unwrap();

        assert_eq!(a.registry().current_name(), Some("two"));
    }

    /// Renaming the workspace this copy has open keeps it open, also when
    /// another copy moved the pointer on disk to a different workspace.
    #[test]
    fn renaming_the_open_workspace_keeps_it_open_when_the_disk_pointer_differs() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        one_and_two(&path);
        let mut a = AppSettings::load_from_file(path.clone()).unwrap();
        let mut b = AppSettings::load_from_file(path.clone()).unwrap();

        b.update_registry(|r| r.switch("two")).unwrap();
        a.update_registry(|r| r.rename("one", "job")).unwrap();

        assert_eq!(a.registry().current_name(), Some("job"));
        let disk = AppSettings::load_from_file(path).unwrap();
        assert_eq!(disk.registry().current_name(), Some("two"));
    }

    /// Renaming the workspace current on disk is no switch: this copy keeps
    /// its own workspace open.
    #[test]
    fn renaming_the_disk_current_workspace_keeps_this_copys_own() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        one_and_two(&path);
        let mut a = AppSettings::load_from_file(path.clone()).unwrap();
        let mut b = AppSettings::load_from_file(path.clone()).unwrap();

        b.update_registry(|r| r.switch("two")).unwrap();
        a.update_registry(|r| r.rename("two", "job")).unwrap();

        assert_eq!(a.registry().current_name(), Some("one"));
        let disk = AppSettings::load_from_file(path).unwrap();
        assert_eq!(disk.registry().current_name(), Some("job"));
    }

    /// Renaming the workspace this copy has open, when both pointers agree,
    /// moves both to the new name.
    #[test]
    fn renaming_the_open_workspace_moves_both_pointers() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        one_and_two(&path);
        let mut a = AppSettings::load_from_file(path.clone()).unwrap();

        a.update_registry(|r| r.rename("one", "job")).unwrap();

        assert_eq!(a.registry().current_name(), Some("job"));
        let disk = AppSettings::load_from_file(path).unwrap();
        assert_eq!(disk.registry().current_name(), Some("job"));
    }

    /// Another copy points the disk at "two". This copy, on "one", switches
    /// to "two": the disk pointer does not move, but this copy does.
    #[test]
    fn switching_to_the_disk_current_workspace_moves_this_copy() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        one_and_two(&path);
        let mut a = AppSettings::load_from_file(path.clone()).unwrap();
        let mut b = AppSettings::load_from_file(path.clone()).unwrap();

        b.update_registry(|r| r.switch("two")).unwrap();
        a.switch_workspace("two").unwrap();

        assert_eq!(a.registry().current_name(), Some("two"));
        let disk = AppSettings::load_from_file(path).unwrap();
        assert_eq!(disk.registry().current_name(), Some("two"));
    }

    /// A change the registry refuses leaves the file as it was.
    #[test]
    fn a_refused_change_writes_nothing() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let mut s = AppSettings::load_from_file(path.clone()).unwrap();
        s.update_registry(|r| r.add("one", test_paths::absolute("/notes/one")))
            .unwrap();
        let before = std::fs::read(&path).unwrap();

        let refused = s.update_registry(|r| r.switch("nope"));

        assert!(matches!(
            refused,
            Err(RegistryUpdateError::Registry(
                RegistryError::NotFound { .. }
            ))
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    /// A save of the whole settings takes the registry from the file. A
    /// workspace another copy added stays, and this copy takes it too.
    #[test]
    fn save_keeps_the_registry_on_disk() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let mut a = AppSettings::load_from_file(path.clone()).unwrap();
        let mut b = AppSettings::load_from_file(path.clone()).unwrap();

        a.update_registry(|r| r.add("one", test_paths::absolute("/notes/one")))
            .unwrap();
        b.theme = "Gruvbox Light".to_string();
        b.save_to_disk().unwrap();

        let disk = AppSettings::load_from_file(path).unwrap();
        assert!(disk.registry().contains("one"));
        assert_eq!(disk.theme, "Gruvbox Light");
        assert!(b.registry().contains("one"), "b took the registry on disk");
    }

    /// A hand-written config whose workspace has no `created`, as in the
    /// configuration docs, keeps its workspaces through a whole save.
    #[test]
    fn a_config_without_created_keeps_its_workspaces_through_a_save() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let current = config_migration::CURRENT_CONFIG_VERSION;
        std::fs::write(
            &path,
            format!(
                "config_version = {current}\n\n[global]\ncurrent_workspace = \"default\"\n\n\
                 [workspaces.default]\npath = \"notes\"\n"
            ),
        )
        .unwrap();
        let mut settings = AppSettings::load_from_file(path.clone()).unwrap();
        assert!(settings.registry().contains("default"));

        settings.theme = "Gruvbox Light".to_string();
        settings.save_to_disk().unwrap();

        assert!(settings.registry().contains("default"));
        let disk = AppSettings::load_from_file(path).unwrap();
        assert!(disk.registry().contains("default"));
        assert_eq!(disk.registry().current_name(), Some("default"));
        assert_eq!(disk.theme, "Gruvbox Light");
    }

    /// Writes a config whose `[workspaces.broken]` table does not parse, and
    /// returns its body.
    fn write_broken_workspace_table(path: &std::path::Path) -> String {
        let current = config_migration::CURRENT_CONFIG_VERSION;
        let body = format!(
            "config_version = {current}\n\n[global]\ncurrent_workspace = \"broken\"\n\n\
             [workspaces.broken]\npath = 5\n"
        );
        std::fs::write(path, &body).unwrap();
        body
    }

    /// A config with a workspace table that does not parse is not
    /// overwritten by a registry change, and the change is an error.
    #[test]
    fn a_registry_change_leaves_a_broken_workspace_table_alone() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let body = write_broken_workspace_table(&path);

        let result = update_registry_at(path.clone(), |r| {
            r.add("one", test_paths::absolute("/notes/one"))
        });

        assert!(
            matches!(result, Err(RegistryUpdateError::Settings(_))),
            "got {result:?}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), body);
    }

    /// A whole save over a config with a broken workspace table keeps this
    /// copy's registry, in memory and on disk, and not an empty one.
    #[test]
    fn a_save_over_a_broken_workspace_table_keeps_this_copys_registry() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let mut settings = AppSettings::load_from_file(path.clone()).unwrap();
        settings
            .update_registry(|r| r.add("one", test_paths::absolute("/notes/one")))
            .unwrap();
        write_broken_workspace_table(&path);

        settings.save_to_disk().unwrap();

        assert!(settings.registry().contains("one"));
        let disk = AppSettings::load_from_file(path).unwrap();
        assert!(disk.registry().contains("one"));
    }

    /// The read-only frontends refuse to write over a broken workspace
    /// table: the GUI's save and its `[gui]` edit.
    #[test]
    fn read_only_saves_leave_a_broken_workspace_table_alone() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let body = write_broken_workspace_table(&path);
        let mut copy = AppSettings::load_read_only_migrated_from(path.clone()).unwrap();

        assert!(copy.save_to_disk_if_parsable().is_err());
        assert!(
            AppSettings::update_gui_at(path.clone(), |gui| gui.set_layout_preset(Some("b")))
                .is_err()
        );

        assert_eq!(std::fs::read_to_string(&path).unwrap(), body);
    }

    /// A config with no workspaces yet still takes a registry change.
    #[test]
    fn a_registry_change_works_on_an_empty_registry() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let mut settings = AppSettings::load_from_file(path.clone()).unwrap();
        settings.workspace_config = Some(WorkspaceConfig::new_empty());
        settings.save_to_disk().unwrap();

        update_registry_at(path.clone(), |r| {
            r.add("one", test_paths::absolute("/notes/one"))
        })
        .unwrap();

        assert!(
            AppSettings::load_from_file(path)
                .unwrap()
                .registry()
                .contains("one")
        );
    }

    /// A whole save writes the pointer on disk, and this copy keeps the
    /// workspace it has open.
    #[test]
    fn save_keeps_this_copys_open_workspace() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        one_and_two(&path);
        let mut a = AppSettings::load_from_file(path.clone()).unwrap();
        let mut b = AppSettings::load_from_file(path.clone()).unwrap();

        b.update_registry(|r| r.switch("two")).unwrap();
        a.theme = "Gruvbox Light".to_string();
        a.save_to_disk().unwrap();

        assert_eq!(a.registry().current_name(), Some("one"));
        let disk = AppSettings::load_from_file(path).unwrap();
        assert_eq!(disk.registry().current_name(), Some("two"));
    }

    /// The load writes a migration at once. A pointer the migration repaired
    /// is written as repaired, not taken back from the file.
    #[test]
    fn a_migration_write_keeps_the_repaired_pointer() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let a = test_paths::absolute_toml("/notes/a");
        std::fs::write(
            &path,
            format!(
                "config_version = {}\n\
                 [global]\n\
                 current_workspace = \"gone\"\n\
                 [workspaces.a]\n\
                 path = \"{a}\"\n\
                 created = \"2025-01-01T00:00:00Z\"\n",
                config_migration::CURRENT_CONFIG_VERSION
            ),
        )
        .unwrap();

        AppSettings::load_from_file(path.clone()).unwrap();

        let (global, _) = registry_tables(&path);
        assert_eq!(global["current_workspace"].as_str(), Some("a"));
    }

    /// A config that does not parse is reported, not replaced and not renamed.
    #[test]
    fn an_unparsable_config_is_not_replaced() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let mut s = AppSettings::load_from_file(path.clone()).unwrap();
        std::fs::write(&path, "this is [not toml").unwrap();

        let result = s.update_registry(|r| r.add("one", test_paths::absolute("/notes/one")));

        assert!(matches!(result, Err(RegistryUpdateError::Settings(_))));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "this is [not toml");
        assert!(!path.with_extension("toml.corrupt").exists());
    }
}

#[cfg(test)]
mod backend_tests {
    use super::test_paths::{absolute, absolute_toml};
    use super::*;

    #[test]
    fn a_config_still_saying_textarea_loads() {
        // The value was renamed; a config written by an older version must keep
        // working. This has to be an alias rather than a migration entry, because
        // migrations run after deserialisation — an unknown variant fails first.
        #[derive(serde::Deserialize)]
        struct Holder {
            editor_backend: EditorBackendSetting,
        }
        let old: Holder = toml::from_str("editor_backend = \"textarea\"").expect("still loads");
        assert_eq!(old.editor_backend, EditorBackendSetting::Plain);
    }

    #[test]
    fn the_backend_is_written_back_as_plain() {
        let written = toml::to_string(&AppSettings::default()).expect("serialises");
        assert!(
            written.contains("editor_backend = \"plain\""),
            "a saved config should name the value as it is now: {written}"
        );
    }

    #[test]
    fn default_backend_is_plain() {
        let settings = AppSettings::default();
        assert!(matches!(
            settings.editor_backend,
            EditorBackendSetting::Plain
        ));
    }

    #[test]
    fn nvim_backend_round_trips_toml() {
        let toml = "editor_backend = \"nvim\"\n";
        let parsed: AppSettings = toml::from_str(toml).unwrap();
        assert!(matches!(parsed.editor_backend, EditorBackendSetting::Nvim));
    }

    #[test]
    fn editor_backend_vim_roundtrips_through_toml() {
        #[derive(serde::Serialize, serde::Deserialize)]
        struct W {
            editor_backend: EditorBackendSetting,
        }
        let w = W {
            editor_backend: EditorBackendSetting::Vim,
        };
        let s = toml::to_string(&w).unwrap();
        assert!(s.contains("editor_backend = \"vim\""), "serialized: {s}");
        let back: W = toml::from_str(&s).unwrap();
        assert_eq!(back.editor_backend, EditorBackendSetting::Vim);
    }

    /// Every action the default keymap binds must keep at least one chord
    /// that survives a terminal without the kitty keyboard protocol — the
    /// weakest terminal kimün supports, and the common case on Linux and
    /// macOS.
    ///
    /// This is the guard that `Ctrl+I` needed and did not have: it was bound
    /// to Italic for as long as nobody noticed that `0x09` is Tab's byte, and
    /// nothing failed. An action with several chords passes on any one of
    /// them, which is exactly why `OpenPreferences` leads with F4 and keeps
    /// `Ctrl+,` as the alias rather than the reverse.
    #[test]
    fn every_default_action_keeps_a_chord_a_legacy_terminal_can_send() {
        use crate::keys::reachability::{TerminalKeys, reach};

        for (action, combos) in default_keybindings().to_hashmap() {
            let verdicts: Vec<String> = combos
                .iter()
                .map(|c| format!("{c}: {}", reach(*c, TerminalKeys::LEGACY)))
                .collect();
            assert!(
                combos
                    .iter()
                    .any(|c| reach(*c, TerminalKeys::LEGACY).is_ok()),
                "{action} has no chord a legacy terminal can send: {}",
                verdicts.join("; ")
            );
        }
    }

    /// The other half of the rule above, made explicit because it reads like
    /// a bug otherwise: an unreachable chord is fine *as an alias*. `Ctrl+,`
    /// is the classic Preferences chord and most terminals send nothing
    /// distinct for it, so F4 carries the action and `Ctrl+,` is a bonus on
    /// terminals that can manage it. Drop F4 and the invariant fires.
    #[test]
    fn an_unreachable_chord_is_allowed_as_an_alias() {
        use crate::keys::key_combo::{KeyCombo, KeyModifiers};
        use crate::keys::reachability::{Reach, TerminalKeys, reach};

        let kb = default_keybindings();
        let combos = kb.combos_for(&ActionShortcuts::OpenPreferences);
        let ctrl_comma = KeyCombo::new(KeyModifiers::new().and_ctrl(), KeyStrike::Comma);
        assert!(combos.contains(&ctrl_comma), "the alias is still bound");
        assert_eq!(
            reach(ctrl_comma, TerminalKeys::LEGACY),
            Reach::Untransmitted,
            "and it is still the unreachable one"
        );
        assert!(
            combos.contains(&KeyCombo::new(KeyModifiers::new(), KeyStrike::F4)),
            "F4 is what actually carries Preferences"
        );
    }

    /// The action vocabulary is shared with the GUI (ADR-0050 §6), so a new
    /// action must be a deliberate TUI choice: either it gets a default chord
    /// or it goes on `TUI_UNBOUND`. `Text(..)` actions are covered by
    /// `the_default_table_binds_no_text_action` below.
    #[test]
    fn every_action_is_bound_by_default_or_listed_as_tui_unbound() {
        use crate::keys::action_shortcuts::TUI_UNBOUND;

        let bound = default_keybindings().to_hashmap();
        for action in ActionShortcuts::ALL {
            if matches!(action, ActionShortcuts::Text(_)) {
                continue;
            }
            let has_chord = bound.contains_key(&action);
            let unbound = TUI_UNBOUND.contains(&action);
            assert!(
                has_chord != unbound,
                "{action}: bound by default = {has_chord}, listed in TUI_UNBOUND = {unbound}; \
                 exactly one must hold"
            );
        }
    }

    /// All formatting lives on the leader (`Ctrl+B t b` / `t i` / `t s`), so
    /// the chord table binds no text action at all. `Ctrl+I` cannot work
    /// outside the kitty keyboard protocol — it is Tab's byte — and having
    /// `Ctrl+B` and `Ctrl+S` work while it silently did not was the
    /// inconsistency. Users who want a chord back can still bind one: the
    /// `Text(..)` actions stay parseable from config and the shortcut tier
    /// still claims them.
    #[test]
    fn the_default_table_binds_no_text_action() {
        let kb = default_keybindings();
        let bound: Vec<String> = kb
            .to_hashmap()
            .keys()
            .filter_map(|a| match a {
                ActionShortcuts::Text(t) => Some(format!("{t:?}")),
                _ => None,
            })
            .collect();
        assert!(
            bound.is_empty(),
            "formatting belongs on the leader, but these still hold chords: {bound:?}"
        );
    }

    /// Ctrl+L and Ctrl+T belong to focus and the drawer. `Text(Link)` and
    /// `Text(ToggleHeader)` once asked for the same two chords and lost them
    /// in silence; the builder now panics on that, and
    /// `the_default_table_binds_no_text_action` covers the formatting side.
    /// What is left to pin here is who owns the two chords.
    #[test]
    fn ctrl_l_and_ctrl_t_belong_to_focus_and_the_drawer() {
        let kb = default_keybindings();
        use crate::keys::key_combo::{KeyCombo, KeyModifiers};
        let ctrl = |key| KeyCombo::new(KeyModifiers::new().and_ctrl(), key);
        assert_eq!(
            kb.get_action(&ctrl(KeyStrike::KeyL)),
            Some(ActionShortcuts::FocusEditor)
        );
        assert_eq!(
            kb.get_action(&ctrl(KeyStrike::KeyT)),
            Some(ActionShortcuts::ToggleSidebar)
        );
    }

    /// Every spelling of the setting parses, and an older config without the
    /// key keeps the Ctrl-H chord it has always had.
    #[test]
    fn ctrl_h_parses_and_defaults_to_auto() {
        for (written, expected) in [
            ("auto", CtrlHSetting::Auto),
            ("backspace", CtrlHSetting::Backspace),
            ("chord", CtrlHSetting::Chord),
        ] {
            let s = toml::from_str::<AppSettings>(&format!("ctrl_h = \"{written}\"\n"))
                .unwrap_or_else(|e| panic!("ctrl_h = \"{written}\" must parse: {e}"));
            assert_eq!(s.ctrl_h, expected);
        }
        assert_eq!(
            toml::from_str::<AppSettings>("theme = \"gruvbox_dark\"\n")
                .unwrap()
                .ctrl_h,
            CtrlHSetting::Auto,
            "a config written before the setting existed must not change behaviour"
        );
    }

    /// Workspace cache/history paths are absolute however the settings were
    /// built — including the two constructions that never run `resolve_paths`:
    /// a bare `default()` and a plain deserialize. A relative one anchors the
    /// index on the process's working directory, so every kimün started from
    /// the same place would share one index.
    #[test]
    fn workspace_paths_are_absolute_without_resolve_paths() {
        for settings in [
            AppSettings::default(),
            toml::from_str::<AppSettings>("theme = \"gruvbox_dark\"\n").unwrap(),
        ] {
            let cache = settings.index_for("w");
            let history = settings.history_for("w");
            assert!(
                cache.path().as_path().is_absolute(),
                "cache path not absolute: {cache}"
            );
            assert!(
                history.path().as_path().is_absolute(),
                "history path not absolute: {history}"
            );
        }
    }

    // `expand_path` and its tests moved to `kimun_core::system`, where the
    // path rules now live; what stays here is how *settings* anchor them.

    #[test]
    fn resolve_paths_populates_resolved_path() {
        let base = tempfile::TempDir::new().unwrap();
        let notes = base.path().join("notes");
        std::fs::create_dir_all(&notes).unwrap();

        let toml = r#"
config_version = 2
[global]
current_workspace = "test"
[workspaces.test]
path = "notes"
last_paths = []
created = "2026-01-01T00:00:00Z"
"#
        .to_string();
        let mut settings: AppSettings = toml::from_str(&toml).unwrap();
        settings.resolve_paths(&SystemPath::try_absolute(base.path()).unwrap());

        let entry = settings.registry().get("test").unwrap();
        // Original path preserved
        assert_eq!(entry.path, PathBuf::from("notes"));
        // Resolved path is absolute
        assert!(entry.resolved_path.is_some());
        assert!(entry.effective_path().is_absolute());
    }

    /// A config file that does not exist yet still has to yield paths anchored
    /// to its own directory. `index_for`/`history_for` fall back to
    /// the *raw* `cache_dir`/`history_dir` when nothing resolved them, and
    /// those default to `.` and `history` — relative, so unresolved defaults
    /// put the workspace index wherever the process happens to be running.
    /// Every process sharing a working directory then shares one index file:
    /// in CI that is several test binaries racing to create the same schema
    /// ("table appData already exists"), and for a user it is a first-run
    /// index dropped in whatever directory they launched from.
    #[test]
    fn load_from_file_resolves_paths_for_a_config_that_does_not_exist_yet() {
        let dir = tempfile::TempDir::new().unwrap();
        let config_dir = dir.path().canonicalize().unwrap();
        let settings = AppSettings::load_from_file(config_dir.join("config.toml")).unwrap();

        let cache = settings.index_for("work");
        let history = settings.history_for("work");
        assert!(
            cache.path().as_path().starts_with(&config_dir),
            "cache path must sit next to the config file, got {cache}"
        );
        assert!(
            history.path().as_path().starts_with(&config_dir),
            "history path must sit next to the config file, got {history}"
        );
    }

    /// Same requirement on the other branch that hands back bare defaults: an
    /// unparseable config is renamed aside and replaced, and those
    /// replacements need resolving just as much.
    #[test]
    fn load_from_file_resolves_paths_when_the_config_is_corrupt() {
        let dir = tempfile::TempDir::new().unwrap();
        let config_dir = dir.path().canonicalize().unwrap();
        let config_path = config_dir.join("config.toml");
        std::fs::write(&config_path, "not = valid toml [[[").unwrap();

        let settings = AppSettings::load_from_file(config_path).unwrap();

        let cache = settings.index_for("work");
        assert!(
            cache.path().as_path().starts_with(&config_dir),
            "cache path must sit next to the config file, got {cache}"
        );
    }

    #[test]
    fn load_read_only_missing_file_yields_defaults_and_creates_nothing() {
        let dir = tempfile::TempDir::new().unwrap();
        let config_dir = dir.path().canonicalize().unwrap();
        let path = config_dir.join("config.toml");

        let settings = AppSettings::load_read_only_from(path.clone()).unwrap();

        assert_eq!(settings.theme, AppSettings::default().theme);
        assert!(!path.exists(), "a read-only load must not create the file");
        assert_eq!(std::fs::read_dir(&config_dir).unwrap().count(), 0);
    }

    #[test]
    fn load_read_only_parses_and_resolves_paths() {
        let dir = tempfile::TempDir::new().unwrap();
        let config_dir = dir.path().canonicalize().unwrap();
        let path = config_dir.join("config.toml");
        let current = config_migration::CURRENT_CONFIG_VERSION;
        std::fs::write(
            &path,
            format!("config_version = {current}\ntheme = \"Nord\"\n"),
        )
        .unwrap();

        let settings = AppSettings::load_read_only_from(path).unwrap();

        assert_eq!(settings.theme, "Nord");
        let cache = settings.index_for("work");
        assert!(
            cache.path().as_path().starts_with(&config_dir),
            "cache path must sit next to the config file, got {cache}"
        );
    }

    #[test]
    fn load_read_only_corrupt_file_errors_and_is_left_untouched() {
        let dir = tempfile::TempDir::new().unwrap();
        let config_dir = dir.path().canonicalize().unwrap();
        let path = config_dir.join("config.toml");
        let body = "not = valid toml [[[";
        std::fs::write(&path, body).unwrap();

        assert!(AppSettings::load_read_only_from(path.clone()).is_err());

        assert_eq!(std::fs::read_to_string(&path).unwrap(), body);
        assert!(!path.with_extension("toml.corrupt").exists());
        assert_eq!(std::fs::read_dir(&config_dir).unwrap().count(), 1);
    }

    #[test]
    fn load_read_only_does_not_migrate_an_old_config_on_disk() {
        let dir = tempfile::TempDir::new().unwrap();
        let config_dir = dir.path().canonicalize().unwrap();
        let path = config_dir.join("config.toml");
        let body = "config_version = 3\ntheme = \"Nord\"\n";
        std::fs::write(&path, body).unwrap();

        let settings = AppSettings::load_read_only_from(path.clone()).unwrap();

        assert_eq!(settings.theme, "Nord");
        assert_eq!(settings.config_version, 3, "must not be migrated in memory");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), body);
    }

    /// The GUI's read: an old config comes back exactly as the TUI's load
    /// leaves it (migrated, default bindings merged), with nothing written.
    #[test]
    fn load_read_only_migrated_equals_the_tui_load_and_writes_nothing() {
        let dir = tempfile::TempDir::new().unwrap();
        let config_dir = dir.path().canonicalize().unwrap();
        let body = "config_version = 3\ntheme = \"Nord\"\n";
        let ro_path = config_dir.join("ro").join("config.toml");
        let tui_path = config_dir.join("tui").join("config.toml");
        for p in [&ro_path, &tui_path] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }

        let migrated = AppSettings::load_read_only_migrated_from(ro_path.clone()).unwrap();
        let tui = AppSettings::load_from_file(tui_path).unwrap();

        assert_eq!(
            migrated.config_version,
            config_migration::CURRENT_CONFIG_VERSION
        );
        assert_eq!(migrated.key_bindings, tui.key_bindings);
        assert_eq!(migrated.workspace_config, tui.workspace_config);
        assert_eq!(migrated.theme, tui.theme);
        assert_eq!(std::fs::read_to_string(&ro_path).unwrap(), body);
        assert_eq!(
            std::fs::read_dir(ro_path.parent().unwrap())
                .unwrap()
                .count(),
            1
        );
    }

    #[test]
    fn load_read_only_migrated_missing_file_creates_nothing() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().canonicalize().unwrap().join("config.toml");
        AppSettings::load_read_only_migrated_from(path.clone()).unwrap();
        assert!(!path.exists());
    }

    /// The GUI's save path: an old config comes back migrated, exactly as a
    /// TUI preference save would write it, with the `[gui]` edit applied.
    #[test]
    fn update_gui_saves_through_the_migrated_load() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().canonicalize().unwrap().join("config.toml");
        std::fs::write(&path, "config_version = 3\ntheme = \"Nord\"\n").unwrap();

        AppSettings::update_gui_at(path.clone(), |gui| {
            gui.set_layout_preset(Some("writing"));
            gui.set_reduce_motion(crate::settings::gui::ReduceMotion::Reduce);
        })
        .unwrap();

        let back = AppSettings::load_read_only_from(path).unwrap();
        assert_eq!(back.theme, "Nord");
        assert_eq!(
            back.config_version,
            config_migration::CURRENT_CONFIG_VERSION,
            "never written back unmigrated"
        );
        assert_eq!(back.gui.layout_preset().as_deref(), Some("writing"));
        assert_eq!(
            back.gui.reduce_motion(),
            crate::settings::gui::ReduceMotion::Reduce
        );
    }

    /// A TUI that loaded before the GUI changed its layout keeps that layout
    /// on its next save, and its own change still lands.
    #[test]
    fn a_tui_save_after_a_gui_edit_keeps_the_gui_layout() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().canonicalize().unwrap().join("config.toml");
        let current = config_migration::CURRENT_CONFIG_VERSION;
        std::fs::write(
            &path,
            format!("config_version = {current}\ntheme = \"Nord\"\n"),
        )
        .unwrap();
        let mut tui = AppSettings::load_from_file(path.clone()).unwrap();

        AppSettings::update_gui_at(path.clone(), |gui| gui.set_layout_preset(Some("a"))).unwrap();
        tui.set_theme("Gruvbox Dark".into());
        tui.save_to_disk().unwrap();

        let back = AppSettings::load_read_only_from(path).unwrap();
        assert_eq!(back.theme, "Gruvbox Dark");
        assert_eq!(back.gui.layout_preset().as_deref(), Some("a"));
    }

    #[test]
    fn update_gui_creates_a_missing_config_once_with_the_edit() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir
            .path()
            .canonicalize()
            .unwrap()
            .join("sub")
            .join("config.toml");

        AppSettings::update_gui_at(path.clone(), |gui| {
            gui.set_reduce_motion(crate::settings::gui::ReduceMotion::Reduce)
        })
        .unwrap();

        let back = AppSettings::load_read_only_from(path).unwrap();
        // The defaults the TUI's own first start writes, plus the edit.
        assert_eq!(
            back.gui.reduce_motion(),
            crate::settings::gui::ReduceMotion::Reduce
        );
        assert_eq!(back.theme, AppSettings::default().theme);
    }

    #[test]
    fn update_gui_leaves_a_corrupt_config_alone() {
        let dir = tempfile::TempDir::new().unwrap();
        let config_dir = dir.path().canonicalize().unwrap();
        let path = config_dir.join("config.toml");
        let body = "not = valid toml [[[";
        std::fs::write(&path, body).unwrap();

        assert!(AppSettings::update_gui_at(path.clone(), |_| {}).is_err());

        assert_eq!(std::fs::read_to_string(&path).unwrap(), body);
        assert_eq!(std::fs::read_dir(&config_dir).unwrap().count(), 1);
    }

    /// The GUI's settings write: a config it could not read stays as it is.
    #[test]
    fn save_to_disk_if_parsable_leaves_a_corrupt_config_alone() {
        let dir = tempfile::TempDir::new().unwrap();
        let config_dir = dir.path().canonicalize().unwrap();
        let path = config_dir.join("config.toml");
        let body = "not = valid toml [[[";
        std::fs::write(&path, body).unwrap();
        let mut settings = AppSettings {
            config_file: Some(path.clone()),
            ..AppSettings::default()
        };

        assert!(settings.save_to_disk_if_parsable().is_err());

        assert_eq!(std::fs::read_to_string(&path).unwrap(), body);
        assert_eq!(std::fs::read_dir(&config_dir).unwrap().count(), 1);
    }

    /// A readable config is saved as `save_to_disk` saves it: this copy's
    /// settings, the `[gui]` table on disk kept.
    #[test]
    fn save_to_disk_if_parsable_saves_and_keeps_the_gui_on_disk() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().canonicalize().unwrap().join("config.toml");
        let current = config_migration::CURRENT_CONFIG_VERSION;
        std::fs::write(
            &path,
            format!("config_version = {current}\ntheme = \"Nord\"\n"),
        )
        .unwrap();
        let mut copy = AppSettings::load_read_only_migrated_from(path.clone()).unwrap();
        AppSettings::update_gui_at(path.clone(), |gui| gui.set_layout_preset(Some("b"))).unwrap();
        copy.set_theme("Gruvbox Dark".into());

        copy.save_to_disk_if_parsable().unwrap();

        let back = AppSettings::load_read_only_from(path).unwrap();
        assert_eq!(back.theme, "Gruvbox Dark");
        assert_eq!(back.gui.layout_preset().as_deref(), Some("b"));
    }

    /// The `[gui]` edit a preferences save carries lands over the table on
    /// disk, whose other keys (a newer layout) are kept, in the same write.
    #[test]
    fn save_with_a_gui_edit_lands_it_and_keeps_the_rest_of_the_gui_on_disk() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().canonicalize().unwrap().join("config.toml");
        let current = config_migration::CURRENT_CONFIG_VERSION;
        std::fs::write(
            &path,
            format!(
                "config_version = {current}
"
            ),
        )
        .unwrap();
        let mut copy = AppSettings::load_read_only_migrated_from(path.clone()).unwrap();
        AppSettings::update_gui_at(path.clone(), |gui| gui.set_layout_preset(Some("b"))).unwrap();
        let before = copy.gui.clone();
        copy.gui
            .set_reduce_motion(crate::settings::gui::ReduceMotion::Reduce);

        let wanted = copy.gui.clone();
        copy.save_to_disk_if_parsable_with_gui(|gui| gui.apply_changes(&before, &wanted))
            .unwrap();

        let back = AppSettings::load_read_only_from(path).unwrap();
        assert_eq!(
            back.gui.reduce_motion(),
            crate::settings::gui::ReduceMotion::Reduce
        );
        assert_eq!(back.gui.layout_preset().as_deref(), Some("b"));
    }

    #[test]
    fn resolve_paths_absolute_no_resolved_path() {
        // Host-absolute, not just `/`-rooted: on Windows `/absolute/notes` is
        // a *relative* path, so it would pick up a resolved_path and invert
        // both assertions below.
        let toml = format!(
            r#"
config_version = 2
[global]
current_workspace = "test"
[workspaces.test]
path = "{}"
last_paths = []
created = "2026-01-01T00:00:00Z"
"#,
            absolute_toml("/absolute/notes")
        );
        let mut settings: AppSettings = toml::from_str(&toml).unwrap();
        settings.resolve_paths(&SystemPath::try_absolute(absolute("/config")).unwrap());

        let entry = settings.registry().get("test").unwrap();
        // No resolved_path needed for already-absolute paths
        assert!(entry.resolved_path.is_none());
        assert_eq!(*entry.effective_path(), absolute("/absolute/notes"));
    }
}

#[cfg(test)]
mod sort_settings_tests {
    use super::*;

    #[test]
    fn group_directories_defaults_off() {
        let s = AppSettings::default();
        assert!(!s.group_directories);
    }

    #[test]
    fn open_sort_dialog_is_bound_by_default() {
        let s = AppSettings::default();
        let map = s.key_bindings.to_hashmap();
        assert!(
            map.contains_key(&ActionShortcuts::OpenSortDialog),
            "OpenSortDialog must have a default binding"
        );
    }
}

#[cfg(test)]
mod remote_image_hosts_tests {
    use super::*;

    #[test]
    fn an_old_config_file_loads_with_no_allowed_hosts() {
        let s: AppSettings = toml::from_str("theme = \"Nord\"\n").unwrap();
        assert!(s.remote_image_hosts.is_empty());
    }

    #[test]
    fn allowed_hosts_round_trip_through_the_file_as_plain_names() {
        let mut s = AppSettings::default();
        assert!(s.allow_host("example.com"));
        assert!(s.allow_host("cdn.example.org"));
        let text = toml::to_string(&s).unwrap();
        assert!(
            text.contains("remote_image_hosts = [\"example.com\", \"cdn.example.org\"]"),
            "unexpected file body: {text}"
        );
        let back: AppSettings = toml::from_str(&text).unwrap();
        assert_eq!(
            back.remote_image_hosts,
            vec!["example.com", "cdn.example.org"]
        );
    }

    #[test]
    fn host_allowed_ignores_case_and_port() {
        let mut s = AppSettings::default();
        s.allow_host("Example.COM:8080");
        assert_eq!(s.remote_image_hosts, vec!["example.com"]);
        assert!(s.host_allowed("EXAMPLE.com"));
        assert!(s.host_allowed("example.com:443"));
        assert!(!s.host_allowed("other.com"));
    }

    #[test]
    fn a_parent_domain_does_not_allow_its_subdomain() {
        let mut s = AppSettings::default();
        s.allow_host("example.com");
        assert!(!s.host_allowed("cdn.example.com"));
        let mut t = AppSettings::default();
        t.allow_host("cdn.example.com");
        assert!(!t.host_allowed("example.com"));
    }

    #[test]
    fn allow_host_adds_once_and_forget_host_removes() {
        let mut s = AppSettings::default();
        assert!(s.allow_host("a.com"));
        assert!(s.allow_host("b.com"));
        assert!(!s.allow_host("A.com:80"), "a duplicate changes nothing");
        assert_eq!(s.remote_image_hosts, vec!["a.com", "b.com"]);
        assert!(s.forget_host("A.COM"));
        assert!(!s.forget_host("a.com"));
        assert_eq!(s.remote_image_hosts, vec!["b.com"]);
    }

    #[test]
    fn a_blank_or_invalid_host_is_ignored() {
        let mut s = AppSettings::default();
        assert!(!s.allow_host(""));
        assert!(!s.allow_host("   "));
        assert!(!s.allow_host("not a host"));
        assert!(s.remote_image_hosts.is_empty());
        assert!(!s.host_allowed(""));
        assert!(!s.forget_host(""));
    }
}
