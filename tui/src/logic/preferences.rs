//! Preferences rules shared by every frontend: the editable draft of each
//! setting the Preferences screen offers ([`PreferencesModel`]), the ranges,
//! steps and cycles those settings move through, the workspace-management
//! operations with their validation, the Save plan ([`SavePlan`]) and the
//! reindex runners a save or the Indexing section starts, plus the CFG drawer
//! view's summary ([`ConfigInfo`]) and the theme picker's list
//! ([`ThemeChoices`]). No rendering, no key handling: a frontend maps its own
//! input onto these calls and decides how to show their results.
//!
//! The workspace operations act on an [`AppSettings`] the caller chooses —
//! the TUI hands them its live shared settings (its Discard restores the
//! snapshot taken on open), a frontend with a draft copy hands them that.

use std::path::PathBuf;
use std::time::Duration;

use kimun_core::nfs::filename::validate_filename;
use kimun_core::system::SystemPath;
use kimun_core::{IndexFile, NoteVault, NotesValidation, VaultConfig};

use crate::agent::config::{ConfigError, KeyChange, KeySource, LlmFields, LlmFileView};
use crate::agent::llm::Provider;
use crate::keys::action_shortcuts::ActionShortcuts;
use crate::logic::layout_tree::RailPosition;
use crate::logic::startup::IndexOutcome;
use crate::settings::config_migration::CURRENT_CONFIG_VERSION;
use crate::settings::gui::ReduceMotion;
use crate::settings::history::HistoryFile;
use crate::settings::themes::Theme;
use crate::settings::workspace_config::{WorkspaceConfig, WorkspaceConfigError};
use crate::settings::{AppSettings, EditorBackendSetting, SortFieldSetting, SortOrderSetting};

// ── Ranges and steps ─────────────────────────────────────────────────────────

/// Shortest which-key reveal delay: 0 shows the overlay the instant the
/// leader sequence arms.
pub const LEADER_DELAY_MIN_MS: u64 = 0;
/// Longest which-key reveal delay.
pub const LEADER_DELAY_MAX_MS: u64 = 2000;
/// One step of the which-key delay stepper.
pub const LEADER_DELAY_STEP_MS: u64 = 50;

/// Shortest autosave interval.
pub const AUTOSAVE_MIN_SECS: u64 = 5;
/// Longest autosave interval.
pub const AUTOSAVE_MAX_SECS: u64 = 300;
/// One step of the autosave stepper.
pub const AUTOSAVE_STEP_SECS: u64 = 5;

/// One step from `value` onto the `step` grid, clamped to `min..=max`.
/// A configured value off the grid or outside the range (a hand-edited
/// config) lands on the next grid point in the direction pressed, never the
/// wrong way: up from 7 on a 5-grid is 10, down is 5.
fn step_on_grid(value: u64, up: bool, step: u64, min: u64, max: u64) -> u64 {
    let stepped = if up {
        (value / step + 1) * step
    } else {
        value.div_ceil(step).saturating_sub(1) * step
    };
    stepped.clamp(min, max)
}

/// The which-key delay one step up or down from `ms`, on the
/// [`LEADER_DELAY_STEP_MS`] grid, clamped to
/// [`LEADER_DELAY_MIN_MS`]..=[`LEADER_DELAY_MAX_MS`].
pub fn step_leader_delay(ms: u64, up: bool) -> u64 {
    step_on_grid(
        ms,
        up,
        LEADER_DELAY_STEP_MS,
        LEADER_DELAY_MIN_MS,
        LEADER_DELAY_MAX_MS,
    )
}

/// The autosave interval one step up or down from `secs`, on the
/// [`AUTOSAVE_STEP_SECS`] grid, clamped to
/// [`AUTOSAVE_MIN_SECS`]..=[`AUTOSAVE_MAX_SECS`].
pub fn step_autosave(secs: u64, up: bool) -> u64 {
    step_on_grid(
        secs,
        up,
        AUTOSAVE_STEP_SECS,
        AUTOSAVE_MIN_SECS,
        AUTOSAVE_MAX_SECS,
    )
}

// ── Sorting ──────────────────────────────────────────────────────────────────

/// One of the four sort settings the Sorting section edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortSlot {
    DefaultField,
    DefaultOrder,
    JournalField,
    JournalOrder,
}

impl SortSlot {
    /// Whether the slot holds a sort field (else a sort order).
    pub fn is_field(self) -> bool {
        matches!(self, SortSlot::DefaultField | SortSlot::JournalField)
    }

    /// Every slot, in the order the Sorting section lists them.
    pub const ALL: [SortSlot; 4] = [
        SortSlot::DefaultField,
        SortSlot::DefaultOrder,
        SortSlot::JournalField,
        SortSlot::JournalOrder,
    ];
}

/// The sort fields, in the order their choices are listed. Cycling and the
/// frontends' choice lists both go through this, so a new field is offered
/// and cycled to by adding it here (and to its label).
pub const SORT_FIELD_CHOICES: [SortFieldSetting; 2] =
    [SortFieldSetting::Name, SortFieldSetting::Title];
/// The sort orders, in the order their choices are listed.
pub const SORT_ORDER_CHOICES: [SortOrderSetting; 2] =
    [SortOrderSetting::Ascending, SortOrderSetting::Descending];

/// The element after `current` in `choices`, wrapping (the first when
/// `current` is not listed).
fn next_choice<T: Copy + PartialEq>(choices: &[T], current: T) -> T {
    let ix = choices.iter().position(|c| *c == current);
    choices[ix.map_or(0, |i| (i + 1) % choices.len())]
}

/// The sort field after `f` (wrapping through [`SORT_FIELD_CHOICES`]).
pub fn next_sort_field(f: SortFieldSetting) -> SortFieldSetting {
    next_choice(&SORT_FIELD_CHOICES, f)
}

/// The sort order after `o` (wrapping through [`SORT_ORDER_CHOICES`]).
pub fn next_sort_order(o: SortOrderSetting) -> SortOrderSetting {
    next_choice(&SORT_ORDER_CHOICES, o)
}

/// Display name of a sort field.
pub fn sort_field_label(f: SortFieldSetting) -> &'static str {
    match f {
        SortFieldSetting::Name => "Name",
        SortFieldSetting::Title => "Title",
    }
}

/// Display name of a sort order.
pub fn sort_order_label(o: SortOrderSetting) -> &'static str {
    match o {
        SortOrderSetting::Ascending => "Ascending",
        SortOrderSetting::Descending => "Descending",
    }
}

// ── Editor backends ──────────────────────────────────────────────────────────

/// The editor backends the Editor section cycles through, in order, with
/// their display names. A frontend drops the ones it cannot run with
/// [`PreferencesModel::without_backend`].
pub const BACKEND_CHOICES: [(EditorBackendSetting, &str); 3] = [
    (EditorBackendSetting::Plain, "Plain"),
    (EditorBackendSetting::Vim, "Vim (built-in)"),
    (EditorBackendSetting::Nvim, "Nvim (external)"),
];

/// Display name of an editor backend.
pub fn backend_label(b: EditorBackendSetting) -> &'static str {
    BACKEND_CHOICES
        .iter()
        .find(|(backend, _)| *backend == b)
        .map_or("", |(_, label)| *label)
}

