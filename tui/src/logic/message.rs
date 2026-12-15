//! The app message vocabulary and its payload types. Terminal-free and shared
//! by the TUI and the GUI, see ADR-0049.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::mpsc::UnboundedSender;

use kimun_core::toolkit::scan::LinkSpanKind;
use kimun_core::{NoteVault, nfs::VaultPath};

use crate::logic::nav::{DrawerView, HeadingTarget};
use crate::logic::properties::PropertyWriteError;
use crate::logic::sort::SortState;

/// Names the autosave tick of one note session ([`AppMessage::AutosaveOf`]),
/// unique for the life of the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TickId(u64);

impl TickId {
    /// An id no other tick has.
    pub fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        TickId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Which panel a sort selection applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortTarget {
    Sidebar,
    Query,
    /// The open sortable note browser: the Ctrl+K search browser or the
    /// Ctrl+O file finder.
    Browser,
}

/// The surface a save-current-query action sourced its query from. Carried
/// through the save-search dialog so the editor knows whether the Query
/// panel's breadcrumb should re-pin after the save — by identity, not by
/// comparing query text (equal text from different surfaces must not collide).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveSource {
    QueryPanel,
    NoteBrowser,
}

/// Terminal-free messages that components, screens and background tasks send
/// to the app loop, shared by the TUI and the GUI. Terminal input is not part
/// of it: the TUI loop wraps both in `app::events::AppEvent`.
#[derive(Debug)]
pub enum AppMessage {
    OpenScreen(ScreenEvent),