// ── AI provider (llm.toml) ───────────────────────────────────────────────────

/// The label of the API key field.
pub const KEY_LABEL: &str = "API key";

/// The placeholder of the key field when no key is saved for the draft's
/// endpoint.
pub const KEY_PLACEHOLDER_NEW: &str = "Type a new key";

/// The placeholder of the key field when a key is saved for the draft's
/// endpoint. The field never shows that key.
pub const KEY_PLACEHOLDER_SAVED: &str = "A key is saved. Type to replace it.";

/// The placeholder of the key field while the saved key is marked for
/// removal. A typed key replaces the removal.
pub const KEY_PLACEHOLDER_REMOVING: &str = "The saved key will be removed. Type to replace it.";

/// The key hint while the model is empty: `llm.toml` needs a model, so a
/// typed key cannot be saved yet.
pub const KEY_HINT_NEEDS_MODEL: &str = "Type a model first.";

/// The key hint for `openai` with a base URL on another host.
pub const KEY_HINT_LOCAL_SERVER: &str = "Optional for a local server.";

/// The key line while the draft marks the saved key for removal.
pub const KEY_LINE_REMOVED: &str = "key: will be removed";

/// The action that marks the saved key for removal.
pub const REMOVE_KEY_LABEL: &str = "Remove key";

/// The same action while the removal is marked: it takes the mark back.
pub const UNDO_REMOVE_KEY_LABEL: &str = "Undo remove";

/// Shown in an empty base URL field: Ollama's OpenAI-compatible address.
pub const BASE_URL_HINT: &str = "http://localhost:11434/v1";

/// The AI provider section's draft: the fields of `llm.toml` and a change of
/// its key, edited here and written by [`LlmDraft::save_to`]. The draft holds
/// a typed key only until the save, and its `Debug` output hides it. It is
/// not part of [`PreferencesModel`] because it lives in its own file, not in
/// the settings: a frontend keeps it beside the model, counts it in its dirty
/// check and saves it with the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmDraft {
    pub provider: Provider,
    pub model: String,
    /// Used for `openai` only (an OpenAI-compatible server such as Ollama).
    pub base_url: String,
    /// The fields as loaded or last saved; `None` when there is no file.
    initial: Option<LlmFields>,
    has_file_key: bool,
    /// What the next save does with the key. `Keep` after a load and after a
    /// save that worked.
    key: KeyChange,
    /// Why `llm.toml` could not be read. The section shows it, and the draft
    /// never writes over that file: it may hold the key.
    pub load_error: Option<String>,
}

impl LlmDraft {
    /// The draft for what loading `llm.toml` gave.
    pub fn from_loaded(loaded: Result<Option<LlmFileView>, ConfigError>) -> Self {
        let (initial, has_file_key, load_error) = match loaded {
            Ok(Some(view)) => (Some(view.fields), view.has_file_key, None),
            Ok(None) => (None, false, None),
            Err(e) => (None, false, Some(e.to_string())),
        };
        let (provider, model, base_url) = match &initial {
            Some(f) => (
                f.provider,
                f.model.clone(),
                f.base_url.clone().unwrap_or_default(),
            ),
            None => (Provider::Anthropic, String::new(), String::new()),
        };
        Self {
            provider,
            model,
            base_url,
            initial,
            has_file_key,
            key: KeyChange::Keep,
            load_error,
        }
    }

    /// The draft for the `llm.toml` at `path`; an empty draft for `None`
    /// (no file to read, as in a test).
    pub fn load_from(path: Option<&SystemPath>) -> Self {
        match path {
            Some(path) => Self::from_loaded(crate::agent::config::load_file_at(path)),
            None => Self::from_loaded(Ok(None)),
        }
    }

    pub fn set_provider(&mut self, provider: Provider) {
        self.provider = provider;
    }

    /// The next (`forward`) or previous provider, wrapping.
    pub fn cycle_provider(&mut self, forward: bool) {
        self.provider = if forward {
            next_choice(&Provider::ALL, self.provider)
        } else {
            let len = Provider::ALL.len();
            let i = Provider::ALL
                .iter()
                .position(|p| *p == self.provider)
                .unwrap_or(0);
            Provider::ALL[(i + len - 1) % len]
        };
    }

    pub fn set_model(&mut self, raw: &str) {
        self.model = raw.to_string();
    }

    pub fn set_base_url(&mut self, raw: &str) {
        self.base_url = raw.to_string();
    }

    /// Whether the base URL applies: for `openai` only.
    pub fn shows_base_url(&self) -> bool {
        self.provider == Provider::OpenAi
    }

    /// The fields the draft stands for, trimmed; `None` while the model is
    /// empty (nothing to save yet). The base URL is dropped for every
    /// provider but `openai`, so switching away from a local server never
    /// sends a hosted provider's requests there.
    pub fn fields(&self) -> Option<LlmFields> {
        let model = self.model.trim();
        if model.is_empty() {
            return None;
        }
        Some(LlmFields {
            provider: self.provider,
            model: model.to_string(),
            base_url: self.effective_base_url(),
        })
    }

    /// The trimmed base URL the draft would save: `None` when it is empty or
    /// the provider has none.
    fn effective_base_url(&self) -> Option<String> {
        let base_url = self.base_url.trim();
        (self.shows_base_url() && !base_url.is_empty()).then(|| base_url.to_string())
    }

    /// The text of the key field, as the user typed it. Empty text or only
    /// spaces keeps the saved key. Other text replaces it at the next save,
    /// trimmed then, and cancels a marked removal: the typed key wins. Empty
    /// text leaves a marked removal as it is, so a frontend that sends its
    /// cleared field does not undo the mark.
    pub fn set_key_text(&mut self, raw: &str) {
        if !raw.trim().is_empty() {
            self.key = KeyChange::Set(raw.to_string());
        } else if self.key != KeyChange::Remove {
            self.key = KeyChange::Keep;
        }
    }

    /// Marks the saved key for removal at the next save. A typed key is
    /// dropped, so the frontend clears its key field.
    pub fn remove_key(&mut self) {
        self.key = KeyChange::Remove;
    }

    /// Takes a marked removal back: the saved key stays. Does nothing when no
    /// removal is marked, so a typed key stays too.
    pub fn undo_remove_key(&mut self) {
        if self.key == KeyChange::Remove {
            self.key = KeyChange::Keep;
        }
    }

    /// Whether the next save removes the key. The GUI button then reads
    /// [`UNDO_REMOVE_KEY_LABEL`].
    pub fn removing_key(&self) -> bool {
        self.key == KeyChange::Remove
    }

    /// Whether the file holds a key for the draft's provider and base URL.
    /// A save with another endpoint drops the key, so it then counts as no
    /// key. A frontend offers [`REMOVE_KEY_LABEL`] only when this is true.
    pub fn has_saved_key(&self) -> bool {
        self.has_file_key && self.same_endpoint_as_file()
    }

    /// Whether the key part of the draft would change the file: a typed key,
    /// or a removal while the file holds a key.
    fn key_dirty(&self) -> bool {
        match self.key {
            KeyChange::Keep => false,
            KeyChange::Set(_) => true,
            KeyChange::Remove => self.has_file_key,
        }
    }