    // ── App-level messages ───────────────────────────────────────────────────
    Quit,
    Redraw,
    /// Write the open note(s) if dirty: every note the receiver holds.
    Autosave,
    /// One note session's periodic autosave tick ([`AutosaveTimer`]): the
    /// receiver writes that session's note only. A receiver with one
    /// session (the TUI) treats it as [`AppMessage::Autosave`].
    ///
    /// [`AutosaveTimer`]: crate::logic::session::AutosaveTimer
    AutosaveOf(TickId),
    /// A core write (the properties dialog) changed this note on disk: reload
    /// the editor buffer from disk if it is the open note.
    NoteReloadFromDisk(VaultPath),
    /// Background autosave task finished. `saved_revision` carries the
    /// editor's `content_revision` at the moment the save was *issued*
    /// on success, `None` if the write failed. The editor screen uses
    /// `path` to ignore stale completions for notes the user has
    /// already navigated away from, and `saved_revision` to clear the
    /// dirty flag iff the buffer is still at that revision (i.e. no
    /// edits during the save). `NonZeroU64` because the editor's
    /// `content_revision` is never zero.
    AutosaveCompleted {
        path: VaultPath,
        saved_revision: Option<NonZeroU64>,
        /// The note's recomputed title (first body line) from the save, so the
        /// sidebar row can be retitled. `None` when the save failed.
        title: Option<String>,
        /// Why the save failed, `None` on success. Also set for a conflict:
        /// check `conflict` first.
        error: Option<String>,
        /// The checked save refused (ADR 0091): the note changed on disk or
        /// is gone. `None` when it wrote or failed for another reason.
        conflict: Option<crate::logic::session::SaveConflict>,
    },
    /// The person's answer in the save-conflict dialog (ADR 0091): the
    /// editor runs it on the open note's conflict.
    ResolveConflict(crate::logic::session::ConflictChoice),
    /// Open a note (or directory) — `emphasis` carries the originating
    /// query's needles when the open comes from a query result, so the
    /// editor lights up the matched spans. Use
    /// [`AppMessage::open`] for the plain case.
    OpenPath {
        path: VaultPath,
        emphasis: Option<Vec<String>>,
    },
    /// Open an attachment (a non-note file) in the editor area's read-only
    /// attachment view. Sent by the file browser when an
    /// attachment row is activated.
    OpenAttachment(VaultPath),
    FocusSidebar,
    /// Switch the drawer to the given view and reveal it (sent by the
    /// activity rail and, later, by leader paths / mouse clicks).
    OpenDrawerView(DrawerView),
    /// Run the query `#<label>` in the FIND drawer (sent by the TAGS drawer).
    RunTagQuery(String),
    /// Jump the editor cursor to the heading an OUTLINE row stands for (sent
    /// by the OUTLINE drawer).
    JumpToHeading(HeadingTarget),
    /// Open the search query syntax reference (sent by the `[F1]` syntax
    /// chips on the FIND query box and the Ctrl+K browser).
    OpenQueryHelp,
    /// Open the shown attachment with the OS default program (sent by the
    /// attachment view's `Open externally` chip; the key is `FollowLink`).
    OpenAttachmentExternally,
    /// Open the sort dialog for a list (sent by a click on its sort chip).
    OpenSortDialog(SortTarget),
    /// Run a leader-tree action (sent by the command palette after it has
    /// closed itself, so the action sees no open overlay).
    ExecuteLeaderAction(crate::keys::leader::LeaderAction),
    /// Show a transient footer flash — async tasks report results with it.
    FlashMessage(String),
    /// A footer flash that stays long enough to read a full sentence, as a
    /// clip result does. Sent with the notice that `.kimun/wiki.toml`
    /// followed a move.
    LongFlash(String),
    /// A background web clip ended. The editor shows `text` where it can be
    /// read in full (a notice dialog when `notice` is set and no dialog is
    /// open, a longer flash otherwise) and opens `open` only when no dialog is
    /// open, so a late clip never closes a dialog the user is typing in.
    ClipFinished {
        text: String,
        notice: bool,
        open: Option<kimun_core::nfs::VaultPath>,
    },
    /// A flash for the next screen that can show one. Sent while a screen
    /// that drops flashes is live (Start, before any editor exists); the app
    /// parks it and delivers it on the next switch to the editor.
    ParkFlash(String),
    /// The self-update lifecycle (one owner in `app::handle_app_message` for the app-global
    /// bookkeeping, one in the editor screen for display).
    Update(UpdateFlow),
    /// Apply (and optionally persist) a resolved theme — sent by the theme
    /// picker: previews on selection move, persists on Enter. Carries the
    /// full `Theme` so applying never re-reads the themes directory.
    ApplyTheme {
        theme: Box<crate::settings::themes::Theme>,
        persist: bool,
    },
    /// Async-loaded backlink count for the link target under the editor
    /// cursor (status line 2's `→ target · N backlinks` affordance).
    LinkTargetMeta {
        target: String,
        kind: LinkSpanKind,
        count: usize,
    },
    /// Async-loaded backlink count for the note at `path` (status line 2).
    BacklinkCountLoaded {
        path: VaultPath,
        count: usize,
    },
    /// Property count of a note for the status bar (async-loaded).
    PropertyCountLoaded {
        path: VaultPath,
        count: usize,
    },
    /// Async-loaded git summary of the workspace at `root` for the status
    /// bar, `None` when it is not a git repository. `root` names which
    /// workspace asked, so an answer that outlives a switch is not shown.
    GitStatusLoaded {
        root: std::path::PathBuf,
        status: Option<crate::util::git_status::GitSummary>,
    },
    /// Sent by PreferencesScreen when user confirms Save. The shared settings
    /// reference already contains the updated values.
    PreferencesSaved,
    /// Sent by OnboardingScreen when the user confirms Finish on the summary
    /// step. The shared settings already contain the committed draft; the App loop
    /// rebuilds the vault and navigates to Start (same as PreferencesSaved).
    OnboardingFinished,
    /// Sent by PreferencesScreen when user discards or closes unchanged.
    ClosePreferences,
    /// Sent by VaultSection; PreferencesScreen::handle_app_message intercepts.
    OpenFileBrowser,
    /// Sent by IndexingSection; PreferencesScreen intercepts.
    TriggerFastReindex,
    TriggerFullReindex,
    /// Open (or create) today's journal entry and switch to it in the editor.
    OpenJournal,
    /// Dismiss the active editor overlay (note browser, Saved Searches modal,
    /// or dialog). The single close path for everything owned by `OverlayHost`.
    CloseOverlay,
    /// Follow the link under the editor cursor: its target as written (note
    /// name/path, attachment, external URL) and its kind.
    FollowLink {
        target: String,
        kind: LinkSpanKind,
    },
    /// Open the search modal pre-filled with `#<name>` to browse notes by label.
    FollowLabel(String),
    /// The link of a pasted clipboard image, saved as an attachment of
    /// `note`: insert `text` at the editor's cursor (replacing any active
    /// selection) and flash the outcome. When another note is open by then,
    /// nothing is inserted and the flash says so.
    InsertAtCursor {
        note: VaultPath,
        text: String,
    },

    /// File-operation requests and confirmations — owned by the editor
    /// screen's `handle_file_op`.
    FileOp(FileOp),
    /// An async result addressed to the open overlay (see **Overlay data** in
    /// CONTEXT.md). Routed only to the `OverlayHost`; with no (or the wrong)
    /// overlay open it is stale by definition and dropped.
    OverlayData(OverlayData),
    /// An async result addressed to the Ask workspace (see CONTEXT.md: Ask
    /// workspace). Its own family — Ask is a panel, not an overlay, so it is
    /// never routed through `OverlayData`.
    Ask(AskData),

    /// The Set up wiki leader job ended with this result.
    WikiSetupDone(Result<crate::logic::wiki_settings::PaletteOutcome, String>),

    /// The Preferences Wiki section read the declaration of the vault at
    /// `workspace`. The section drops it when it names another vault now.
    WikiLoaded {
        workspace: kimun_core::system::SystemPath,
        loaded: crate::logic::wiki_settings::Loaded,
    },
    /// The Preferences Wiki section applied its draft to the vault at
    /// `workspace`: the report lines, or the core's error.
    WikiApplied {
        workspace: kimun_core::system::SystemPath,
        result: Result<Vec<String>, String>,
    },

    /// An indexing pass ended (see `startup::IndexOutcome`).
    VaultIndexed(crate::logic::startup::IndexOutcome),

    // ── Workspace messages ──────────────────────────────────────────────
    /// User switched to a different workspace. Carries the workspace name.
    /// Handled by the App loop to rebuild the vault and navigate to StartScreen.
    WorkspaceSwitched(String),

    /// The saved-search save/select flow — owned by the editor screen's
    /// `handle_saved_search`.
    SavedSearch(SavedSearchFlow),

    /// Sort selection changed in the sort dialog — apply live to `target`
    /// (through its `SortableList`). When `persist` is set (sidebar's "save
    /// as default"), also write the choice to settings.
    SortChanged {
        target: SortTarget,
        state: SortState,
        persist: bool,
    },
}

/// Async data addressed to the Ask workspace. Its own family — Ask is a
/// panel, and `OverlayData` is routed only to the OverlayHost.
#[derive(Debug)]
pub enum AskData {
    /// A completed (or failed) answer for the turn with this id. Stale ids
    /// (cleared thread, superseded regenerate) are dropped by `Thread`.
    AnswerReady {
        turn_id: u64,
        result: Result<(String, Vec<crate::ask::AskSource>), String>,
        /// The note actions the answer proposes, when it proposes any.
        actions: Option<crate::ask::actions::ActionGroup>,
        /// The notes a lint answer explains without a fix card, to link from
        /// the answer. Empty for any other turn.
        review: Vec<VaultPath>,
        /// The tokens of the turn, shown under the answer. `None` when the
        /// answer reports no usage.
        usage: Option<crate::agent::llm::Usage>,
        /// How much of a long ingest source the model read, shown under the
        /// answer, and the part it read when the source is read in parts.
        /// `None` when it read all of it, or for any other turn.
        /// Boxed: it is rare, and it keeps `AppMessage` small.
        coverage: Option<Box<crate::agent::context::Coverage>>,
    },
    /// The outcome of running a confirmed action group: one entry per item that
    /// ran, in order, ending at the first failure.
    ActionsDone {
        turn_id: u64,
        results: Vec<(usize, Result<crate::ask::actions::ItemDone, String>)>,
        /// What the group did, for its undo. `None` when it changed no note.
        record: Option<kimun_core::UndoRecord>,
    },
    /// The outcome of undoing the last confirmed group, the one of turn
    /// `turn_id`. `Err` is a plain message.
    UndoDone {
        turn_id: u64,
        result: Result<kimun_core::UndoReport, String>,
    },
    /// What the start of an ingest found out about the vault: the first card,
    /// or the note to read at once. `Err` is a plain message for the turn.
    IngestStart {
        turn_id: u64,
        start: Result<crate::ask::ingest::IngestStart, String>,
    },
    /// The note text the source reader asked for. `None` = load failed.
    ReaderNote {
        path: VaultPath,
        text: Option<String>,
    },
}