    /// Whether saving would write `llm.toml`: a complete draft whose fields
    /// or key differ from the file, which could be read. Without a model
    /// nothing is saved, so a typed key alone does not count.
    pub fn dirty(&self) -> bool {
        self.load_error.is_none()
            && self
                .fields()
                .is_some_and(|f| Some(f) != self.initial || self.key_dirty())
    }

    /// Where the key comes from for the draft's endpoint. The file's key
    /// counts only for the provider and base URL it was saved with, since a
    /// save with another endpoint drops it. With a base URL on another host,
    /// the environment variable is never sent, so it is not the source.
    pub fn key_source_with(&self, env: &dyn Fn(&str) -> Option<String>) -> KeySource {
        LlmFileView {
            fields: LlmFields {
                provider: self.provider,
                model: String::new(),
                base_url: self.effective_base_url(),
            },
            has_file_key: self.has_saved_key(),
        }
        .key_source_with(env)
    }

    /// The key line: where the key comes from, or [`KEY_LINE_REMOVED`] while
    /// a removal is marked. It never holds the key itself.
    pub fn key_line_with(&self, env: &dyn Fn(&str) -> Option<String>) -> String {
        if self.removing_key() {
            KEY_LINE_REMOVED.to_string()
        } else {
            self.key_source_with(env).label()
        }
    }

    /// [`Self::key_line_with`] the process environment.
    pub fn key_line(&self) -> String {
        self.key_line_with(&|name| std::env::var(name).ok())
    }

    /// The line that says the provider's environment variable is the key in
    /// effect, so a key saved here is not used while it is set. `None` when
    /// the variable is not the source, as with a base URL on another host.
    pub fn override_line_with(&self, env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        match self.key_source_with(env) {
            KeySource::Env(var) => Some(format!("{var} is set and overrides the key saved here.")),
            KeySource::File | KeySource::NotSet => None,
        }
    }

    /// [`Self::override_line_with`] the process environment.
    pub fn override_line(&self) -> Option<String> {
        self.override_line_with(&|name| std::env::var(name).ok())
    }

    /// The placeholder of the key field: it says whether a key is saved for
    /// the draft's endpoint, or marked for removal, never the key.
    pub fn key_placeholder(&self) -> &'static str {
        if self.removing_key() {
            KEY_PLACEHOLDER_REMOVING
        } else if self.has_saved_key() {
            KEY_PLACEHOLDER_SAVED
        } else {
            KEY_PLACEHOLDER_NEW
        }
    }

    /// The hint under the key field: [`KEY_HINT_NEEDS_MODEL`] while the model
    /// is empty, [`KEY_HINT_LOCAL_SERVER`] for `openai` with a base URL on
    /// another host, else `None`.
    pub fn key_hint(&self) -> Option<&'static str> {
        if self.model.trim().is_empty() {
            Some(KEY_HINT_NEEDS_MODEL)
        } else if self.provider == Provider::OpenAi
            && crate::agent::config::is_other_host(
                self.provider,
                self.effective_base_url().as_deref(),
            )
        {
            Some(KEY_HINT_LOCAL_SERVER)
        } else {
            None
        }
    }

    /// Whether the draft's provider and base URL are the endpoint the file
    /// was loaded or saved with (see [`config::same_endpoint`]).
    fn same_endpoint_as_file(&self) -> bool {
        let draft = LlmFields {
            provider: self.provider,
            model: String::new(),
            base_url: self.effective_base_url(),
        };
        self.initial
            .as_ref()
            .is_some_and(|f| crate::agent::config::same_endpoint(f, &draft))
    }

    /// Write the draft to the `llm.toml` at `path` when it is dirty, the
    /// fields and the key in one write. A typed key is stored and a marked
    /// removal removes the key. With neither, the key in the file is kept
    /// while the provider and base URL stay the same, and dropped when
    /// either changes. `true` when it wrote, so a changed key, like a changed
    /// provider, makes the frontend reopen the workspace.
    pub fn save_to(&mut self, path: &SystemPath) -> Result<bool, ConfigError> {
        if !self.dirty() {
            return Ok(false);
        }
        let Some(fields) = self.fields() else {
            return Ok(false);
        };
        crate::agent::config::save_fields_and_key_at(path, &fields, &self.key)?;
        self.has_file_key = match self.key {
            KeyChange::Set(_) => true,
            KeyChange::Remove => false,
            KeyChange::Keep => self.has_saved_key(),
        };
        self.key = KeyChange::Keep;
        self.initial = Some(fields);
        Ok(true)
    }
}

/// This machine's `llm.toml`, where kimün's app directory says it is. Each app
/// calls this once at startup and keeps the answer in
/// [`AppSettings::llm_path`](crate::settings::AppSettings::llm_path); tests
/// set that field to `None` or a temp path, so a developer's own file never
/// changes what a test sees. `None`, logged, when the app directory cannot
/// be found or made.
pub fn llm_path() -> Option<SystemPath> {
    crate::agent::config::llm_config_path()
        .inspect_err(|e| log::warn!("cannot find llm.toml: {e}"))
        .ok()
}

// ── Retrieval cards (.kimun/retrieval.toml) ─────────────────────────────────

/// The label of the card switch.
pub const WRITE_CARDS_LABEL: &str = "Write retrieval cards during Ask";

/// The hint under the card switch.
pub const WRITE_CARDS_HINT: &str = "A card is a short summary that Ask writes for each note it \
     reads, with keywords and likely questions. Search uses these words to find a note even \
     when your words differ from the note's words. Saved in this vault (.kimun/retrieval.toml), \
     so it applies on every computer that syncs it. Existing cards stay.";

/// What the card switch says with no workspace open.
pub const WRITE_CARDS_NO_WORKSPACE: &str = "Open a workspace to change this.";

/// What the card switch says after the workspace changed inside
/// Preferences while the switch held an unsaved change.
pub const WRITE_CARDS_DROPPED: &str =
    "The workspace changed, so your unsaved change to this switch was dropped.";

/// What the card switch says when the workspace folder is not there.
pub const WRITE_CARDS_NO_FOLDER: &str =
    "The workspace folder does not exist. Choose an existing folder to change this.";

/// The card switch's draft: `write_cards` in the open vault's
/// `.kimun/retrieval.toml`. Like [`LlmDraft`], it is not part of
/// [`PreferencesModel`]: a frontend keeps it beside the model, counts it in
/// its dirty check and saves it with the settings. Core reads and writes the
/// file. The draft only decides whether a save writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetrievalDraft {
    /// The open workspace. `None` disables the switch.
    workspace: Option<SystemPath>,
    /// The workspace folder is not a directory. The switch is disabled, so
    /// a save never creates folders for a vault that does not exist.
    missing_folder: bool,
    /// The value in effect: the file's, or `true` with no file or key.
    saved: bool,
    /// The value the switch shows.
    write_cards: bool,
    /// Why the file could not be read. The row shows it, the switch is
    /// disabled, and the draft never writes over that file.
    pub load_error: Option<String>,
    /// The draft it replaced, of another vault, held an unsaved change.
    /// The row says so ([`WRITE_CARDS_DROPPED`]) until the switch changes.
    dropped_edit: bool,
}

impl RetrievalDraft {
    /// The draft for the vault at `workspace`, read now. `None` (no workspace
    /// open) gives a disabled draft.
    pub fn load_for(workspace: Option<&SystemPath>) -> Self {
        let missing_folder = workspace.is_some_and(|path| !path.is_dir());
        let (saved, load_error) = match workspace.filter(|_| !missing_folder) {
            Some(path) => match kimun_core::read_retrieval_settings_blocking(path) {
                Ok(settings) => (settings.write_cards, None),
                Err(e) => (true, Some(e.to_string())),
            },
            None => (true, None),
        };
        Self {
            workspace: workspace.cloned(),
            missing_folder,
            saved,
            write_cards: saved,
            load_error,
            dropped_edit: false,
        }
    }

    /// Marks this draft, read for another vault, as the replacement of a
    /// draft that held an unsaved change (`dropped`), so the row says that
    /// change was dropped.
    pub fn set_dropped_edit(&mut self, dropped: bool) {
        self.dropped_edit = dropped;
    }

    /// The line that says an unsaved change of the previous vault's switch
    /// was dropped. `None` once the switch changes.
    pub fn notice(&self) -> Option<&'static str> {
        self.dropped_edit.then_some(WRITE_CARDS_DROPPED)
    }

    /// The value the switch shows.
    pub fn write_cards(&self) -> bool {
        self.write_cards
    }

    /// Edits the switch. Ignored while it is disabled.
    pub fn set_write_cards(&mut self, on: bool) {
        if self.enabled() {
            self.write_cards = on;
            self.dropped_edit = false;
        }
    }

    /// Whether the switch can change: a workspace is open, its folder
    /// exists, and its file could be read.
    pub fn enabled(&self) -> bool {
        self.workspace.is_some() && !self.missing_folder && self.load_error.is_none()
    }

    /// Why the switch is disabled, for the row to show: the read error,
    /// [`WRITE_CARDS_NO_WORKSPACE`] or [`WRITE_CARDS_NO_FOLDER`]. `None`
    /// while it is enabled.
    pub fn disabled_reason(&self) -> Option<&str> {
        match (&self.workspace, &self.load_error) {
            (_, Some(e)) => Some(e),
            (None, None) => Some(WRITE_CARDS_NO_WORKSPACE),
            (Some(_), None) if self.missing_folder => Some(WRITE_CARDS_NO_FOLDER),
            (Some(_), None) => None,
        }
    }

    /// Whether saving would write the file: the switch differs from the
    /// value in effect. A vault whose switch is never changed never gets a
    /// new file to sync.
    pub fn dirty(&self) -> bool {
        self.enabled() && self.write_cards != self.saved
    }

    /// Writes the switch through core when the draft is dirty. Then the new
    /// value is the value in effect. `true` when it wrote. On an error the
    /// edit stays, so the user can try again.
    pub fn save(&mut self) -> Result<bool, kimun_core::error::FSError> {
        let Some(workspace) = self.workspace.as_ref().filter(|_| self.dirty()) else {
            return Ok(false);
        };
        kimun_core::write_write_cards(workspace, self.write_cards)?;
        self.saved = self.write_cards;
        Ok(true)
    }
}

// ── Themes ───────────────────────────────────────────────────────────────────

/// The theme the configured name `configured` resolves to in `themes`, the
/// default theme when it names none of them.
pub fn resolve_theme(themes: &[Theme], configured: &str) -> Theme {
    themes
        .iter()
        .find(|t| t.name == configured)
        .cloned()
        .unwrap_or_default()
}

/// The row of `themes` the configured name `configured` selects: the
/// resolved theme's ([`resolve_theme`]), the first when the list has none.
/// The one rule behind where Preferences and the theme picker start.
pub fn active_theme_index(themes: &[Theme], configured: &str) -> usize {
    let active = resolve_theme(themes, configured);
    themes
        .iter()
        .position(|t| t.name == active.name)
        .unwrap_or(0)
}

/// The theme picker's list (leader `v c`): every theme, resolved once, and
/// the row of the theme active when it opened (the one Esc restores, marked
/// as current).
#[derive(Debug, Clone)]
pub struct ThemeChoices {
    /// Every theme, in presentation order.
    pub themes: Vec<Theme>,
    /// Index into [`ThemeChoices::themes`] of the active theme (0 when the
    /// configured one is missing).
    pub original: usize,
}

impl ThemeChoices {
    /// Resolve the theme list (reads custom themes from disk) and find the
    /// effective theme in it.
    pub fn new(settings: &AppSettings) -> Self {
        let themes = settings.theme_list();
        let original = active_theme_index(&themes, &settings.theme);
        Self { themes, original }
    }

    /// `(index, name, is_current)` for each theme, in order.
    pub fn entries(&self) -> impl Iterator<Item = (usize, &str, bool)> {
        self.themes
            .iter()
            .enumerate()
            .map(|(i, t)| (i, t.name.as_str(), i == self.original))
    }

    /// The picker's rows, one per [entry](Self::entries), for a list engine
    /// that fuzzy-filters them by name.
    pub fn rows(&self) -> Vec<ThemeRow> {
        self.entries()
            .map(|(index, name, current)| ThemeRow {
                index,
                name: name.to_string(),
                current,
            })
            .collect()
    }

    /// The theme a picker previews with the theme of row `selected` (an
    /// index into [`ThemeChoices::themes`]) under its cursor: that theme,
    /// or `None` — the theme the window had when the picker opened — when
    /// nothing is selected (the filter matches no theme) or the selection
    /// is that theme's row. So the window never shows a theme that is not
    /// highlighted, and the opening theme is put back as it was.
    pub fn preview_target(&self, selected: Option<usize>) -> Option<usize> {
        selected.filter(|&index| index != self.original && index < self.themes.len())
    }
}

/// One theme picker row: a theme's name, its index into
/// [`ThemeChoices::themes`], and whether it is the theme active when the
/// picker opened. Filtered by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeRow {
    pub index: usize,
    pub name: String,
    pub current: bool,
}

impl crate::logic::list::ListRow for ThemeRow {
    fn match_text(&self) -> Option<&str> {
        Some(&self.name)
    }
}

/// `s` with only its theme changed to `name`: what the theme picker writes,
/// so a pick never touches another setting.
pub fn with_theme(s: &AppSettings, name: &str) -> AppSettings {
    let mut candidate = s.clone();
    candidate.theme = name.to_string();
    candidate
}

// ── Model ────────────────────────────────────────────────────────────────────