/// The self-update lifecycle. Two owners by design: the App loop (`app::handle_app_message`) keeps the
/// app-global copy (seeding later-opened screens, persisting dismissals) and
/// forwards; the editor screen owns display (footer indicator, dialog).
#[derive(Debug, Clone)]
pub enum UpdateFlow {
    /// A newer release was found by the background update check.
    Available(crate::update::UpdateStatus),
    /// User chose "Update now" in the update dialog → run the self-update.
    Apply,
    /// User skipped a version in the update dialog → persist the dismissal and
    /// clear the indicator. Carries the version being skipped.
    Dismiss(String),
    /// Open the update dialog for the currently-known update (manual check).
    ShowDialog,
    /// Self-update finished installing → clear the pending notice (restart
    /// still required to run the new binary).
    Applied,
}

/// File-operation requests (open a dialog) and confirmations (an operation
/// succeeded). One owner: the editor screen's `handle_file_op`.
#[derive(Debug, Clone)]
pub enum FileOp {
    /// Request to show the file-operations menu (delete / rename / move).
    ShowMenu(VaultPath),
    /// Request to show the delete confirmation dialog for the given entry.
    ShowDelete(VaultPath),
    /// Request to show the rename dialog for the given entry.
    ShowRename(VaultPath),
    /// Request to show the move dialog for the given entry.
    ShowMove(VaultPath),
    /// Open the properties dialog for a note (leader `n p`, palette, status bar).
    ShowProperties(VaultPath),
    /// Request to show the create-note dialog pre-filled with body content —
    /// the Ask "save as note" action (`e` in `ThreadPanel`). Plain
    /// creates (follow-link, missing-note open) go straight through
    /// `ActiveDialog::create_note` inside the editor screen instead, since
    /// they already hold `vault` and don't need to cross a component
    /// boundary.
    ShowCreateWithContent { path: VaultPath, content: String },
    /// Request to show the new-note dialog for notes typed into `base`
    /// (the directory being browsed). `initial` pre-fills the name: the
    /// text typed into the FILES filter when it offered to create.
    ShowNewNote {
        base: VaultPath,
        initial: Option<String>,
    },
    /// Request to show the menu behind FILES' `[+]` chip (a new note or a
    /// new directory), for entries made in `base`.
    ShowNewMenu { base: VaultPath },
    /// Request to show the new-directory dialog for directories typed into
    /// `base`.
    ShowNewDirectory { base: VaultPath },
    /// Request to show the clip web page dialog, with `base` as the folder
    /// a plain note goes into.
    ShowClip { base: VaultPath },
    /// Notification that a note was just created at this path. The current
    /// screen refreshes its sidebar if it is browsing the note's directory.
    /// Opening the note is a separate concern (the creator emits `OpenPath`).
    Created(VaultPath),
    /// Confirmation that the given entry was successfully deleted.
    Deleted(VaultPath),
    /// Confirmation that an entry was successfully renamed.
    Renamed { from: VaultPath, to: VaultPath },
    /// Confirmation that an entry was successfully moved.
    Moved { from: VaultPath, to: VaultPath },
}

/// One row of the pinned-notes dialog: the pin and whether its note is
/// currently on disk (a pin is kept, and shown as missing, when it is not).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedRow {
    pub path: VaultPath,
    pub missing: bool,
}