/// The draft of every scalar setting the Preferences screen edits, built
/// from the settings on open, written back by [`PreferencesModel::apply`] (or
/// per section, by the `apply_*` methods). The workspace list is edited
/// through the free workspace functions below instead.
#[derive(Debug, Clone)]
pub struct PreferencesModel {
    /// Every theme the Appearance section lists.
    pub themes: Vec<Theme>,
    /// Highlighted row of [`PreferencesModel::themes`].
    pub theme_idx: usize,
    /// The configured theme name: as found on open (possibly empty or
    /// naming a missing theme), then the name of each selected theme.
    pub theme_name: String,
    pub use_nerd_fonts: bool,
    /// `[gui.keys]` as written: action name -> chords (an empty list unbinds).
    pub gui_key_overrides: std::collections::BTreeMap<String, Vec<String>>,
    /// Whether kimün checks GitHub for a newer release on startup.
    pub update_check: bool,
    /// Whether the TUI captures the mouse (read at startup only).
    pub mouse: bool,
    /// `[gui] reduce_motion`: whether the desktop app keeps its decorative
    /// motion still, or follows the system. Desktop-only: the TUI does not show it and carries it
    /// unchanged; it is written only when it differs from the config's
    /// value, so a save that did not touch it never adds the key.
    pub reduce_motion: ReduceMotion,
    /// `[gui] editor_font_family`: `None` = the theme's font. Desktop-only,
    /// written only when it differs from the config's value.
    pub editor_font_family: Option<String>,
    /// `[gui] editor_font_size` in pixels: `None` = the theme's size.
    /// Desktop-only, written only when it differs from the config's value.
    pub editor_font_size: Option<u8>,
    /// `[gui] rail`: the window edge the desktop app's Activity rail sits
    /// on (ADR-0055). Desktop-only, carried and written like
    /// `reduce_motion`.
    pub rail: RailPosition,
    /// Which-key reveal delay, see [`step_leader_delay`].
    pub leader_timeout_ms: u64,
    pub default_sort_field: SortFieldSetting,
    pub default_sort_order: SortOrderSetting,
    pub journal_sort_field: SortFieldSetting,
    pub journal_sort_order: SortOrderSetting,
    /// See [`step_autosave`].
    pub autosave_interval_secs: u64,
    pub editor_backend: EditorBackendSetting,
    /// The backends the Editor section cycles through.
    backends: Vec<EditorBackendSetting>,
}

impl PreferencesModel {
    /// The draft of `s`. Reads the theme list (custom themes come from disk).
    pub fn new(s: &AppSettings) -> Self {
        let themes = s.theme_list();
        let theme_idx = active_theme_index(&themes, &s.theme);
        Self {
            themes,
            theme_idx,
            theme_name: s.theme.clone(),
            use_nerd_fonts: s.use_nerd_fonts,
            update_check: s.update_check(),
            mouse: s.mouse(),
            reduce_motion: s.gui.reduce_motion(),
            editor_font_family: s.gui.editor_font_family(),
            editor_font_size: s.gui.editor_font_size(),
            rail: s.gui.rail(),
            gui_key_overrides: s.gui.key_overrides(),
            leader_timeout_ms: s.leader_timeout_ms,
            default_sort_field: s.default_sort_field,
            default_sort_order: s.default_sort_order,
            journal_sort_field: s.journal_sort_field,
            journal_sort_order: s.journal_sort_order,
            autosave_interval_secs: s.autosave_interval_secs,
            editor_backend: s.editor_backend,
            backends: BACKEND_CHOICES.iter().map(|(b, _)| *b).collect(),
        }
    }

    /// The same model without `backend` in the Editor section's cycle (the
    /// desktop app has no nvim engine). A configured `backend` stays in the
    /// draft until another one is chosen. Never drops the last backend.
    pub fn without_backend(mut self, backend: EditorBackendSetting) -> Self {
        if self.backends.len() > 1 {
            self.backends.retain(|b| *b != backend);
        }
        self
    }

    /// The backends the Editor section cycles through, in order.
    pub fn backends(&self) -> &[EditorBackendSetting] {
        &self.backends
    }

    /// The highlighted theme.
    pub fn selected_theme(&self) -> &Theme {
        debug_assert!(!self.themes.is_empty(), "the theme list is never empty");
        &self.themes[self.theme_idx.min(self.themes.len().saturating_sub(1))]
    }

    /// Select theme row `idx` (it becomes the draft's theme); returns the
    /// theme to preview, `None` (and no change) when out of range.
    pub fn select_theme(&mut self, idx: usize) -> Option<&Theme> {
        let t = self.themes.get(idx)?;
        self.theme_idx = idx;
        self.theme_name = t.name.clone();
        Some(t)
    }

    /// Move the theme selection by `delta` rows, wrapping at both ends;
    /// returns the theme to preview.
    pub fn move_theme(&mut self, delta: isize) -> Option<&Theme> {
        let len = self.themes.len() as isize;
        if len == 0 {
            return None;
        }
        let idx = (self.theme_idx as isize + delta).rem_euclid(len) as usize;
        self.select_theme(idx)
    }

    /// Step the which-key delay, see [`step_leader_delay`].
    pub fn step_leader_delay(&mut self, up: bool) {
        self.leader_timeout_ms = step_leader_delay(self.leader_timeout_ms, up);
    }

    /// Step the editor font size by one pixel from the draft (or from
    /// `theme_default` while unset), clamped to the allowed range.
    pub fn step_editor_font_size(&mut self, up: bool, theme_default: u8) {
        let current = i64::from(self.editor_font_size.unwrap_or(theme_default));
        let next = if up { current + 1 } else { current - 1 };
        self.editor_font_size = Some(crate::settings::gui::clamp_editor_font_size(next));
    }

    /// Cycle one sort setting to its next value.
    pub fn cycle_sort(&mut self, slot: SortSlot) {
        match slot {
            SortSlot::DefaultField => {
                self.default_sort_field = next_sort_field(self.default_sort_field)
            }
            SortSlot::DefaultOrder => {
                self.default_sort_order = next_sort_order(self.default_sort_order)
            }
            SortSlot::JournalField => {
                self.journal_sort_field = next_sort_field(self.journal_sort_field)
            }
            SortSlot::JournalOrder => {
                self.journal_sort_order = next_sort_order(self.journal_sort_order)
            }
        }
    }

    /// The labels of every value `slot` can take, in listing order (what a
    /// frontend offers as choices; indexes are [`Self::sort_selected`] and
    /// [`Self::set_sort`]'s).
    pub fn sort_choices(&self, slot: SortSlot) -> Vec<&'static str> {
        if slot.is_field() {
            SORT_FIELD_CHOICES.map(sort_field_label).to_vec()
        } else {
            SORT_ORDER_CHOICES.map(sort_order_label).to_vec()
        }
    }

    /// The index in [`Self::sort_choices`] of `slot`'s current value.
    pub fn sort_selected(&self, slot: SortSlot) -> Option<usize> {
        match slot {
            SortSlot::DefaultField => SORT_FIELD_CHOICES
                .iter()
                .position(|f| *f == self.default_sort_field),
            SortSlot::JournalField => SORT_FIELD_CHOICES
                .iter()
                .position(|f| *f == self.journal_sort_field),
            SortSlot::DefaultOrder => SORT_ORDER_CHOICES
                .iter()
                .position(|o| *o == self.default_sort_order),
            SortSlot::JournalOrder => SORT_ORDER_CHOICES
                .iter()
                .position(|o| *o == self.journal_sort_order),
        }
    }

    /// Set `slot` to choice `ix` of [`Self::sort_choices`]; an index past
    /// the list is ignored. `true` when it was set.
    pub fn set_sort(&mut self, slot: SortSlot, ix: usize) -> bool {
        if slot.is_field() {
            let Some(f) = SORT_FIELD_CHOICES.get(ix).copied() else {
                return false;
            };
            match slot {
                SortSlot::DefaultField => self.default_sort_field = f,
                _ => self.journal_sort_field = f,
            }
        } else {
            let Some(o) = SORT_ORDER_CHOICES.get(ix).copied() else {
                return false;
            };
            match slot {
                SortSlot::DefaultOrder => self.default_sort_order = o,
                _ => self.journal_sort_order = o,
            }
        }
        true
    }

    /// Display value of one sort setting.
    pub fn sort_label(&self, slot: SortSlot) -> &'static str {
        match slot {
            SortSlot::DefaultField => sort_field_label(self.default_sort_field),
            SortSlot::DefaultOrder => sort_order_label(self.default_sort_order),
            SortSlot::JournalField => sort_field_label(self.journal_sort_field),
            SortSlot::JournalOrder => sort_order_label(self.journal_sort_order),
        }
    }

    /// Step the autosave interval, see [`step_autosave`].
    pub fn step_autosave(&mut self, up: bool) {
        self.autosave_interval_secs = step_autosave(self.autosave_interval_secs, up);
    }

    /// Cycle the editor backend through [`PreferencesModel::backends`],
    /// wrapping at both ends. A backend that is not offered (a configured one
    /// this frontend dropped) moves to the first (`forward`) or last one.
    pub fn cycle_backend(&mut self, forward: bool) {
        let len = self.backends.len();
        if len == 0 {
            return;
        }
        let next = match self.backends.iter().position(|b| *b == self.editor_backend) {
            Some(i) if forward => (i + 1) % len,
            Some(i) => (i + len - 1) % len,
            None if forward => 0,
            None => len - 1,
        };
        self.editor_backend = self.backends[next];
    }

    /// Whether the draft differs from `initial` (the settings it was built
    /// from) in any setting [`PreferencesModel::apply`] writes. Workspace
    /// edits are not part of the draft: compare the settings they were made
    /// on for those. The theme counts as changed only when the selected
    /// theme is another than the one `initial`'s name resolves to
    /// ([`resolve_theme`]): with no theme configured (or one that is
    /// missing), picking a theme and going back to the one in effect is
    /// clean.
    pub fn dirty(&self, initial: &AppSettings) -> bool {
        self.theme_changed(initial)
            || self.use_nerd_fonts != initial.use_nerd_fonts
            || self.update_check != initial.update_check()
            || self.mouse != initial.mouse()
            || self.reduce_motion != initial.gui.reduce_motion()
            || !same_font_family(
                self.editor_font_family.as_deref(),
                initial.gui.editor_font_family().as_deref(),
            )
            || self.editor_font_size != initial.gui.editor_font_size()
            || self.rail != initial.gui.rail()
            || self.gui_key_overrides != initial.gui.key_overrides()
            || self.leader_timeout_ms != initial.leader_timeout_ms
            || self.default_sort_field != initial.default_sort_field
            || self.default_sort_order != initial.default_sort_order
            || self.journal_sort_field != initial.journal_sort_field
            || self.journal_sort_order != initial.journal_sort_order
            || self.autosave_interval_secs != initial.autosave_interval_secs
            || self.editor_backend != initial.editor_backend
    }

    /// Whether the draft's theme is another than the one in effect for
    /// `initial`: the names differ and so do the themes they resolve to.
    fn theme_changed(&self, initial: &AppSettings) -> bool {
        // Names only: no theme is cloned for the comparison (this runs on
        // every Preferences render).
        let resolved = |configured: &str| -> std::borrow::Cow<'_, str> {
            match self.themes.iter().find(|t| t.name == configured) {
                Some(t) => std::borrow::Cow::Borrowed(t.name.as_str()),
                None => std::borrow::Cow::Owned(Theme::default().name),
            }
        };
        self.theme_name != initial.theme && resolved(&self.theme_name) != resolved(&initial.theme)
    }

    /// Write the Appearance draft: the theme name, only when it differs.
    /// `true` when it was written (the frontend previews the new theme).
    pub fn apply_appearance(&self, s: &mut AppSettings) -> bool {
        if s.theme == self.theme_name {
            return false;
        }
        s.set_theme(self.theme_name.clone());
        true
    }

    /// Write the Display draft. The update check and mouse capture live in
    /// the global workspace config, created empty when there is none yet;
    /// reduced motion in `[gui]`, only when it changed (the rest of `[gui]`
    /// is kept).
    pub fn apply_display(&self, s: &mut AppSettings) {
        s.use_nerd_fonts = self.use_nerd_fonts;
        if s.gui.reduce_motion() != self.reduce_motion {
            s.gui.set_reduce_motion(self.reduce_motion);
        }
        if !same_font_family(
            s.gui.editor_font_family().as_deref(),
            self.editor_font_family.as_deref(),
        ) {
            s.gui
                .set_editor_font_family(self.editor_font_family.as_deref());
        }
        if s.gui.editor_font_size() != self.editor_font_size {
            s.gui.set_editor_font_size(self.editor_font_size);
        }
        if s.gui.rail() != self.rail {
            s.gui.set_rail(self.rail);
        }
        let global = &mut s
            .workspace_config
            .get_or_insert_with(WorkspaceConfig::new_empty)
            .global;
        global.update_check = self.update_check;
        global.mouse = self.mouse;
        s.leader_timeout_ms = self.leader_timeout_ms;
    }

    /// Write the `[gui.keys]` draft, only when it differs (the rest of `[gui]`
    /// is kept).
    pub fn apply_keys(&self, s: &mut AppSettings) {
        if s.gui.key_overrides() != self.gui_key_overrides {
            s.gui.set_key_overrides(&self.gui_key_overrides);
        }
    }

    /// Write the Sorting draft.
    pub fn apply_sorting(&self, s: &mut AppSettings) {
        s.default_sort_field = self.default_sort_field;
        s.default_sort_order = self.default_sort_order;
        s.journal_sort_field = self.journal_sort_field;
        s.journal_sort_order = self.journal_sort_order;
    }

    /// Write the Editor draft.
    pub fn apply_editor(&self, s: &mut AppSettings) {
        s.autosave_interval_secs = self.autosave_interval_secs;
        s.editor_backend = self.editor_backend;
    }

    /// Write the whole draft, section by section in sidebar order
    /// (Appearance, Display, Sorting, Editor). `true` when the theme
    /// changed.
    pub fn apply(&self, s: &mut AppSettings) -> bool {
        let theme_changed = self.apply_appearance(s);
        self.apply_display(s);
        self.apply_keys(s);
        self.apply_sorting(s);
        self.apply_editor(s);
        theme_changed
    }
}