/// An async result addressed to the open overlay — **Overlay data** in
/// CONTEXT.md. The `OverlayHost` is the only consumer; arriving with no (or
/// the wrong) overlay open means the overlay was closed or replaced while
/// the task ran, so the result is stale and dropped.
#[derive(Debug, Clone)]
pub enum OverlayData {
    /// Rename dialog: name availability check result.
    RenameValidation { available: bool },
    /// New-entry dialog: the vault's directories have loaded (for its
    /// directory choice).
    NewEntryDirectories(Result<Vec<VaultPath>, String>),
    /// New-entry dialog: whether `target` (the path the typed name resolved
    /// to) is free. A result for a path the input has since moved off is
    /// ignored.
    NewEntryValidation { target: VaultPath, available: bool },
    /// Clip dialog: whether the vault has a wiki declaration, so a clip
    /// can go to a source, or the vault's words when it cannot be read.
    ClipDeclaration(Result<bool, String>),
    /// Move dialog: the directory list has loaded (or could not be listed).
    MoveDirectoriesLoaded(Result<Vec<VaultPath>, String>),
    /// Move dialog: destination existence check result.
    MoveDestValidation { available: bool },
    /// Save-search dialog: existing saved-search names have loaded (drives
    /// the update/overwrite/save-new hint).
    SavedSearchNamesLoaded(Vec<String>),
    /// Pinned-notes dialog: the list (with existence flags) has loaded or
    /// reloaded after an edit — or that load failed. Carries its own error
    /// rather than sharing [`OverlayData::Error`], so a failure from some
    /// other overlay-started task (a rename confirmed just before the
    /// dialog opened) is never mistaken for the reload this dialog waits on.
    PinnedNotesLoaded(Result<Vec<PinnedRow>, String>),
    /// Every property key in the vault (search form), for key pickers.
    PropertyKeysLoaded(Vec<String>),
    /// The properties dialog's note (`path`), read: entries in file order, or
    /// the read error. A dialog ignores a result for another note.
    PropertiesLoaded {
        path: VaultPath,
        result: Result<Vec<kimun_core::note::PropertyEntry>, String>,
    },
    /// A properties-dialog write to `path` finished: flash text, or why it
    /// failed. A dialog ignores a result for another note.
    PropertyWritten {
        path: VaultPath,
        result: Result<String, PropertyWriteError>,
    },
    /// An overlay-initiated operation failed; carries a human-readable
    /// error message.
    Error(String),
}

/// The saved-search save/select flow. One owner: the editor screen's
/// `handle_saved_search`.
#[derive(Debug, Clone)]
pub enum SavedSearchFlow {
    /// Persist a saved search (emitted by the save-search dialog on submit).
    /// `source` is the surface the query was sourced from, decided when the
    /// dialog opened — it drives whether the panel breadcrumb re-pins.
    Confirmed {
        name: String,
        query: String,
        source: SaveSource,
    },
    /// A saved search was written to disk (success path of `Confirmed`).
    /// The editor re-pins the panel breadcrumb here — only once the write
    /// actually succeeded.
    Persisted {
        name: String,
        query: String,
        source: SaveSource,
    },
    /// The background saved-search write failed; surface it to the user.
    SaveFailed { name: String },
    /// A saved search was chosen in the Saved Searches modal.
    Selected { query: String, name: String },
}

impl AppMessage {
    /// The message that follows a link or a label. `None` for a footnote,
    /// which the footnote follow handles.
    pub fn follow(target: &crate::logic::editor::claim::FollowTarget) -> Option<Self> {
        use crate::logic::editor::claim::FollowTarget;
        match target {
            FollowTarget::Link { target, kind } => Some(AppMessage::FollowLink {
                target: target.clone(),
                kind: *kind,
            }),
            FollowTarget::Label(name) => Some(AppMessage::FollowLabel(name.clone())),
            FollowTarget::FootnoteMarker { .. } | FollowTarget::FootnoteDefinition { .. } => None,
        }
    }

    /// `OpenPath` without query emphasis — the common case.
    pub fn open(path: kimun_core::nfs::VaultPath) -> Self {
        AppMessage::OpenPath {
            path,
            emphasis: None,
        }
    }
}

// ── Screen events ────────────────────────────────────────────────────────
#[derive(Debug, Clone)]
pub enum ScreenEvent {
    Start,
    OpenPreferences,
    /// Open the guided-setup (onboarding) screen.
    OpenOnboarding,
    /// Open the settings screen with an error overlay already shown.
    OpenPreferencesWithError(String),
    /// Navigate to the editor for the given vault root path.
    OpenEditor(Arc<NoteVault>, VaultPath),
    /// Navigate to the browse screen for the given vault root and directory path.
    OpenBrowse(Arc<NoteVault>, VaultPath),
}

/// Convenience alias used throughout the codebase.
pub type AppTx = UnboundedSender<AppMessage>;