/// Whether two editor font families are the same choice: both the theme's
/// font (`None`), or names that match whatever their ASCII capital letters
/// (font lookup ignores them too). A case-only difference is not a change,
/// so the config keeps the user's spelling.
pub fn same_font_family(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

// ── Workspaces ───────────────────────────────────────────────────────────────

/// The name a new workspace's field starts with when none exists yet.
pub const FIRST_WORKSPACE_NAME: &str = "default";

/// Whether there is a current workspace to reindex (the Indexing section is
/// inert without one).
pub fn has_vault(s: &AppSettings) -> bool {
    s.workspace_config
        .as_ref()
        .is_some_and(|wc| wc.get_current_workspace().is_some())
}

/// Why a workspace operation was refused.
#[derive(Debug, Clone)]
pub enum WorkspaceError {
    /// The name is empty (after trimming).
    EmptyName,
    /// Another workspace already has this name.
    Duplicate(String),
    /// No workspace has this name.
    NotFound(String),
    /// The current workspace cannot be deleted.
    IsCurrent(String),
    /// The workspace config refused to register it (invalid name, duplicate
    /// after lowercasing).
    Register(WorkspaceConfigError),
}

impl std::fmt::Display for WorkspaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WorkspaceError::EmptyName => write!(f, "Workspace name is empty."),
            WorkspaceError::Duplicate(name) => write!(f, "Workspace '{name}' already exists."),
            WorkspaceError::NotFound(name) => write!(f, "Workspace '{name}' does not exist."),
            WorkspaceError::IsCurrent(name) => {
                write!(f, "Workspace '{name}' is the current workspace.")
            }
            WorkspaceError::Register(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for WorkspaceError {}

/// A typed workspace name as the config keys it: trimmed, lowercased. The
/// only place that spelling lives; validation is
/// [`normalize_workspace_name`].
fn workspace_key(raw: &str) -> String {
    raw.trim().to_lowercase()
}

/// The one rule every workspace name goes through (add, rename, the name
/// check before a folder is picked): trimmed, not empty, lowercased, valid on
/// every filesystem, not taken by another workspace.
fn normalize_workspace_name(s: &AppSettings, raw: &str) -> Result<String, WorkspaceError> {
    let name = workspace_key(raw);
    if name.is_empty() {
        return Err(WorkspaceError::EmptyName);
    }
    if let Err(error) = validate_filename(&name) {
        return Err(WorkspaceError::Register(
            WorkspaceConfigError::InvalidName { name, error },
        ));
    }
    let exists = s
        .workspace_config
        .as_ref()
        .is_some_and(|wc| wc.workspaces.contains_key(&name));
    if exists {
        return Err(WorkspaceError::Duplicate(name));
    }
    Ok(name)
}

/// Check a typed name for a new workspace before its folder is chosen:
/// trimmed, lowercased, not empty, valid, not taken. Returns the normalized
/// name [`add_workspace`] registers.
pub fn check_new_workspace_name(s: &AppSettings, raw: &str) -> Result<String, WorkspaceError> {
    normalize_workspace_name(s, raw)
}

/// Register workspace `name` (lowercased) at `path`, creating the workspace
/// config when there is none yet. The first workspace becomes the current
/// one.
pub fn add_workspace(s: &mut AppSettings, name: &str, path: PathBuf) -> Result<(), WorkspaceError> {
    let name = normalize_workspace_name(s, name)?;
    let wc = s.workspace_config.get_or_insert_with(|| {
        s.config_version = CURRENT_CONFIG_VERSION;
        WorkspaceConfig::new_empty()
    });
    wc.add_workspace(name, path)
        .map_err(WorkspaceError::Register)
}

/// Rename workspace `old` to the trimmed `raw_new`. `Ok(true)` when renamed,
/// `Ok(false)` when there was nothing to do (empty or unchanged name, no such
/// workspace), `Err(Duplicate)` when another workspace has the name.
///
/// Through [`WorkspaceConfig::rename_workspace`], never by re-keying the map:
/// that also pins what the index and history files are called, and a rename
/// that skips it points the workspace at files that were never created.
pub fn rename_workspace(
    s: &mut AppSettings,
    old: &str,
    raw_new: &str,
) -> Result<bool, WorkspaceError> {
    if raw_new.trim().is_empty() || workspace_key(raw_new) == old {
        return Ok(false);
    }
    if s.workspace_config.is_none() {
        return Ok(false);
    }
    let new_name = normalize_workspace_name(s, raw_new)?;
    Ok(s.workspace_config
        .as_mut()
        .is_some_and(|wc| wc.rename_workspace(old, new_name)))
}

/// Remove workspace `name` from the config, returning its index and history
/// files for [`remove_workspace_artifacts`]. The current workspace cannot be
/// removed.
///
/// The artifacts are read while the entry still exists — both file names
/// come from its `file_key` — and are meant to be deleted after the settings
/// lock is released, since a delete can wait on a handle another process
/// holds.
pub fn take_workspace_for_delete(
    s: &mut AppSettings,
    name: &str,
) -> Result<(IndexFile, HistoryFile), WorkspaceError> {
    let Some(wc) = s.workspace_config.as_ref() else {
        return Err(WorkspaceError::NotFound(name.to_string()));
    };
    if name == wc.global.current_workspace {
        return Err(WorkspaceError::IsCurrent(name.to_string()));
    }
    if !wc.workspaces.contains_key(name) {
        return Err(WorkspaceError::NotFound(name.to_string()));
    }
    let artifacts = s.workspace_artifacts(name);
    if let Some(wc) = s.workspace_config.as_mut() {
        wc.workspaces.remove(name);
    }
    Ok(artifacts)
}

/// Delete a removed workspace's index and history (blocking: run it outside
/// the settings lock, off a UI thread). Returns the files that stayed behind,
/// already logged.
pub fn remove_workspace_artifacts(
    name: &str,
    index: &IndexFile,
    history: &HistoryFile,
) -> Vec<String> {
    let leftovers = crate::settings::delete_artifacts(index, history);
    if !leftovers.is_empty() {
        tracing::warn!(
            "workspace '{name}' removed, but these files stayed behind:\n{}",
            leftovers.join("\n")
        );
    }
    leftovers
}

/// Point workspace `name` at `path`. `true` when that moves the vault (the
/// settings are flagged for reindexing); a name with no entry is a no-op.
pub fn set_workspace_path(s: &mut AppSettings, name: &str, path: PathBuf) -> bool {
    let moved = s
        .workspace_config
        .as_ref()
        .and_then(|wc| wc.workspaces.get(name))
        .is_some_and(|entry| *entry.effective_path() != path);
    s.set_workspace_path(name, path);
    moved
}

/// One workspace change made from a Preferences view that persists each
/// change as it is made (the desktop app): applied first to a copy of the
/// settings, which is written, and only once that write succeeded to the
/// live settings — the same call both times, so the two cannot disagree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceEdit {
    /// Register a new workspace ([`add_workspace`]).
    Add { name: String, path: PathBuf },
    /// Rename `old` ([`rename_workspace`]); an empty name is refused.
    Rename { old: String, new: String },
    /// Remove a workspace that is not the current one
    /// ([`take_workspace_for_delete`]).
    Delete { name: String },
    /// Point a workspace at another folder ([`set_workspace_path`]).
    SetPath { name: String, path: PathBuf },
}

/// What a [`WorkspaceEdit`] did.
#[derive(Debug, Default)]
pub struct EditOutcome {
    /// Something changed (a rename to the same name, or a path to the same
    /// folder, does not).
    pub changed: bool,
    /// The edit was made on the current workspace (rename, path), or made
    /// the new one current (the first one added).
    pub current: bool,
    /// The workspace's folder changed ([`SetPath`](WorkspaceEdit::SetPath)):
    /// its index must be built again.
    pub moved: bool,
    /// The key an [`Add`](WorkspaceEdit::Add) registered or a
    /// [`Rename`](WorkspaceEdit::Rename) gave, as the config spells it.
    pub name: Option<String>,
    /// A deleted workspace's index and history, to remove outside the lock
    /// ([`remove_workspace_artifacts`]).
    pub artifacts: Option<(IndexFile, HistoryFile)>,
}

impl WorkspaceEdit {
    /// Apply the edit to `s`, with the validation the TUI's own calls have,
    /// plus: a rename to an empty name is refused rather than ignored.
    pub fn apply(&self, s: &mut AppSettings) -> Result<EditOutcome, WorkspaceError> {
        let current = s.current_workspace_name();
        let is_current = |name: &str| current.as_deref() == Some(name);
        match self {
            WorkspaceEdit::Add { name, path } => {
                let had_vault = has_vault(s);
                add_workspace(s, name, path.clone())?;
                let name = workspace_key(name);
                Ok(EditOutcome {
                    changed: true,
                    current: !had_vault
                        && s.current_workspace_name().as_deref() == Some(name.as_str()),
                    name: Some(name),
                    ..EditOutcome::default()
                })
            }
            WorkspaceEdit::Rename { old, new } => {
                if new.trim().is_empty() {
                    return Err(WorkspaceError::EmptyName);
                }
                let renamed = rename_workspace(s, old, new)?;
                Ok(EditOutcome {
                    changed: renamed,
                    current: is_current(old),
                    name: Some(workspace_key(new)),
                    ..EditOutcome::default()
                })
            }
            WorkspaceEdit::Delete { name } => {
                let artifacts = take_workspace_for_delete(s, name)?;
                Ok(EditOutcome {
                    changed: true,
                    artifacts: Some(artifacts),
                    ..EditOutcome::default()
                })
            }
            WorkspaceEdit::SetPath { name, path } => {
                if !workspace_exists(s, name) {
                    return Err(WorkspaceError::NotFound(name.clone()));
                }
                let moved = set_workspace_path(s, name, path.clone());
                Ok(EditOutcome {
                    changed: moved,
                    current: is_current(name),
                    moved,
                    ..EditOutcome::default()
                })
            }
        }
    }
}

/// Whether `name` is a registered workspace in `s`.
pub fn workspace_exists(s: &AppSettings, name: &str) -> bool {
    s.workspace_config
        .as_ref()
        .is_some_and(|wc| wc.workspaces.contains_key(name))
}

/// Make sure the folder a new workspace goes in exists (the first
/// workspace's suggested folder may not yet), through core. Returns it as
/// core resolved it. Blocking: run it off a UI thread.
pub fn prepare_workspace_folder(path: &std::path::Path) -> Result<PathBuf, String> {
    kimun_core::system::create_dir(path)
        .map(SystemPath::into_path_buf)
        .map_err(|e| e.to_string())
}

/// What an index rebuild reports when it finished, e.g. "Indexed in 1.2s".
pub fn indexed_in(duration: Duration) -> String {
    format!("Indexed in {duration:.1?}")
}

// ── Save plan and reindex runners ────────────────────────────────────────────

/// What saving the Preferences takes.
#[derive(Debug, Clone, PartialEq)]
pub enum SavePlan {
    /// The vault moved: rebuild its index on a throwaway vault
    /// ([`reindex_new_vault`]) and save only when that succeeds.
    NeedsReindex {
        workspace: SystemPath,
        cache: Option<IndexFile>,
    },
    /// Same vault: save straight away.
    SaveOnly,
}

/// Why a save cannot go ahead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// The vault changed to none at all.
    NoWorkspace,
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::NoWorkspace => write!(f, "No workspace set"),
        }
    }
}

impl std::error::Error for SaveError {}

/// What saving `current` takes when the Preferences opened on `initial`.
pub fn save_plan(current: &AppSettings, initial: &AppSettings) -> Result<SavePlan, SaveError> {
    if current.resolve_workspace_path() == initial.resolve_workspace_path() {
        return Ok(SavePlan::SaveOnly);
    }
    match reindex_target(current) {
        Some((workspace, cache)) => Ok(SavePlan::NeedsReindex { workspace, cache }),
        None => Err(SaveError::NoWorkspace),
    }
}

/// The current vault and its index file — what a reindex runs on. `None`
/// without a current workspace; the index is `None` when the current
/// workspace's name is empty (the vault's legacy default location).
pub fn reindex_target(s: &AppSettings) -> Option<(SystemPath, Option<IndexFile>)> {
    let workspace = s.resolve_workspace_path()?;
    let cache = s
        .workspace_config
        .as_ref()
        .map(|wc| wc.global.current_workspace.clone())
        .filter(|n| !n.is_empty())
        .map(|n| s.index_for(&n));
    Some((workspace, cache))
}

pub(crate) fn vault_config(workspace: SystemPath, cache: Option<IndexFile>) -> VaultConfig {
    let config = VaultConfig::new(workspace);
    match cache {
        Some(index) => config.with_index(index),
        None => config,
    }
}

/// Rebuild the index of the vault at `workspace` from scratch (a Save after
/// the vault moved, and Full Reindex) on a throwaway vault with its own
/// pool. Closing it does not touch the app's vault, and leaving it to drop
/// would keep a second handle on the index file open.
pub async fn reindex_new_vault(workspace: SystemPath, cache: Option<IndexFile>) -> IndexOutcome {
    let vault = match NoteVault::new(vault_config(workspace, cache)).await {
        Ok(vault) => vault,
        Err(e) => return IndexOutcome::Failed(e.to_string()),
    };
    let result = vault.recreate_index().await;
    vault.close().await;
    result.into()
}

/// Fast (incremental) reindex of the vault at `workspace` on a throwaway
/// vault, like [`reindex_new_vault`]. `Err` carries the message to show.
pub async fn fast_reindex(
    workspace: SystemPath,
    cache: Option<IndexFile>,
) -> Result<Duration, String> {
    let vault = NoteVault::new(vault_config(workspace, cache))
        .await
        .map_err(|e| e.to_string())?;
    let result = vault.index_notes(NotesValidation::Fast).await;
    vault.close().await;
    result.map_err(|e| e.to_string()).map(|r| r.duration)
}

// ── CFG drawer view ──────────────────────────────────────────────────────────

/// Shown for an action with no chord bound.
pub const UNBOUND: &str = "unbound";
/// Shown as the config path when the settings carry none.
pub const DEFAULT_CONFIG_LOCATION: &str = "default location";

/// What the CFG drawer view displays: a read-only settings summary.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ConfigInfo {
    pub theme_name: String,
    pub leader_key: String,
    pub preferences_key: String,
    pub leader_timeout_ms: u64,
    pub config_path: String,
}

/// The CFG view's summary of `s`. Resolves the theme (reads the theme list).
pub fn config_info(s: &AppSettings) -> ConfigInfo {
    let key_of = |a: &ActionShortcuts| {
        s.key_bindings
            .first_combo_for(a)
            .unwrap_or_else(|| UNBOUND.to_string())
    };
    ConfigInfo {
        theme_name: s.get_theme().name,
        leader_key: key_of(&ActionShortcuts::Leader),
        preferences_key: key_of(&ActionShortcuts::OpenPreferences),
        leader_timeout_ms: s.leader_timeout_ms,
        config_path: config_path_label(s),
    }
}

/// Where `s` is saved, as the CFG view shows it: the config file's path, or
/// [`DEFAULT_CONFIG_LOCATION`] when the settings carry none.
pub fn config_path_label(s: &AppSettings) -> String {
    s.config_file
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| DEFAULT_CONFIG_LOCATION.to_string())
}

#[cfg(test)]
mod tests;