/// Sender helpers for the create-then-open sequence shared by every
/// note-creation site (create dialog, quick note, note browser, sidebar,
/// journal).
pub trait AppTxExt {
    /// Announce a freshly created note so sidebars browsing its directory
    /// refresh, then open it. The notification is gated on `created` (an
    /// already-existing note needs no refresh); the note is opened regardless.
    fn announce_and_open(&self, path: VaultPath, created: bool);
}

impl AppTxExt for AppTx {
    fn announce_and_open(&self, path: VaultPath, created: bool) {
        if created {
            self.send(AppMessage::FileOp(FileOp::Created(path.clone())))
                .ok();
        }
        self.send(AppMessage::open(path)).ok();
    }
}

/// A host wake-up: components call it from any thread when background work
/// finishes and the screen should be redrawn.
pub type Notifier = Arc<dyn Fn() + Send + Sync + 'static>;

/// Build a `Send + Sync` callback that fires `AppMessage::Redraw` on the
/// app event bus. Used by long-lived components (autocomplete query
/// task, etc.) that need to wake the render loop from a background
/// thread but should not be aware of `AppMessage` themselves.
pub fn redraw_callback(tx: AppTx) -> Notifier {
    Arc::new(move || {
        let _ = tx.send(AppMessage::Redraw);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn _assert_new_variants_exist(e: AppMessage) {
        match e {
            AppMessage::FileOp(FileOp::ShowDelete(_)) => {}
            AppMessage::FileOp(FileOp::ShowRename(_)) => {}
            AppMessage::FileOp(FileOp::ShowMove(_)) => {}
            AppMessage::FileOp(FileOp::ShowCreateWithContent {
                path: _,
                content: _,
            }) => {}
            AppMessage::FileOp(FileOp::Deleted(_)) => {}
            AppMessage::FileOp(FileOp::Renamed { from: _, to: _ }) => {}
            AppMessage::FileOp(FileOp::Moved { from: _, to: _ }) => {}
            AppMessage::OverlayData(OverlayData::Error(_)) => {}
            AppMessage::Ask(AskData::AnswerReady {
                turn_id: _,
                result: _,
                actions: _,
                review: _,
                usage: _,
                coverage: _,
            }) => {}
            AppMessage::Ask(AskData::ActionsDone {
                turn_id: _,
                results: _,
                record: _,
            }) => {}
            AppMessage::Ask(AskData::UndoDone {
                turn_id: _,
                result: _,
            }) => {}
            AppMessage::Ask(AskData::ReaderNote { path: _, text: _ }) => {}
            _ => {}
        }
    }

    #[test]
    fn ask_data_variants_construct() {
        let _ = AppMessage::Ask(AskData::AnswerReady {
            turn_id: 1,
            result: Ok(("answer".to_string(), vec![])),
            actions: None,
            review: Vec::new(),
            usage: None,
            coverage: None,
        });
        let _ = AppMessage::Ask(AskData::ActionsDone {
            turn_id: 3,
            results: vec![
                (0, Ok(crate::ask::actions::ItemDone::default())),
                (1, Err("boom".to_string())),
            ],
            record: None,
        });
        let _ = AppMessage::Ask(AskData::UndoDone {
            turn_id: 3,
            result: Ok(kimun_core::UndoReport::default()),
        });
        let _ = AppMessage::Ask(AskData::AnswerReady {
            turn_id: 2,
            result: Err("failed".to_string()),
            actions: None,
            review: Vec::new(),
            usage: None,
            coverage: None,
        });
        let _ = AppMessage::Ask(AskData::ReaderNote {
            path: VaultPath::new("note.md"),
            text: Some("body".to_string()),
        });
        let _ = AppMessage::Ask(AskData::ReaderNote {
            path: VaultPath::new("missing.md"),
            text: None,
        });
    }

    #[test]
    fn sort_events_construct() {
        use crate::logic::sort::SortState;
        use crate::logic::sort::{SortField, SortOrder};
        for target in [SortTarget::Sidebar, SortTarget::Query, SortTarget::Browser] {
            let _ = AppMessage::SortChanged {
                target,
                state: SortState {
                    field: SortField::Title,
                    order: SortOrder::Descending,
                    group_dirs: None,
                },
                persist: false,
            };
        }
    }
}
