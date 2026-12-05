//! The note actions an answer proposes, and the user's choice over them. Pure
//! state with no drawing code, so a GUI can share it. The group is built from
//! the proposals of the in-app agent, the user ticks items, and
//! [`ActionGroup::begin`] hands the ticked ones to a job that applies them
//! through core, as the actor that [`ActionGroup::generated_by`] names.

use kimun_core::nfs::VaultPath;
use kimun_core::{
    ActionTarget, NoteVault, RegroupFolder, RegroupParent, RegroupPlan, UndoReport, VaultAction,
    Zone,
};

use super::diff::DiffLine;
use crate::agent::proposal::{Proposal, RegroupFolderWire, RegroupParentWire, zone_hint};
use crate::agent::run::{ActionOutcome, ActionResult};
use crate::agent::text::plural;
use crate::logic::sort::truncate_cells;

/// The actor of a group of client steps. A client step runs no vault action,
/// so nothing stamps it.
pub const APP_ACTOR: &str = "kimun";

/// The actor of the actions the in-app agent proposes with `model`.
pub fn agent_actor(model: &str) -> String {
    format!("kimun/{model}")
}

/// Where one action stands.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemState {
    Pending,
    Done,
    /// Done, and the page was saved before. Nothing was fetched.
    DoneAlready,
    Failed(String),
    /// Skipped: an earlier action failed, or the item was not ticked.
    NotRun,
}

impl ItemState {
    /// The state word a card row shows after its text: empty while pending.
    pub fn note(&self) -> String {
        match self {
            ItemState::Pending => String::new(),
            ItemState::Done => "done".to_string(),
            ItemState::DoneAlready => "done (already saved)".to_string(),
            ItemState::Failed(m) => format!("failed: {m}"),
            ItemState::NotRun => "not run".to_string(),
        }
    }
}

/// The card line for `dropped` proposals that it does not show.
pub fn hidden_note(dropped: usize) -> String {
    if dropped == 1 {
        "1 proposed item is hidden (over the limit of 15, or not valid)".to_string()
    } else {
        format!("{dropped} proposed items are hidden (over the limit of 15, or not valid)")
    }
}

/// The card lines after an undo: what came back, then one line for each
/// note left alone with the reason, then a line when the group held an
/// action that undo cannot reverse.
pub fn undo_lines(report: &UndoReport) -> Vec<String> {
    let mut lines = vec![format!(
        "Undone: {} restored, {} removed",
        plural(report.restored.len(), "note", "notes"),
        report.removed.len()
    )];
    if !report.skipped.is_empty() {
        lines.push(format!(
            "{} left alone:",
            plural(report.skipped.len(), "note was", "notes were")
        ));
        for (path, reason) in &report.skipped {
            lines.push(format!("  {path}: {reason}"));
        }
    }
    if report.partial {
        lines.push(
            "A stamp of the sources or a regroup in this group cannot be undone.".to_string(),
        );
    }
    lines
}

/// The text a card row shows for an item: its label, and the state word after
/// two spaces once there is one.
fn row_text_of(label: &str, state: &ItemState) -> String {
    let note = state.note();
    if note.is_empty() {
        label.to_string()
    } else {
        format!("{label}  {note}")
    }
}

/// A step that only the frontend can run: it fetches a page, copies a note,
/// or saves the text of a file through the clip module and core, and no
/// vault action stands for it.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientStep {
    /// Save the page at `url` as a wiki source.
    ClipSource { url: String },
    /// Save the page at `url` as a plain note in `folder`.
    ClipNote { url: String, folder: VaultPath },
    /// Copy the note `from` into the sources folder.
    CopyToSources { from: VaultPath },
    /// Save `text`, read from the file `name` outside the vault, as a wiki
    /// source. `name` is the file name only, never its folder.
    SaveFileSource { name: String, text: String },
    /// Save `text`, read from the file `name`, as a plain note in `folder`.
    SaveFileNote {
        name: String,
        text: String,
        folder: VaultPath,
    },
}

/// What one card item runs: a core action or a client step.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemAction {
    Vault(VaultAction),
    Client(ClientStep),
}

impl ItemAction {
    /// The core action, for a test that reads one.
    #[cfg(test)]
    fn into_vault(self) -> VaultAction {
        match self {
            ItemAction::Vault(a) => a,
            ItemAction::Client(c) => panic!("{c:?}"),
        }
    }
}

/// What an item that ran leaves behind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemDone {
    /// The note a client step saved.
    pub saved: Option<VaultPath>,
    /// The page was already saved: nothing was fetched.
    pub already: bool,
    /// What a vault action changed, as core reports it. Empty for a client
    /// step.
    pub effect: kimun_core::ActionEffect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionItem {
    pub action: ItemAction,
    /// Plain words for the card, such as `Create notes/idea: "First line"`.
    pub label: String,
    pub ticked: bool,
    pub state: ItemState,
    /// The note a client step saved, once the item is done.
    pub saved: Option<VaultPath>,
    /// Extra lines the card can open under the row, such as one line for each
    /// page a regroup moves. Empty for most items.
    pub details: Vec<String>,
    /// Whether the card shows the details now.
    pub expanded: bool,
    /// What the action changes, line by line. Filled by
    /// [`super::diff::prepare_diffs`]; `None` for a client step or a regroup.
    pub diff: Option<Vec<DiffLine>>,
    /// The zone of the path the action writes. Filled by [`prepare_zones`];
    /// `None` for a client step, a regroup, a stamp or a log entry, and when
    /// the wiki declaration could not be read.
    pub zone: Option<Zone>,
    /// Where the Switch control moves the item. Only a create or an append
    /// in a vault with a wiki, outside the sources folder, has one.
    pub switch: Option<ZoneSwitch>,
    /// The zone the model asked for on a create or an append.
    /// [`prepare_zones`] moves the path there.
    pub zone_hint: Option<Zone>,
    /// A note made from the same source as this create, found by
    /// [`prepare_duplicates`]. The card names it and offers
    /// [`APPEND_INSTEAD`]; left alone, the create runs as proposed.
    pub duplicate: Option<VaultPath>,
}

/// The other place a create or an append can write to, with its zone:
/// the wiki folder, or the inbox of the user's notes.
#[derive(Debug, Clone, PartialEq)]
pub struct ZoneSwitch {
    pub path: VaultPath,
    pub zone: Zone,
}

/// The zone words a card row shows after its label: `in sources`, `in the
/// wiki`, `in your notes`.
pub fn zone_text(zone: Zone) -> String {
    let article = if zone == Zone::Wiki { "the " } else { "" };
    format!("in {article}{}", zone.label())
}

/// The words of the Switch control that moves an item into `zone`.
fn switch_text_to(zone: Zone) -> &'static str {
    match zone {
        Zone::Wiki => "Move to the wiki",
        _ => "Move to your notes",
    }
}

/// The words of the control that turns a create into an append to the note
/// made from the same source ([`ActionGroup::append_instead`]).
pub const APPEND_INSTEAD: &str = "Append instead";

/// The card hint for a group whose switchable items go both ways.
pub const SWAP_HINT: &str = "Swap wiki and notes";

/// The text a refused sources item shows: core never writes there.
const SOURCES_REFUSED: &str = "the sources folder is read-only";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupState {
    Open,
    Running,
    Finished,
    Dismissed,
    /// The undo of the finished group runs.
    Undoing,
    /// The group was undone; `ActionGroup::undo_note` says what came back.
    Undone,
}

impl ActionItem {
    /// Whether the card can open something under the row: a list or a diff.
    pub fn has_fold(&self) -> bool {
        !self.details.is_empty() || self.diff.as_ref().is_some_and(|d| !d.is_empty())
    }

    /// The card row text: the label, the zone words when the item has a
    /// zone, then the state word once the item has one.
    pub fn row_text(&self) -> String {
        match self.zone {
            Some(zone) => row_text_of(&format!("{}  {}", self.label, zone_text(zone)), &self.state),
            None => row_text_of(&self.label, &self.state),
        }
    }

    /// The card line that names the note made from the same source, `None`
    /// when the item has none.
    pub fn duplicate_text(&self) -> Option<String> {
        self.duplicate
            .as_ref()
            .map(|path| format!("A note from this source exists: {}", path.to_bare_string()))
    }

    /// The words of the item's Append instead control, `None` when it has
    /// no note from the same source or it failed.
    pub fn append_instead_text(&self) -> Option<&'static str> {
        (self.duplicate.is_some() && !self.is_failed()).then_some(APPEND_INSTEAD)
    }

    /// The words of the item's Switch control, `None` when it cannot switch.
    pub fn switch_text(&self) -> Option<&'static str> {
        self.switch.as_ref().map(|s| switch_text_to(s.zone))
    }

    /// Points the item at `to` when it writes the note `from`: its path (or
    /// the destination of a rename), zone, label and diff change. A create
    /// or an append gets `back` as its Switch; any other kind has none.
    /// Returns whether the item wrote `from`.
    fn follow_move(
        &mut self,
        from: &VaultPath,
        to: &ZoneSwitch,
        back: Option<&ZoneSwitch>,
    ) -> bool {
        let ItemAction::Vault(action) = &mut self.action else {
            return false;
        };
        let Some(path) = action.target_note_mut().filter(|p| same_note(p, from)) else {
            return false;
        };
        *path = to.path.clone();
        self.zone = Some(to.zone);
        self.switch = if matches!(
            action,
            VaultAction::CreateNote { .. } | VaultAction::AppendNote { .. }
        ) {
            back.cloned()
        } else {
            None
        };
        self.label = label(action);
        self.diff = super::diff::moved_diff(action, self.zone, self.diff.take());
        true
    }

    /// Whether the row shows in the error style: the item failed.
    pub fn is_failed(&self) -> bool {
        matches!(self.state, ItemState::Failed(_))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionGroup {
    pub items: Vec<ActionItem>,
    /// Proposals not shown: the agent dropped them, or their path did not parse.
    pub dropped: usize,
    pub state: GroupState,
    /// The actor the confirmed actions run as. Core writes it into the
    /// `generated` stamp of each wiki page they change.
    pub generated_by: String,
    /// Whether the card offers `Undo`: the group finished, it is the last
    /// confirmed group, and the thread holds its record.
    pub can_undo: bool,
    /// What the undo did, line by line ([`undo_lines`]). Empty before.
    pub undo_note: Vec<String>,
}

/// A note path from the model's raw string. `None` when the raw string is not
/// usable: empty, or not valid on every supported filesystem (checked before
/// `note_path_from`, which would silently repair it). A missing note extension
/// is added.
fn path(s: &str) -> Option<VaultPath> {
    // The same checks as a folder: a path that climbs out of its folder is
    // not a note the model may name.
    folder_path(s)?;
    let p = VaultPath::note_path_from(s);
    p.ensure_note().is_ok().then_some(p)
}

/// The vault action a proposal asks for. `None` when a path does not parse
/// or the proposal is no change to confirm.
fn to_vault_action(p: Proposal) -> Option<VaultAction> {
    Some(match p {
        Proposal::CreateNote {
            path: p,
            text,
            source,
            ..
        } => VaultAction::CreateNote {
            path: path(&p)?,
            text,
            // A blank source names nothing.
            source: source.filter(|s| !s.trim().is_empty()),
        },
        Proposal::AppendNote { path: p, text, .. } => VaultAction::AppendNote {
            path: path(&p)?,
            text,
        },
        Proposal::RenameNote { from, to } => VaultAction::RenameNote {
            from: path(&from)?,
            to: path(&to)?,
        },
        Proposal::SetProperty {
            path: p,
            key,
            value,
        } => VaultAction::SetProperty {
            path: path(&p)?,
            key,
            value,
        },
        Proposal::AddToList { path: p, key, item } => VaultAction::AddToList {
            path: path(&p)?,
            key,
            item,
        },
        Proposal::RemoveProperty { path: p, key } => VaultAction::RemoveProperty {
            path: path(&p)?,
            key,
        },
        Proposal::ReviseNote { path: p, old, new } => {
            // An empty `old` matches everywhere, so it is no edit to confirm.
            if old.is_empty() {
                return None;
            }
            VaultAction::ReviseNote {
                path: path(&p)?,
                old,
                new,
            }
        }
        Proposal::StampSources => VaultAction::StampSources,
        Proposal::Regroup { folders, parent } => {
            VaultAction::Regroup(regroup_plan(folders, parent)?)
        }
        Proposal::CiteSource { path: page, source } => VaultAction::CiteSource {
            page: path(&page)?,
            source: path(&source)?,
        },
        // An empty entry is no change to confirm, and core refuses it.
        Proposal::AddLogEntry { text } => {
            if text.trim().is_empty() {
                return None;
            }
            VaultAction::AddLogEntry { text }
        }
        // Core refuses an empty overwrite: it would wipe the note.
        Proposal::OverwriteNote {
            path: p,
            text,
            expected_hash,
        } => {
            if text.trim().is_empty() {
                return None;
            }
            // Ask always pins the read: the tool layer refuses a proposal
            // with no hash.
            VaultAction::OverwriteNote {
                path: path(&p)?,
                text,
                expected_hash: Some(expected_hash),
            }
        }
        Proposal::DeleteNote {
            path: p,
            expected_hash,
        } => VaultAction::DeleteNote {
            path: path(&p)?,
            expected_hash: Some(expected_hash),
        },
        Proposal::JournalAppend { date, text } => {
            if text.trim().is_empty() {
                return None;
            }
            VaultAction::JournalAppend { date, text }
        }
        // No vault action: the ask job turns it into the first card of an
        // ingest run (see [`ingest_note_path`]).
        Proposal::IngestNote { .. } => return None,
    })
}

/// The note of an `ingest_note` proposal, with the same path checks as every
/// other proposal. `None` for any other kind, or a path that does not parse.
pub fn ingest_note_path(p: &Proposal) -> Option<VaultPath> {
    match p {
        Proposal::IngestNote { path: p } => path(p),
        _ => None,
    }
}

/// Whether `action` deletes a note. A delete needs its own tick: its item
/// starts unticked, even inside a group the user confirms (spec Q2).
pub fn is_delete(action: &ItemAction) -> bool {
    matches!(action, ItemAction::Vault(VaultAction::DeleteNote { .. }))
}

/// The card line under a group that holds a delete the user has not ticked.
pub const DELETE_TICK_HINT: &str =
    "A delete runs only if you tick it. Unticked deletes are skipped.";

/// A folder path from the model's raw string: valid, not the root, and with no
/// `..` in it. A note extension is not added.
fn folder_path(s: &str) -> Option<VaultPath> {
    if s.trim().is_empty() || !VaultPath::is_valid(s) {
        return None;
    }
    let p = VaultPath::new(s);
    (!p.is_root_or_empty() && p.flatten() == p).then_some(p)
}

/// The plan of a regroup proposal. `None` when it has no folder or any path
/// does not parse.
fn regroup_plan(
    folders: Vec<RegroupFolderWire>,
    parent: Option<RegroupParentWire>,
) -> Option<RegroupPlan> {
    if folders.is_empty() {
        return None;
    }
    let folders = folders
        .into_iter()
        .map(|f| {
            Some(RegroupFolder {
                folder: folder_path(&f.folder)?,
                description: f.description,
                pages: f.pages.iter().map(|p| path(p)).collect::<Option<_>>()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let parent = match parent {
        Some(p) => Some(RegroupParent {
            group_page: path(&p.group_page)?,
            description: p.description,
        }),
        None => None,
    };
    Some(RegroupPlan { folders, parent })
}

/// The label of a regroup once core has counted what it does.
fn regroup_label(preview: &kimun_core::RegroupPreview) -> String {
    let n = preview.outside_notes;
    format!(
        "Regroup: move {} into {}. {} outside the wiki {}.",
        plural(preview.pages, "page", "pages"),
        plural(preview.folders, "folder", "folders"),
        plural(n, "note", "notes"),
        if n == 1 { "changes" } else { "change" },
    )
}

/// Fills the label and the details of each regroup item from the preview of
/// core. A preview that fails marks its item failed with the error text and
/// unticks it.
pub async fn prepare_regroups(group: &mut ActionGroup, vault: &NoteVault) {
    for item in &mut group.items {
        let ItemAction::Vault(VaultAction::Regroup(plan)) = &item.action else {
            continue;
        };
        match vault.regroup_preview(plan).await {
            Ok(preview) => {
                item.label = regroup_label(&preview);
                item.details = preview.lines;
            }
            Err(e) => {
                item.state = ItemState::Failed(e.to_string());
                item.ticked = false;
            }
        }
    }
}

/// The path whose zone the card shows: the note the action names (core's
/// [`ActionTarget::note`]), or the journal entry it writes. The log shows
/// no zone, and a stamp or a regroup names no note.
fn zone_path(action: &VaultAction, vault: &NoteVault) -> Option<VaultPath> {
    match action.target() {
        ActionTarget::Journal(date) => vault.journal_entry_path(date).ok().map(|(_, entry)| entry),
        ActionTarget::WikiLog | ActionTarget::FoundAtRun => None,
        named @ (ActionTarget::Note(_) | ActionTarget::Move { .. } | ActionTarget::Delete(_)) => {
            named.note().cloned()
        }
    }
}

/// The note path an item's action names and writes ([`ActionTarget::note`]).
/// `None` for a client step.
fn written_note(action: &ItemAction) -> Option<&VaultPath> {
    match action {
        ItemAction::Vault(action) => action.target().note(),
        ItemAction::Client(_) => None,
    }
}

/// Whether two paths name the same note: by component after `.` and `..`
/// are resolved, ignoring case and a leading separator.
fn same_note(a: &VaultPath, b: &VaultPath) -> bool {
    a.flatten().is_like(&b.flatten())
}

/// Where a note at `path` goes when it moves to `zone`: the same file name in
/// the wiki folder, or in the inbox for the user's notes.
pub fn moved_path(path: &VaultPath, zone: Zone, wiki: &VaultPath, inbox: &VaultPath) -> VaultPath {
    let folder = if zone == Zone::Wiki { wiki } else { inbox };
    folder.append(&path.tail(1))
}

/// Names, on each create from a source outside the wiki, a note of the
/// user's made from the same source: one whose `source` property, or else
/// `source_url` (a saved clip), is the create's source. A create from pasted
/// text has no such note, and a note in the sources folder or the wiki is
/// never offered. Runs after [`prepare_zones`]; a lookup that fails is
/// logged and the item keeps no note, so the create runs as proposed.
pub async fn prepare_duplicates(group: &mut ActionGroup, vault: &NoteVault) {
    for item in &mut group.items {
        let ItemAction::Vault(VaultAction::CreateNote {
            source: Some(source),
            ..
        }) = &item.action
        else {
            continue;
        };
        if source.trim().eq_ignore_ascii_case("pasted")
            || matches!(item.zone, Some(Zone::Wiki | Zone::Sources))
        {
            continue;
        }
        for key in [kimun_core::SOURCE_PROPERTY, kimun_core::SOURCE_URL] {
            let found = match vault.note_by_text_property(key, source).await {
                Ok(found) => found,
                Err(e) => {
                    log::warn!("Ask cannot look for a note from {source}: {e}");
                    None
                }
            };
            let Some(found) = found else { continue };
            if matches!(vault.zone_of(&found).await, Ok(Zone::General)) {
                item.duplicate = Some(found);
                break;
            }
        }
    }
}

/// Fills the zone of each vault item, and the Switch of each create and
/// append in a vault with a wiki. A create whose model hint names the other
/// zone moves there first, and every item on the same note moves with it,
/// as with [`ActionGroup::switch_zone`]. An append is never moved by its own hint:
/// its path names a note that may exist. A target in the sources folder
/// fails at once and is unticked, because core refuses every write there.
/// When the wiki declaration cannot be read, no item gets a zone and the
/// error goes to the log: the card shows no zone words, and core's own
/// checks still guard the run.
pub async fn prepare_zones(group: &mut ActionGroup, vault: &NoteVault) {
    let wiki = match vault.wiki_declaration().await {
        Ok(declaration) => declaration.map(|d| d.wiki_path()),
        Err(e) => {
            log::warn!("Ask cannot read the wiki declaration for the card zones: {e}");
            return;
        }
    };
    let inbox = vault.inbox_path().clone();
    for item in &mut group.items {
        let ItemAction::Vault(action) = &item.action else {
            continue;
        };
        let Some(target) = zone_path(action, vault) else {
            continue;
        };
        let zone = match vault.zone_of(&target).await {
            Ok(zone) => zone,
            Err(e) => {
                log::warn!("Ask cannot tell the zone of {target}: {e}");
                continue;
            }
        };
        item.zone = Some(zone);
        if zone == Zone::Sources {
            item.state = ItemState::Failed(SOURCES_REFUSED.to_string());
            item.ticked = false;
            continue;
        }
        let switchable = matches!(
            action,
            VaultAction::CreateNote { .. } | VaultAction::AppendNote { .. }
        );
        let Some(wiki) = wiki.as_ref().filter(|_| switchable) else {
            continue;
        };
        item.switch = other_place(vault, &target, zone, wiki, &inbox).await;
    }
    // The hints, once every item has its zone. A create moved here takes the
    // items on its note along.
    let Some(wiki) = wiki.as_ref() else {
        return;
    };
    for index in 0..group.items.len() {
        let item = &group.items[index];
        let Some(place) = item
            .switch
            .clone()
            .filter(|place| item.zone_hint == Some(place.zone))
        else {
            continue;
        };
        if !matches!(
            item.action,
            ItemAction::Vault(VaultAction::CreateNote { .. })
        ) {
            continue;
        }
        // The way back goes to the inbox or the wiki folder, not to the
        // path the model wrote, like every other switch.
        let back = other_place(vault, &place.path, place.zone, wiki, &inbox).await;
        group.move_note(index, &place, back.as_ref());
    }
}

/// The other place of a create or an append at `target` in `zone`: the wiki
/// folder for the user's notes, the inbox for the wiki. `None` when the move
/// would not land in the other zone: a wiki at the vault root, for one, has
/// no place outside it.
async fn other_place(
    vault: &NoteVault,
    target: &VaultPath,
    zone: Zone,
    wiki: &VaultPath,
    inbox: &VaultPath,
) -> Option<ZoneSwitch> {
    let other = if zone == Zone::Wiki {
        Zone::General
    } else {
        Zone::Wiki
    };
    let path = moved_path(target, other, wiki, inbox);
    match vault.zone_of(&path).await {
        Ok(landed) if landed == other => Some(ZoneSwitch { path, zone: landed }),
        Ok(_) => None,
        Err(e) => {
            log::warn!("Ask cannot tell the zone of {path}: {e}");
            None
        }
    }
}

/// Widest text preview a label shows, in terminal cells.
const PREVIEW_CELLS: usize = 40;

/// The text a create or append writes, as one short line for the card: the
/// first line that is not blank, cut to [`PREVIEW_CELLS`] on a character
/// boundary, in quotes. The character count follows when the preview does not
/// show the whole text.
fn preview(text: &str) -> String {
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let shown = truncate_cells(first, PREVIEW_CELLS);
    if shown == text.trim() {
        return format!("\"{shown}\"");
    }
    let count = text.chars().count();
    let unit = if count == 1 {
        "character"
    } else {
        "characters"
    };
    format!("\"{shown}\" ({count} {unit})")
}

/// Widest `old` or `new` text of a revise label, in terminal cells.
const REVISE_CELLS: usize = 60;

/// Characters of shared text a revise preview keeps on each side of the
/// change.
const REVISE_CONTEXT: usize = 10;

/// A revise text on one line: every line break becomes a space.
fn flatten(text: &str) -> Vec<char> {
    text.chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect()
}

/// The `old` and `new` previews of a revise. The text both share at the start
/// and at the end is removed first, except [`REVISE_CONTEXT`] characters on
/// each side of the change, and `…` marks a side that was cut. Each preview is
/// then cut to [`REVISE_CELLS`] on a character boundary, with `…` last. So a
/// change deep in a long text still shows in both previews. Equal texts show
/// the plain cut of both.
fn revise_previews(old: &str, new: &str) -> (String, String) {
    let (old, new) = (flatten(old), flatten(new));
    let cut = |chars: &[char]| {
        let text: String = chars.iter().collect();
        truncate_cells(&text, REVISE_CELLS).into_owned()
    };
    if old == new {
        return (cut(&old), cut(&new));
    }
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - prefix;
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    let start = prefix.saturating_sub(REVISE_CONTEXT);
    let trail = suffix.saturating_sub(REVISE_CONTEXT);
    let window = |chars: &[char]| {
        let mut shown = Vec::with_capacity(chars.len() + 2);
        if start > 0 {
            shown.push('…');
        }
        shown.extend_from_slice(&chars[start..chars.len() - trail]);
        if trail > 0 {
            shown.push('…');
        }
        cut(&shown)
    };
    (window(&old), window(&new))
}

/// A property value on one short line, cut like a preview but with no quotes.
fn one_line(value: &str) -> String {
    let first = value.lines().map(str::trim).next().unwrap_or("");
    truncate_cells(first, PREVIEW_CELLS).into_owned()
}

fn label(action: &VaultAction) -> String {
    match action {
        VaultAction::CreateNote { path, text, .. } => {
            format!("Create {}: {}", path.to_bare_string(), preview(text))
        }
        VaultAction::AppendNote { path, text } => {
            format!("Append to {}: {}", path.to_bare_string(), preview(text))
        }
        VaultAction::RenameNote { from, to } => {
            format!(
                "Rename {} to {}",
                from.to_bare_string(),
                to.to_bare_string()
            )
        }
        VaultAction::SetProperty { path, key, value } => {
            format!(
                "Set {key} = {} on {}",
                one_line(value),
                path.to_bare_string()
            )
        }
        VaultAction::AddToList { path, key, item } => {
            format!(
                "Add \"{}\" to {key} on {}",
                one_line(item),
                path.to_bare_string()
            )
        }
        VaultAction::RemoveProperty { path, key } => {
            format!("Remove {key} from {}", path.to_bare_string())
        }
        VaultAction::ReviseNote { path, old, new } => {
            let (old, new) = revise_previews(old, new);
            format!(
                "Revise {}: \"{old}\" becomes \"{new}\"",
                path.to_bare_string()
            )
        }
        VaultAction::StampSources => "Stamp the sources that have no hash".to_string(),
        VaultAction::Regroup(plan) => {
            let pages: usize = plan.folders.iter().map(|f| f.pages.len()).sum();
            format!(
                "Regroup: move {} into {}.",
                plural(pages, "page", "pages"),
                plural(plan.folders.len(), "folder", "folders")
            )
        }
        VaultAction::CiteSource { page, source } => {
            format!(
                "Cite {} on {}",
                source.to_bare_string(),
                page.to_bare_string()
            )
        }
        VaultAction::AddLogEntry { text } => format!("Add to the log: {}", one_line(text)),
        VaultAction::OverwriteNote { path, text, .. } => {
            format!(
                "Replace all of {} with: {}",
                path.to_bare_string(),
                preview(text)
            )
        }
        VaultAction::DeleteNote { path, .. } => format!("Delete {}", path.to_bare_string()),
        VaultAction::JournalAppend { date, text } => match date {
            Some(date) => format!("Add to the journal of {date}: {}", preview(text)),
            None => format!("Add to today's journal: {}", preview(text)),
        },
    }
}

impl ActionGroup {
    /// Whether the group waits for the user to confirm or dismiss it.
    pub fn is_open(&self) -> bool {
        self.state == GroupState::Open
    }

    /// Whether the group's job, or its undo, is running.
    pub fn is_running(&self) -> bool {
        matches!(self.state, GroupState::Running | GroupState::Undoing)
    }

    /// Starts the undo: the group becomes `Undoing` and the `Undo` chip goes.
    /// Returns `false`, changing nothing, unless the group finished and
    /// offers `Undo`, so a double press undoes once.
    pub fn begin_undo(&mut self) -> bool {
        if self.state != GroupState::Finished || !self.can_undo {
            return false;
        }
        self.state = GroupState::Undoing;
        self.can_undo = false;
        true
    }

    /// Records the outcome of the undo. A report makes the group `Undone`. A
    /// failure puts it back to `Finished`, with the message, and no `Undo`:
    /// the record is spent. Ignored unless the group is `Undoing`.
    pub fn finish_undo(&mut self, result: &Result<UndoReport, String>) {
        if self.state != GroupState::Undoing {
            return;
        }
        match result {
            Ok(report) => {
                self.state = GroupState::Undone;
                self.undo_note = undo_lines(report);
            }
            Err(e) => {
                self.state = GroupState::Finished;
                self.undo_note = vec![format!("Undo failed: {e}")];
            }
        }
    }

    /// The number key of row `index` (0-based): shown only while the group is
    /// open and for the first nine rows.
    pub fn key_hint(&self, index: usize) -> Option<usize> {
        (self.is_open() && index < 9).then_some(index + 1)
    }

    /// [`DELETE_TICK_HINT`] while the group is open and holds a delete the
    /// user has not ticked, so the card says why that row will not run.
    pub fn delete_hint(&self) -> Option<&'static str> {
        (self.is_open() && self.items.iter().any(|i| !i.ticked && is_delete(&i.action)))
            .then_some(DELETE_TICK_HINT)
    }

    /// Whether the card offers only `Dismiss`: it is open and no item is left to
    /// confirm.
    pub fn only_dismiss(&self) -> bool {
        self.is_open() && self.items.is_empty()
    }

    /// Builds the group from `p` as a test makes it, run as the scripted
    /// model's actor; see [`Self::from_agent_proposals`].
    #[cfg(test)]
    pub fn from_proposals(p: Vec<Proposal>, dropped: usize) -> Option<ActionGroup> {
        Self::from_agent_proposals(p, dropped, agent_actor("test-model"))
    }

    /// Builds the group from the proposals, run as `generated_by`. A
    /// proposal whose path does not parse is dropped and counted. `dropped`
    /// is `model_dropped` (what the agent dropped before) plus that count. Returns `None` only when no item
    /// is left and `dropped` is 0. With no item but `dropped > 0` the group
    /// has empty `items`, so the card can still say that N items were hidden.
    pub fn from_agent_proposals(
        p: Vec<Proposal>,
        model_dropped: usize,
        generated_by: String,
    ) -> Option<ActionGroup> {
        let total = p.len();
        let items: Vec<ActionItem> = p
            .into_iter()
            .filter_map(|p| {
                let hint = match &p {
                    Proposal::CreateNote { zone, .. } | Proposal::AppendNote { zone, .. } => {
                        zone_hint(zone.as_deref())
                    }
                    _ => None,
                };
                Some((to_vault_action(p)?, hint))
            })
            .map(|(action, zone_hint)| ActionItem {
                label: label(&action),
                // A delete needs its own tick: it starts unticked.
                ticked: !matches!(action, VaultAction::DeleteNote { .. }),
                action: ItemAction::Vault(action),
                state: ItemState::Pending,
                saved: None,
                details: Vec::new(),
                expanded: false,
                diff: None,
                zone: None,
                switch: None,
                zone_hint,
                duplicate: None,
            })
            .collect();
        let dropped = model_dropped + (total - items.len());
        if items.is_empty() && dropped == 0 {
            return None;
        }
        Some(ActionGroup {
            items,
            dropped,
            state: GroupState::Open,
            generated_by,
            can_undo: false,
            undo_note: Vec::new(),
        })
    }

    /// A group of one client step, ticked, for the ingest flow.
    pub fn client(step: ClientStep, label: String) -> ActionGroup {
        ActionGroup {
            items: vec![ActionItem {
                action: ItemAction::Client(step),
                label,
                ticked: true,
                state: ItemState::Pending,
                saved: None,
                details: Vec::new(),
                expanded: false,
                diff: None,
                zone: None,
                switch: None,
                zone_hint: None,
                duplicate: None,
            }],
            dropped: 0,
            state: GroupState::Open,
            generated_by: APP_ACTOR.to_string(),
            can_undo: false,
            undo_note: Vec::new(),
        }
    }

    /// Flips one item. Ignored for an index out of range, a group that is
    /// not open, or an item that failed before the confirm (a regroup that
    /// core refused at preview), so its reason stays.
    pub fn toggle(&mut self, index: usize) {
        if self.state != GroupState::Open {
            return;
        }
        if let Some(item) = self.items.get_mut(index)
            && !matches!(item.state, ItemState::Failed(_))
        {
            item.ticked = !item.ticked;
        }
    }

    /// Moves item `index` between the wiki and the user's notes. Returns
    /// `false`, changing nothing, unless the group is open and the item can
    /// switch and did not fail.
    pub fn switch_zone(&mut self, index: usize) -> bool {
        if self.state != GroupState::Open {
            return false;
        }
        let Some(item) = self.items.get(index).filter(|i| !i.is_failed()) else {
            return false;
        };
        let (Some(to), Some(zone)) = (item.switch.clone(), item.zone) else {
            return false;
        };
        let Some(from) = written_note(&item.action).cloned() else {
            return false;
        };
        self.move_note(index, &to, Some(&ZoneSwitch { path: from, zone }));
        true
    }

    /// Turns item `index`, a create with a note from the same source, into
    /// an append of its text (below any properties block) to that note.
    /// Every item of the group that writes the new note follows it to the
    /// old one, as with a switch. Returns `false`, changing nothing, unless
    /// the group is open and the item has such a note and did not fail.
    pub fn append_instead(&mut self, index: usize) -> bool {
        if self.state != GroupState::Open {
            return false;
        }
        let Some(item) = self.items.get(index).filter(|i| !i.is_failed()) else {
            return false;
        };
        let (Some(to), ItemAction::Vault(VaultAction::CreateNote { text, .. })) =
            (item.duplicate.clone(), &item.action)
        else {
            return false;
        };
        let text = kimun_core::note::text_below_frontmatter(text).to_string();
        let zone = item.zone.unwrap_or(Zone::General);
        self.move_note(index, &ZoneSwitch { path: to, zone }, None);
        let item = &mut self.items[index];
        let ItemAction::Vault(VaultAction::CreateNote { path, .. }) = &item.action else {
            return false;
        };
        let action = VaultAction::AppendNote {
            path: path.clone(),
            text,
        };
        item.label = label(&action);
        item.diff = super::diff::moved_diff(&action, item.zone, None);
        item.action = ItemAction::Vault(action);
        item.duplicate = None;
        item.switch = None;
        true
    }

    /// Moves the note that item `index` writes to `to`: every item of the
    /// group that writes the same note follows, so a create keeps its
    /// appends, properties and cites, and a rename into that note keeps its
    /// destination. Each create and append on it gets `back` as its Switch.
    /// One path for the Switch control, `w` and a model hint.
    fn move_note(&mut self, index: usize, to: &ZoneSwitch, back: Option<&ZoneSwitch>) {
        let Some(from) = self
            .items
            .get(index)
            .and_then(|item| written_note(&item.action).cloned())
        else {
            return;
        };
        for item in &mut self.items {
            item.follow_move(&from, to, back);
        }
    }

    /// Moves every note that can switch, as `w` does on the card. A note
    /// that several items write moves once.
    pub fn switch_all(&mut self) {
        let mut landed: Vec<VaultPath> = Vec::new();
        for index in 0..self.items.len() {
            let item = &self.items[index];
            let Some(here) = written_note(&item.action).cloned() else {
                continue;
            };
            if landed.iter().any(|p| same_note(p, &here)) {
                continue;
            }
            let to = item.switch.as_ref().map(|s| s.path.clone());
            if self.switch_zone(index)
                && let Some(to) = to
            {
                landed.push(to);
            }
        }
    }

    /// The card hint of `w` while the group is open and an item can switch:
    /// the way every such item goes, or [`SWAP_HINT`] when they go both ways.
    pub fn switch_hint(&self) -> Option<&'static str> {
        if !self.is_open() {
            return None;
        }
        let mut ways = self
            .items
            .iter()
            .filter(|i| !i.is_failed())
            .filter_map(ActionItem::switch_text);
        let first = ways.next()?;
        Some(if ways.all(|w| w == first) {
            first
        } else {
            SWAP_HINT
        })
    }

    /// Whether an item has a list or a diff to show.
    pub fn has_details(&self) -> bool {
        self.items.iter().any(ActionItem::has_fold)
    }

    /// Whether `d` can open or close the lists: the card is on screen (not
    /// dismissed) and an item has a list or a diff. It also holds after a confirm, when
    /// a long list may be open.
    pub fn can_toggle_details(&self) -> bool {
        self.state != GroupState::Dismissed && self.has_details()
    }

    /// Opens the list of every item that has one, or closes them all when
    /// they are all open. Nothing happens for a group with no list.
    pub fn toggle_all_details(&mut self) {
        let all_open = self
            .items
            .iter()
            .filter(|i| i.has_fold())
            .all(|i| i.expanded);
        for item in self.items.iter_mut().filter(|i| i.has_fold()) {
            item.expanded = !all_open;
        }
    }

    /// Opens or closes the details of one item. Nothing happens for an item
    /// with no details or an index out of range.
    pub fn toggle_details(&mut self, index: usize) {
        if let Some(item) = self.items.get_mut(index)
            && item.has_fold()
        {
            item.expanded = !item.expanded;
        }
    }

    /// Dismisses an open group. Returns `true` when the group was open, so a
    /// press on a running or finished card changes nothing.
    pub fn dismiss(&mut self) -> bool {
        if self.state == GroupState::Open {
            self.state = GroupState::Dismissed;
            return true;
        }
        false
    }

    /// The ticked items with their index, and the group becomes `Running`.
    /// Returns `None` unless the group is `Open`, so a double press runs once,
    /// and `None` when no item is ticked, which has nothing to confirm: the
    /// card then stays open.
    pub fn begin(&mut self) -> Option<Vec<(usize, ItemAction)>> {
        if self.state != GroupState::Open || !self.items.iter().any(|i| i.ticked) {
            return None;
        }
        self.state = GroupState::Running;
        Some(
            self.items
                .iter()
                .enumerate()
                .filter(|(_, i)| i.ticked)
                .map(|(n, i)| (n, i.action.clone()))
                .collect(),
        )
    }

    /// What happened to each item, for the continuation turn after a
    /// confirmed group (`AskInput::prior_results`): the card label and the
    /// outcome. An item the user unticked did not run, whatever it showed
    /// before the confirm.
    pub fn results(&self) -> Vec<ActionResult> {
        self.items
            .iter()
            .map(|item| ActionResult {
                label: item.label.clone(),
                outcome: match &item.state {
                    _ if !item.ticked => ActionOutcome::NotRun,
                    ItemState::Done => ActionOutcome::Done,
                    ItemState::DoneAlready => ActionOutcome::DoneAlready,
                    ItemState::Failed(message) => ActionOutcome::Failed(message.clone()),
                    ItemState::Pending | ItemState::NotRun => ActionOutcome::NotRun,
                },
            })
            .collect()
    }

    /// Records the results, in order. The first failure marks every later
    /// ticked item `NotRun`. An unticked item is `NotRun` too, unless it
    /// failed before the confirm: it keeps that failure and its reason.
    /// Ignored unless the group is `Running`, so a repeat cannot overwrite the
    /// real results.
    pub fn finish(&mut self, results: Vec<(usize, Result<ItemDone, String>)>) {
        if self.state != GroupState::Running {
            return;
        }
        for item in &mut self.items {
            if item.ticked || !matches!(item.state, ItemState::Failed(_)) {
                item.state = ItemState::NotRun;
            }
        }
        let mut failed = false;
        for (index, result) in results {
            let Some(item) = self.items.get_mut(index) else {
                continue;
            };
            if failed {
                continue;
            }
            match result {
                Ok(done) => {
                    item.state = if done.already {
                        ItemState::DoneAlready
                    } else {
                        ItemState::Done
                    };
                    item.saved = done.saved;
                }
                Err(e) => {
                    item.state = ItemState::Failed(e);
                    failed = true;
                }
            }
        }
        self.state = GroupState::Finished;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create(path: &str) -> Proposal {
        Proposal::CreateNote {
            path: path.into(),
            text: "t".into(),
            zone: None,
            source: None,
            checked_for_duplicates: false,
        }
    }

    fn group(n: usize) -> ActionGroup {
        let p = (0..n).map(|i| create(&format!("n{i}"))).collect();
        ActionGroup::from_proposals(p, 0).unwrap()
    }

    fn regroup(pages: &[&str]) -> Proposal {
        Proposal::Regroup {
            folders: vec![RegroupFolderWire {
                folder: "/wiki/bees".into(),
                description: "Bee biology".into(),
                pages: pages.iter().map(|p| p.to_string()).collect(),
            }],
            parent: None,
        }
    }

    #[tokio::test]
    async fn a_regroup_item_reads_move_pages_into_folders() {
        let vault = crate::test_support::temp_vault("ask_actions").await;
        vault
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        for (name, text) in [
            ("/wiki/hive", "# Hive\n"),
            ("/wiki/queen", "# Queen\n"),
            ("/notes/diary", "see [[/wiki/hive]]\n"),
        ] {
            vault
                .create_note(&VaultPath::note_path_from(name), text)
                .await
                .unwrap();
        }
        let mut g =
            ActionGroup::from_proposals(vec![regroup(&["/wiki/hive.md", "/wiki/queen.md"])], 0)
                .unwrap();
        assert_eq!(
            g.items[0].label, "Regroup: move 2 pages into 1 folder.",
            "before a preview"
        );
        prepare_regroups(&mut g, &vault).await;
        assert_eq!(
            g.items[0].label,
            "Regroup: move 2 pages into 1 folder. 1 note outside the wiki changes."
        );
        assert_eq!(
            g.items[0].details,
            [
                "/wiki/hive to /wiki/bees",
                "/wiki/queen to /wiki/bees",
                "New group page /wiki/bees/bees: \"Bee biology\""
            ],
            "the moves, then the summary of the new group page"
        );
        assert!(!g.items[0].is_failed());
    }

    /// A vault with the default wiki: pages in `/wiki`, sources in
    /// `/wiki/sources`.
    async fn wiki_vault() -> std::sync::Arc<NoteVault> {
        let vault = crate::test_support::temp_vault("ask_zone").await;
        vault
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        vault
    }

    fn create_in(path: &str, zone: Option<&str>) -> Proposal {
        Proposal::CreateNote {
            path: path.into(),
            text: "t".into(),
            zone: zone.map(str::to_string),
            source: None,
            checked_for_duplicates: false,
        }
    }

    fn written_path(item: &ActionItem) -> VaultPath {
        match &item.action {
            ItemAction::Vault(
                VaultAction::CreateNote { path, .. } | VaultAction::AppendNote { path, .. },
            ) => path.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn item_names_the_zone_of_its_target() {
        let vault = wiki_vault().await;
        let mut g = ActionGroup::from_proposals(
            vec![
                create_in("/wiki/bees", None),
                create_in("/ideas/hives", None),
                create_in("/wiki/sources/raw", None),
                Proposal::RenameNote {
                    from: "/ideas/a".into(),
                    to: "/wiki/a".into(),
                },
                Proposal::AddLogEntry { text: "x".into() },
            ],
            0,
        )
        .unwrap();
        prepare_zones(&mut g, &vault).await;
        let zones: Vec<Option<Zone>> = g.items.iter().map(|i| i.zone).collect();
        assert_eq!(
            zones,
            [
                Some(Zone::Wiki),
                Some(Zone::General),
                Some(Zone::Sources),
                Some(Zone::Wiki),
                None
            ],
            "a rename names the zone of where it goes; a log entry has none"
        );
        assert!(g.items[0].row_text().ends_with("  in the wiki"));
        assert!(g.items[1].row_text().ends_with("  in your notes"));
        // A target in the sources folder can never run: it shows as refused.
        assert!(g.items[2].is_failed());
        assert!(!g.items[2].ticked);
        assert!(
            g.items[2].row_text().contains("in sources"),
            "{}",
            g.items[2].row_text()
        );
        assert_eq!(g.items[4].row_text(), "Add to the log: x");
    }

    #[tokio::test]
    async fn a_broken_wiki_declaration_leaves_every_item_without_a_zone() {
        let vault = wiki_vault().await;
        let file = vault
            .workspace_path()
            .clone()
            .into_path_buf()
            .join(".kimun/wiki.toml");
        std::fs::write(file, "not [valid").unwrap();
        let mut g = ActionGroup::from_proposals(
            vec![
                create_in("/wiki/bees", Some("general")),
                create_in("/ideas/x", None),
            ],
            0,
        )
        .unwrap();
        prepare_zones(&mut g, &vault).await;
        for item in &g.items {
            assert_eq!(item.zone, None, "never General on an error");
            assert!(item.switch.is_none());
            assert!(!item.row_text().contains(" in "), "{}", item.row_text());
        }
        assert_eq!(
            written_path(&g.items[0]),
            VaultPath::note_path_from("/wiki/bees")
        );
    }

    #[tokio::test]
    async fn without_a_wiki_every_item_is_in_your_notes_and_none_can_switch() {
        let vault = crate::test_support::temp_vault("ask_zone").await;
        let mut g =
            ActionGroup::from_proposals(vec![create_in("/wiki/bees", Some("wiki"))], 0).unwrap();
        prepare_zones(&mut g, &vault).await;
        assert_eq!(g.items[0].zone, Some(Zone::General));
        assert!(g.items[0].switch.is_none());
        assert_eq!(
            written_path(&g.items[0]),
            VaultPath::note_path_from("/wiki/bees"),
            "the hint does nothing without a wiki"
        );
    }

    #[tokio::test]
    async fn a_create_hint_for_the_wiki_moves_the_path_into_the_wiki_folder() {
        let vault = wiki_vault().await;
        let mut g = ActionGroup::from_proposals(
            vec![
                create_in("/ideas/bees", Some("wiki")),
                create_in("/ideas/wasps", Some("attic")),
                create_in("/wiki/ants", Some("wiki")),
                create_in("/wiki/moths", Some("general")),
            ],
            0,
        )
        .unwrap();
        prepare_zones(&mut g, &vault).await;
        let paths: Vec<VaultPath> = g.items.iter().map(written_path).collect();
        let inbox = vault.inbox_path().clone();
        assert_eq!(
            paths,
            [
                VaultPath::note_path_from("/wiki/bees"),
                VaultPath::note_path_from("/ideas/wasps"),
                VaultPath::note_path_from("/wiki/ants"),
                inbox.append(&VaultPath::note_path_from("moths")),
            ],
            "wiki moves in, an unknown hint is ignored, a path already there stays, general moves to the inbox"
        );
        assert_eq!(g.items[0].zone, Some(Zone::Wiki));
        assert_eq!(
            g.items[0].label,
            format!("Create {}: \"t\"", paths[0].to_bare_string())
        );
        assert_eq!(
            g.items[0].switch.as_ref().map(|s| s.path.clone()),
            Some(inbox.append(&VaultPath::note_path_from("bees"))),
            "the way back is the inbox, like any switch out of the wiki"
        );
        assert_eq!(g.items[3].zone, Some(Zone::General));
    }

    #[tokio::test]
    async fn switching_the_zone_of_a_create_rewrites_its_path() {
        let vault = wiki_vault().await;
        let mut g = ActionGroup::from_proposals(
            vec![
                create_in("/wiki/bees", None),
                Proposal::AppendNote {
                    path: "/ideas/hives".into(),
                    text: "t".into(),
                    zone: None,
                },
                Proposal::SetProperty {
                    path: "/wiki/bees".into(),
                    key: "k".into(),
                    value: "v".into(),
                },
            ],
            0,
        )
        .unwrap();
        prepare_zones(&mut g, &vault).await;
        let inbox_bees = vault
            .inbox_path()
            .append(&VaultPath::note_path_from("bees"));
        assert_eq!(g.items[0].switch_text(), Some("Move to your notes"));
        assert!(g.switch_zone(0));
        assert_eq!(written_path(&g.items[0]), inbox_bees);
        assert_eq!(g.items[0].zone, Some(Zone::General));
        assert_eq!(
            g.items[0].label,
            format!("Create {}: \"t\"", inbox_bees.to_bare_string())
        );
        assert_eq!(g.items[0].switch_text(), Some("Move to the wiki"));
        // And back.
        assert!(g.switch_zone(0));
        assert_eq!(
            written_path(&g.items[0]),
            VaultPath::note_path_from("/wiki/bees")
        );
        assert_eq!(g.items[0].zone, Some(Zone::Wiki));
        // An append switches the other way.
        assert!(g.switch_zone(1));
        assert_eq!(
            written_path(&g.items[1]),
            VaultPath::note_path_from("/wiki/hives")
        );
        // Only a create or an append can switch.
        assert!(g.items[2].switch.is_none());
        assert!(!g.switch_zone(2));
        // Not once the group left the open state.
        g.begin().unwrap();
        assert!(!g.switch_zone(0));
    }

    fn append_to(path: &str, text: &str, zone: Option<&str>) -> Proposal {
        Proposal::AppendNote {
            path: path.into(),
            text: text.into(),
            zone: zone.map(str::to_string),
        }
    }

    #[tokio::test]
    async fn switching_a_create_takes_its_append_along_and_the_run_makes_one_note() {
        let vault = wiki_vault().await;
        let proposals = || {
            vec![
                Proposal::CreateNote {
                    path: "/wiki/x".into(),
                    text: "first".into(),
                    zone: None,
                    source: None,
                    checked_for_duplicates: false,
                },
                append_to("/wiki/x", "second", None),
            ]
        };
        let inbox_x = vault.inbox_path().append(&VaultPath::note_path_from("x"));
        // `w` moves the note once, not there and back.
        let mut g = ActionGroup::from_proposals(proposals(), 0).unwrap();
        prepare_zones(&mut g, &vault).await;
        g.switch_all();
        assert_eq!(written_path(&g.items[0]), inbox_x);
        assert_eq!(written_path(&g.items[1]), inbox_x);
        // The Switch control on the create alone moves both.
        let mut g = ActionGroup::from_proposals(proposals(), 0).unwrap();
        prepare_zones(&mut g, &vault).await;
        assert!(g.switch_zone(0));
        for item in &g.items {
            assert_eq!(written_path(item), inbox_x);
            assert_eq!(item.zone, Some(Zone::General));
            assert_eq!(item.switch_text(), Some("Move to the wiki"));
        }
        assert!(g.items[1].label.contains(&inbox_x.to_bare_string()));
        let items = g.begin().unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        crate::ask::jobs::run_actions(vault.clone(), 1, items, g.generated_by.clone(), tx).await;
        let Some(crate::logic::message::AppMessage::Ask(
            crate::logic::message::AskData::ActionsDone { results, .. },
        )) = rx.recv().await
        else {
            panic!("expected ActionsDone");
        };
        assert!(results.iter().all(|(_, r)| r.is_ok()), "{results:?}");
        let text = vault.get_note_text(&inbox_x).await.unwrap();
        assert!(text.contains("first") && text.contains("second"), "{text}");
        assert!(
            vault
                .get_note_text(&VaultPath::note_path_from("/wiki/x"))
                .await
                .is_err(),
            "no second note in the wiki"
        );
    }

    #[tokio::test]
    async fn a_wiki_hint_on_a_create_takes_every_item_on_that_note_along() {
        let vault = wiki_vault().await;
        let mut g = ActionGroup::from_proposals(
            vec![
                create_in("/ideas/x", Some("wiki")),
                Proposal::AddToList {
                    path: "/ideas/x".into(),
                    key: "tags".into(),
                    item: "bees".into(),
                },
                Proposal::RenameNote {
                    from: "/ideas/old".into(),
                    to: "/ideas/x".into(),
                },
                create_in("/ideas/other", None),
            ],
            0,
        )
        .unwrap();
        prepare_zones(&mut g, &vault).await;
        let wiki_x = VaultPath::note_path_from("/wiki/x");
        assert_eq!(written_path(&g.items[0]), wiki_x);
        let ItemAction::Vault(VaultAction::AddToList { path, .. }) = &g.items[1].action else {
            panic!()
        };
        assert_eq!(path, &wiki_x);
        let ItemAction::Vault(VaultAction::RenameNote { from, to }) = &g.items[2].action else {
            panic!()
        };
        assert_eq!(
            (from, to),
            (&VaultPath::note_path_from("/ideas/old"), &wiki_x),
            "a rename into the note moves its destination"
        );
        for item in &g.items[..3] {
            assert_eq!(item.zone, Some(Zone::Wiki), "{}", item.label);
        }
        assert!(
            g.items[1].switch.is_none(),
            "only a create or an append can switch"
        );
        assert!(g.items[1].label.ends_with(&wiki_x.to_bare_string()));
        assert_eq!(
            written_path(&g.items[3]),
            VaultPath::note_path_from("/ideas/other"),
            "another note stays"
        );
    }

    #[tokio::test]
    async fn a_hint_never_moves_an_append_on_its_own() {
        let vault = wiki_vault().await;
        let mut g =
            ActionGroup::from_proposals(vec![append_to("/ideas/journal", "more", Some("wiki"))], 0)
                .unwrap();
        prepare_zones(&mut g, &vault).await;
        assert_eq!(
            written_path(&g.items[0]),
            VaultPath::note_path_from("/ideas/journal")
        );
        assert_eq!(g.items[0].zone, Some(Zone::General));
        assert_eq!(
            g.items[0].switch_text(),
            Some("Move to the wiki"),
            "the user can still move it"
        );
    }

    #[tokio::test]
    async fn switch_hint_names_the_way_every_switchable_item_goes() {
        let vault = wiki_vault().await;
        let mut g = ActionGroup::from_proposals(
            vec![create_in("/wiki/a", None), create_in("/wiki/b", None)],
            0,
        )
        .unwrap();
        assert_eq!(g.switch_hint(), None, "nothing to switch before the zones");
        prepare_zones(&mut g, &vault).await;
        assert_eq!(g.switch_hint(), Some("Move to your notes"));
        g.switch_zone(0);
        assert_eq!(g.switch_hint(), Some("Swap wiki and notes"));
        g.switch_all();
        assert_eq!(
            written_path(&g.items[0]),
            VaultPath::note_path_from("/wiki/a")
        );
        assert_eq!(
            written_path(&g.items[1]),
            vault.inbox_path().append(&VaultPath::note_path_from("b"))
        );
    }

    #[tokio::test]
    async fn a_failed_preview_marks_the_item_failed() {
        let vault = crate::test_support::temp_vault("ask_actions").await;
        let mut g = ActionGroup::from_proposals(vec![regroup(&["wiki/none.md"])], 0).unwrap();
        prepare_regroups(&mut g, &vault).await;
        assert!(g.items[0].is_failed());
        assert!(!g.items[0].ticked, "a failed preview is not ticked");
    }

    #[test]
    fn the_regroup_label_follows_singular_and_plural() {
        let p = |pages, folders, outside_notes| kimun_core::RegroupPreview {
            pages,
            folders,
            outside_notes,
            lines: vec![],
        };
        assert_eq!(
            regroup_label(&p(1, 2, 0)),
            "Regroup: move 1 page into 2 folders. 0 notes outside the wiki change."
        );
        assert_eq!(
            regroup_label(&p(3, 1, 2)),
            "Regroup: move 3 pages into 1 folder. 2 notes outside the wiki change."
        );
    }

    #[test]
    fn toggle_all_details_opens_every_list_then_closes_them() {
        let mut g = group(3);
        assert!(!g.has_details());
        g.toggle_all_details();
        assert!(
            g.items.iter().all(|i| !i.expanded),
            "no list, nothing opens"
        );
        g.items[0].details = vec!["a to b".into()];
        g.items[2].details = vec!["c to d".into()];
        assert!(g.has_details());
        g.toggle_details(0);
        g.toggle_all_details();
        assert_eq!(
            g.items.iter().map(|i| i.expanded).collect::<Vec<_>>(),
            [true, false, true],
            "one open, so all open"
        );
        g.toggle_all_details();
        assert!(
            g.items.iter().all(|i| !i.expanded),
            "all open, so all close"
        );
    }

    #[test]
    fn toggle_details_opens_and_closes_one_item() {
        let mut g = group(2);
        g.items[0].details = vec!["a to b".into()];
        g.toggle_details(0);
        assert!(g.items[0].expanded);
        g.toggle_details(0);
        assert!(!g.items[0].expanded);
        g.toggle_details(1);
        assert!(!g.items[1].expanded, "no details, nothing to open");
        g.toggle_details(9);
    }

    #[test]
    fn a_regroup_with_a_bad_path_is_dropped_and_counted() {
        let bad_page = regroup(&["wiki/bad?.md"]);
        let empty = Proposal::Regroup {
            folders: vec![],
            parent: None,
        };
        let bad_parent = Proposal::Regroup {
            folders: vec![RegroupFolderWire {
                folder: "wiki/bees".into(),
                description: "s".into(),
                pages: vec!["wiki/a.md".into()],
            }],
            parent: Some(RegroupParentWire {
                group_page: "wiki/bad?.md".into(),
                description: "s".into(),
            }),
        };
        let g =
            ActionGroup::from_proposals(vec![bad_page, empty, bad_parent, create("n")], 0).unwrap();
        assert_eq!(g.items.len(), 1);
        assert_eq!(g.dropped, 3);
    }

    #[test]
    fn from_proposals_drops_an_unparsable_path_and_counts_it() {
        let g =
            ActionGroup::from_proposals(vec![create("notes/idea"), create("bad?name")], 2).unwrap();
        assert_eq!(g.items.len(), 1);
        assert_eq!(g.dropped, 3);
        assert!(g.items[0].label.starts_with("Create "));
        assert!(g.items[0].ticked);
    }

    #[test]
    fn card_row_helpers_follow_the_group_and_item_state() {
        let mut g = group(10);
        assert!(g.is_open() && !g.is_running() && !g.only_dismiss());
        assert_eq!(g.key_hint(0), Some(1));
        assert_eq!(g.key_hint(8), Some(9));
        assert_eq!(g.key_hint(9), None, "only rows 1-9 have a key");
        let label = g.items[0].label.clone();
        assert_eq!(g.items[0].row_text(), label, "pending: no state word");
        assert!(!g.items[0].is_failed());
        g.items[0].state = ItemState::Done;
        assert_eq!(g.items[0].row_text(), format!("{label}  done"));
        g.items[1].state = ItemState::Failed("boom".into());
        assert!(g.items[1].is_failed());
        assert!(g.items[1].row_text().ends_with("  failed: boom"));
        g.state = GroupState::Running;
        assert!(g.is_running() && !g.is_open());
        assert_eq!(g.key_hint(0), None, "no key once it is not open");
        g.state = GroupState::Finished;
        assert!(!g.is_open() && !g.is_running() && !g.only_dismiss());
        let mut empty = ActionGroup::from_proposals(vec![], 1).unwrap();
        assert!(empty.only_dismiss());
        empty.state = GroupState::Dismissed;
        assert!(!empty.only_dismiss());
    }

    fn only(p: Proposal) -> VaultAction {
        ActionGroup::from_proposals(vec![p], 0)
            .unwrap()
            .items
            .remove(0)
            .action
            .into_vault()
    }

    fn note(s: &str) -> VaultPath {
        VaultPath::note_path_from(s)
    }

    #[test]
    fn an_extensionless_path_becomes_a_note_path() {
        let VaultAction::CreateNote { path, .. } = only(create("projects/todo")) else {
            panic!()
        };
        assert!(path.ensure_note().is_ok());
        assert_eq!(path, note("projects/todo"));
        let VaultAction::AppendNote { path, .. } = only(Proposal::AppendNote {
            path: "projects/todo".into(),
            text: "t".into(),
            zone: None,
        }) else {
            panic!()
        };
        assert!(path.ensure_note().is_ok());
        let VaultAction::RenameNote { from, to } = only(Proposal::RenameNote {
            from: "a/x".into(),
            to: "b/y".into(),
        }) else {
            panic!()
        };
        assert!(from.ensure_note().is_ok() && to.ensure_note().is_ok());
        assert_eq!((from, to), (note("a/x"), note("b/y")));
    }

    #[test]
    fn a_path_with_the_extension_stays_unchanged() {
        let with_ext = note("projects/todo").to_string();
        let VaultAction::CreateNote { path, .. } = only(create(&with_ext)) else {
            panic!()
        };
        assert_eq!(path.to_string(), with_ext);
        assert_eq!(path, note("projects/todo"));
    }

    #[test]
    fn an_unusable_raw_path_is_dropped_and_counted() {
        for bad in ["", "  ", "/", "//a", "bad?name", "a/../b"] {
            let g = ActionGroup::from_proposals(vec![create(bad), create("ok")], 0).unwrap();
            assert_eq!(g.items.len(), 1, "{bad:?}");
            assert_eq!(g.dropped, 1, "{bad:?}");
        }
        let rename = Proposal::RenameNote {
            from: "a".into(),
            to: "b?".into(),
        };
        let g = ActionGroup::from_proposals(vec![rename], 0).unwrap();
        assert!(g.items.is_empty());
        assert_eq!(g.dropped, 1);
    }

    #[test]
    fn from_proposals_returns_none_for_an_empty_list() {
        assert!(ActionGroup::from_proposals(vec![], 0).is_none());
        assert!(ActionGroup::from_proposals(vec![create("bad?name")], 0).is_some());
        let g = ActionGroup::from_proposals(vec![], 4).unwrap();
        assert!(g.items.is_empty());
        assert_eq!(g.dropped, 4);
    }

    fn label_of(p: Proposal) -> String {
        ActionGroup::from_proposals(vec![p], 0)
            .unwrap()
            .items
            .remove(0)
            .label
    }

    fn bare(s: &str) -> String {
        note(s).to_bare_string()
    }

    #[test]
    fn a_create_label_shows_a_short_text_whole() {
        let l = label_of(Proposal::CreateNote {
            path: "notes/idea".into(),
            text: "Buy milk".into(),
            zone: None,
            source: None,
            checked_for_duplicates: false,
        });
        assert_eq!(l, format!("Create {}: \"Buy milk\"", bare("notes/idea")));
    }

    #[test]
    fn an_append_label_cuts_a_long_text_and_counts_its_characters() {
        let text = "word ".repeat(48);
        let l = label_of(Proposal::AppendNote {
            path: "log".into(),
            text: text.clone(),
            zone: None,
        });
        let head = format!("Append to {}: \"", bare("log"));
        assert!(l.starts_with(&head), "{l}");
        assert!(l.ends_with("\" (240 characters)"), "{l}");
        let shown = &l[head.len()..l.len() - "\" (240 characters)".len()];
        assert!(shown.ends_with('…'), "{l}");
        assert!(
            unicode_width::UnicodeWidthStr::width(shown) <= PREVIEW_CELLS,
            "{l}"
        );
    }

    #[test]
    fn a_text_with_a_line_break_shows_only_its_first_line() {
        let l = label_of(Proposal::CreateNote {
            path: "n".into(),
            text: "\nFirst line\nSecond line".into(),
            zone: None,
            source: None,
            checked_for_duplicates: false,
        });
        assert!(!l.contains('\n'), "{l}");
        assert_eq!(
            l,
            format!("Create {}: \"First line\" (23 characters)", bare("n"))
        );
    }

    #[test]
    fn a_unicode_text_is_cut_on_a_character_boundary() {
        let text = "日本語のテキスト".repeat(10);
        let l = label_of(Proposal::AppendNote {
            path: "n".into(),
            text,
            zone: None,
        });
        assert!(l.ends_with("\" (80 characters)"), "{l}");
        assert!(l.contains('…'), "{l}");
    }

    #[test]
    fn a_property_label_shows_the_key_and_the_value() {
        let l = label_of(Proposal::SetProperty {
            path: "n".into(),
            key: "status".into(),
            value: "draft".into(),
        });
        assert_eq!(l, format!("Set status = draft on {}", bare("n")));
        let l = label_of(Proposal::RemoveProperty {
            path: "n".into(),
            key: "status".into(),
        });
        assert_eq!(l, format!("Remove status from {}", bare("n")));
    }

    #[test]
    fn the_add_to_list_label_names_the_item_the_key_and_the_page() {
        let l = label_of(Proposal::AddToList {
            path: "n".into(),
            key: "sources".into(),
            item: "[[a]]\nb".into(),
        });
        assert_eq!(l, format!("Add \"[[a]]\" to sources on {}", bare("n")));
    }

    #[test]
    fn convert_add_to_list_uses_a_note_path_and_drops_a_bad_path() {
        let VaultAction::AddToList { path, key, item } = only(Proposal::AddToList {
            path: "wiki/bees".into(),
            key: "sources".into(),
            item: "[[a]]".into(),
        }) else {
            panic!()
        };
        assert_eq!(path, note("wiki/bees"));
        assert_eq!((key.as_str(), item.as_str()), ("sources", "[[a]]"));
        let g = ActionGroup::from_proposals(
            vec![Proposal::AddToList {
                path: "bad?name".into(),
                key: "k".into(),
                item: "i".into(),
            }],
            0,
        )
        .unwrap();
        assert!(g.items.is_empty());
        assert_eq!(g.dropped, 1);
    }

    #[test]
    fn a_rename_label_names_both_notes() {
        let l = label_of(Proposal::RenameNote {
            from: "a".into(),
            to: "b/c".into(),
        });
        assert_eq!(l, format!("Rename {} to {}", bare("a"), bare("b/c")));
    }

    #[test]
    fn toggle_flips_one_item_and_ignores_an_index_out_of_range() {
        let mut g = group(2);
        g.toggle(1);
        assert!(g.items[0].ticked);
        assert!(!g.items[1].ticked);
        g.toggle(9);
        assert!(g.items[0].ticked);
    }

    #[test]
    fn toggle_ignores_an_item_that_failed_at_preview() {
        let mut g = group(2);
        g.items[1].state = ItemState::Failed("refused".into());
        g.items[1].ticked = false;
        g.toggle(1);
        assert!(!g.items[1].ticked, "a failed item cannot be ticked again");
    }

    #[test]
    fn finish_keeps_the_reason_of_an_item_that_failed_at_preview() {
        let mut g = group(2);
        g.items[1].state = ItemState::Failed("refused".into());
        g.items[1].ticked = false;
        g.begin().unwrap();
        g.finish(vec![(0, Ok(ItemDone::default()))]);
        assert_eq!(g.items[0].state, ItemState::Done);
        assert_eq!(g.items[1].state, ItemState::Failed("refused".into()));
    }

    #[test]
    fn begin_returns_ticked_items_once() {
        let mut g = group(3);
        g.toggle(1);
        let run = g.begin().unwrap();
        assert_eq!(run.iter().map(|(i, _)| *i).collect::<Vec<_>>(), vec![0, 2]);
        assert_eq!(g.state, GroupState::Running);
        assert!(g.begin().is_none());
    }

    const HASH: &str = "0123456789abcdef";

    #[test]
    fn a_delete_starts_unticked_and_begin_skips_it_until_it_is_ticked() {
        let delete = Proposal::DeleteNote {
            path: "old".into(),
            expected_hash: HASH.into(),
        };
        let mut g = ActionGroup::from_proposals(vec![create("a"), delete.clone()], 0).unwrap();
        assert!(g.items[0].ticked);
        assert!(!g.items[1].ticked, "a delete needs its own tick");
        assert_eq!(g.items[1].label, "Delete old");
        assert_eq!(g.delete_hint(), Some(DELETE_TICK_HINT));
        let run = g.clone().begin().unwrap();
        assert_eq!(run.len(), 1, "the unticked delete is skipped");
        assert_eq!(run[0].0, 0);

        g.toggle(1);
        assert_eq!(g.delete_hint(), None);
        let run = g.begin().unwrap();
        assert_eq!(run.len(), 2);
        assert!(is_delete(&run[1].1));

        // A group of one unticked delete has nothing to confirm yet.
        let mut alone = ActionGroup::from_proposals(vec![delete], 0).unwrap();
        assert!(alone.begin().is_none());
        assert!(alone.is_open());
    }

    #[test]
    fn overwrite_and_journal_items_read_in_plain_words() {
        let g = ActionGroup::from_proposals(
            vec![
                Proposal::OverwriteNote {
                    path: "n".into(),
                    text: "New text".into(),
                    expected_hash: HASH.into(),
                },
                Proposal::JournalAppend {
                    date: None,
                    text: "Met Ana".into(),
                },
                Proposal::JournalAppend {
                    date: Some("2026-12-01".into()),
                    text: "Ran".into(),
                },
                // Empty texts are no change to confirm.
                Proposal::OverwriteNote {
                    path: "n".into(),
                    text: " ".into(),
                    expected_hash: HASH.into(),
                },
                Proposal::JournalAppend {
                    date: None,
                    text: String::new(),
                },
            ],
            0,
        )
        .unwrap();
        let labels: Vec<&str> = g.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Replace all of n with: \"New text\"",
                "Add to today's journal: \"Met Ana\"",
                "Add to the journal of 2026-12-01: \"Ran\"",
            ]
        );
        assert!(g.items.iter().all(|i| i.ticked));
        assert_eq!(g.dropped, 2);
        assert_eq!(g.delete_hint(), None);
    }

    #[test]
    fn begin_returns_none_for_a_group_with_no_item() {
        let mut g = ActionGroup::from_proposals(vec![], 3).unwrap();
        assert!(g.begin().is_none());
        assert_eq!(g.state, GroupState::Open);
    }

    #[test]
    fn begin_returns_none_when_nothing_is_ticked() {
        let mut g = group(2);
        g.toggle(0);
        g.toggle(1);
        assert!(g.begin().is_none());
        assert_eq!(g.state, GroupState::Open, "the card stays open");
    }

    #[test]
    fn dismiss_says_whether_it_closed_the_group() {
        let mut g = group(1);
        g.begin().unwrap();
        assert!(!g.dismiss(), "a running group is not dismissed");
        assert_eq!(g.state, GroupState::Running);
        let mut g = group(1);
        assert!(g.dismiss());
        assert!(!g.dismiss());
    }

    #[test]
    fn begin_returns_none_after_dismiss() {
        let mut g = group(1);
        g.dismiss();
        assert_eq!(g.state, GroupState::Dismissed);
        assert!(g.begin().is_none());
    }

    #[test]
    fn finish_marks_done_failed_and_not_run_in_order() {
        let mut g = group(4);
        g.toggle(3);
        let run = g.begin().unwrap();
        assert_eq!(run.len(), 3);
        g.finish(vec![
            (0, Ok(ItemDone::default())),
            (1, Err("boom".into())),
            (2, Ok(ItemDone::default())),
        ]);
        assert_eq!(g.items[0].state, ItemState::Done);
        assert_eq!(g.items[1].state, ItemState::Failed("boom".into()));
        assert_eq!(g.items[2].state, ItemState::NotRun);
        assert_eq!(g.items[3].state, ItemState::NotRun);
        assert_eq!(g.state, GroupState::Finished);
    }

    fn revise(path: &str, old: &str, new: &str) -> Proposal {
        Proposal::ReviseNote {
            path: path.into(),
            old: old.into(),
            new: new.into(),
        }
    }

    #[test]
    fn convert_revise_note_uses_a_note_path_and_drops_an_empty_old() {
        let VaultAction::ReviseNote { path, old, new } = only(revise("wiki/bees", "a", "b")) else {
            panic!()
        };
        assert_eq!(path, note("wiki/bees"));
        assert_eq!((old.as_str(), new.as_str()), ("a", "b"));
        assert!(
            ActionGroup::from_proposals(vec![revise("bad?name", "a", "b")], 0)
                .is_some_and(|g| g.items.is_empty() && g.dropped == 1)
        );
        let g = ActionGroup::from_proposals(vec![revise("wiki/bees", "", "b")], 0).unwrap();
        assert!(g.items.is_empty());
        assert_eq!(g.dropped, 1);
        assert_eq!(only(Proposal::StampSources), VaultAction::StampSources);
    }

    #[test]
    fn label_of_a_revise_shows_both_texts_cut_on_one_line() {
        let l = label_of(revise("wiki/bees", "Bees sting.", "Bees pollinate."));
        assert_eq!(
            l,
            format!(
                "Revise {}: \"Bees sting.\" becomes \"Bees pollinate.\"",
                bare("wiki/bees")
            )
        );
        let long = "word ".repeat(40);
        let l = label_of(revise("wiki/bees", &long, "x"));
        let old_shown = l
            .split("\" becomes \"")
            .next()
            .unwrap()
            .rsplit(": \"")
            .next()
            .unwrap();
        assert!(old_shown.ends_with('…'), "{l}");
        assert_eq!(old_shown.chars().count(), 60, "{l}");
    }

    #[test]
    fn label_of_a_revise_with_a_newline_stays_on_one_line() {
        let l = label_of(revise("wiki/bees", "one\ntwo", "three\nfour"));
        assert!(!l.contains('\n'), "{l}");
        assert!(l.ends_with("\"one two\" becomes \"three four\""), "{l}");
    }

    /// The `old` and `new` previews of a revise label, as shown.
    fn revise_shown(old: &str, new: &str) -> (String, String) {
        let l = label_of(revise("wiki/bees", old, new));
        let rest = l.split_once(": \"").unwrap().1;
        let (o, n) = rest.split_once("\" becomes \"").unwrap();
        (o.to_string(), n.strip_suffix('"').unwrap().to_string())
    }

    const LONG_PREFIX: &str = "Bees are flying insects closely related to wasps and ants, \
         known for their role in pollination and for producing honey.";

    #[test]
    fn a_revise_after_cell_60_shows_the_changed_words_in_both_previews() {
        let old = format!("{LONG_PREFIX} They sting.");
        let new = format!("{LONG_PREFIX} They rarely sting.");
        let (o, n) = revise_shown(&old, &new);
        assert_ne!(o, n);
        assert!(o.starts_with('…') && o.contains("They sting."), "{o}");
        assert!(
            n.starts_with('…') && n.contains("They rarely sting."),
            "{n}"
        );
    }

    #[test]
    fn a_revise_at_the_start_shows_the_change_with_the_end_cut() {
        let old = format!("Wasps: {LONG_PREFIX}");
        let new = format!("Honeybees: {LONG_PREFIX}");
        let (o, n) = revise_shown(&old, &new);
        assert!(o.starts_with("Wasps: Bees") && o.ends_with('…'), "{o}");
        assert!(n.starts_with("Honeybees: Bees") && n.ends_with('…'), "{n}");
    }

    #[test]
    fn a_revise_that_deletes_shows_the_deleted_words() {
        let (o, n) = revise_shown("an old claim", "");
        assert_eq!((o.as_str(), n.as_str()), ("an old claim", ""));
        let old = format!("{LONG_PREFIX} Delete this sentence.");
        let (o, n) = revise_shown(&old, LONG_PREFIX);
        assert!(o.contains("Delete this sentence."), "{o}");
        assert!(!n.contains("Delete"), "{n}");
    }

    #[test]
    fn a_revise_of_unicode_text_cuts_on_character_boundaries() {
        let base = "蜜蜂は花粉を運ぶ昆虫であり、蜂蜜を作ることでも知られている。".repeat(2);
        let old = format!("{base}古い文。");
        let new = format!("{base}新しい文。");
        let (o, n) = revise_shown(&old, &new);
        assert!(o.contains("古い文。"), "{o}");
        assert!(n.contains("新しい文。"), "{n}");
        assert!(
            unicode_width::UnicodeWidthStr::width(o.as_str()) <= 60,
            "{o}"
        );
    }

    #[test]
    fn a_revise_with_identical_texts_shows_the_plain_cut_of_both() {
        let text = format!("{LONG_PREFIX}\nmore");
        let (o, n) = revise_shown(&text, &text);
        assert_eq!(o, n);
        assert!(o.starts_with("Bees are flying") && o.ends_with('…'), "{o}");
        assert!(!o.contains('\n'));
    }

    fn agent_group(p: Proposal) -> Option<ActionGroup> {
        ActionGroup::from_agent_proposals(vec![p], 0, "kimun/test-model".into())
    }

    #[test]
    fn cite_source_becomes_a_vault_action_with_a_label() {
        let g = agent_group(Proposal::CiteSource {
            path: "wiki/memory".into(),
            source: "wiki/sources/wozniak.md".into(),
        })
        .unwrap();
        assert_eq!(g.generated_by, "kimun/test-model");
        assert_eq!(
            g.items[0].action.clone().into_vault(),
            VaultAction::CiteSource {
                page: note("wiki/memory"),
                source: note("wiki/sources/wozniak"),
            }
        );
        assert_eq!(
            g.items[0].label,
            format!(
                "Cite {} on {}",
                bare("wiki/sources/wozniak"),
                bare("wiki/memory")
            )
        );
        for (path, source) in [("bad?", "wiki/sources/a"), ("wiki/a", "")] {
            let g = agent_group(Proposal::CiteSource {
                path: path.into(),
                source: source.into(),
            })
            .unwrap();
            assert!(g.items.is_empty(), "{path} {source}");
            assert_eq!(g.dropped, 1);
        }
    }

    #[test]
    fn add_log_entry_becomes_a_vault_action_with_a_label() {
        let g = agent_group(Proposal::AddLogEntry {
            text: "Ingested wozniak.\nMore".into(),
        })
        .unwrap();
        assert_eq!(
            g.items[0].action.clone().into_vault(),
            VaultAction::AddLogEntry {
                text: "Ingested wozniak.\nMore".into()
            }
        );
        assert_eq!(g.items[0].label, "Add to the log: Ingested wozniak.");
        let g = agent_group(Proposal::AddLogEntry { text: "  ".into() }).unwrap();
        assert!(g.items.is_empty(), "an empty entry is no change");
        assert_eq!(g.dropped, 1);
    }

    #[test]
    fn an_agent_group_runs_as_its_model_and_a_client_group_as_kimun() {
        assert_eq!(group(1).generated_by, "kimun/test-model");
        let g = ActionGroup::client(
            ClientStep::ClipSource {
                url: "https://a.example".into(),
            },
            "Save".into(),
        );
        assert_eq!(g.generated_by, "kimun");
    }

    #[test]
    fn label_of_stamp_sources() {
        assert_eq!(
            label_of(Proposal::StampSources),
            "Stamp the sources that have no hash"
        );
    }

    #[test]
    fn finish_is_ignored_unless_the_group_is_running() {
        let mut g = group(1);
        g.finish(vec![(0, Ok(ItemDone::default()))]);
        assert_eq!(g.state, GroupState::Open);
        assert_eq!(g.items[0].state, ItemState::Pending);
        g.begin();
        g.finish(vec![(0, Err("boom".into()))]);
        g.finish(vec![(0, Ok(ItemDone::default()))]);
        assert_eq!(g.items[0].state, ItemState::Failed("boom".into()));
    }

    #[test]
    fn a_client_group_has_one_ticked_item() {
        let step = ClientStep::ClipSource {
            url: "https://a.example/x".into(),
        };
        let mut g = ActionGroup::client(step.clone(), "Save it".into());
        assert_eq!(g.items.len(), 1);
        assert_eq!(g.dropped, 0);
        assert_eq!(g.state, GroupState::Open);
        assert!(g.items[0].ticked);
        assert_eq!(g.items[0].state, ItemState::Pending);
        assert_eq!(g.items[0].label, "Save it");
        let run = g.begin().unwrap();
        assert_eq!(run, vec![(0, ItemAction::Client(step))]);
    }

    #[test]
    fn finish_keeps_the_saved_path() {
        let mut g =
            ActionGroup::client(ClientStep::CopyToSources { from: note("a") }, "Copy".into());
        g.begin();
        let done = ItemDone {
            saved: Some(note("sources/a")),
            already: true,
            ..Default::default()
        };
        g.finish(vec![(0, Ok(done))]);
        assert_eq!(g.items[0].state, ItemState::DoneAlready);
        assert_eq!(g.items[0].saved, Some(note("sources/a")));
    }

    /// One proposal of `kind` on the notes of
    /// [`every_kind_has_a_tool_spec_a_card_label_and_a_diff`].
    fn proposal_of_kind(kind: &str) -> Proposal {
        let s = |v: &str| v.to_string();
        match kind {
            "create_note" => create("/notes/new"),
            "append_note" => Proposal::AppendNote {
                path: s("/notes/a"),
                text: s("More."),
                zone: None,
            },
            "rename_note" => Proposal::RenameNote {
                from: s("/notes/a"),
                to: s("/notes/b"),
            },
            "set_property" => Proposal::SetProperty {
                path: s("/notes/a"),
                key: s("k"),
                value: s("v"),
            },
            "remove_property" => Proposal::RemoveProperty {
                path: s("/notes/a"),
                key: s("k"),
            },
            "revise_note" => Proposal::ReviseNote {
                path: s("/notes/a"),
                old: s("Alpha."),
                new: s("Beta."),
            },
            "stamp_sources" => Proposal::StampSources,
            "add_to_list" => Proposal::AddToList {
                path: s("/notes/a"),
                key: s("k"),
                item: s("i"),
            },
            "regroup" => regroup(&["/wiki/hive.md"]),
            "cite_source" => Proposal::CiteSource {
                path: s("/wiki/hive"),
                source: s("/wiki/sources/s"),
            },
            "add_log_entry" => Proposal::AddLogEntry { text: s("Did it.") },
            "overwrite_note" => Proposal::OverwriteNote {
                path: s("/notes/a"),
                text: s("# A\n\nAll new.\n"),
                expected_hash: s("0123456789abcdef"),
            },
            "delete_note" => Proposal::DeleteNote {
                path: s("/notes/a"),
                expected_hash: s("0123456789abcdef"),
            },
            "journal_append" => Proposal::JournalAppend {
                date: None,
                text: s("Met Ana."),
            },
            "ingest_note" => Proposal::IngestNote {
                path: s("/notes/a"),
            },
            other => panic!("no proposal for {other}: add one"),
        }
    }

    /// Every kind the model may propose has its words in the tool, and
    /// becomes a card item with a label and an answer from the diff table.
    /// An ingest becomes no vault item: its card is the client step of an
    /// ingest run.
    #[tokio::test]
    async fn every_kind_has_a_tool_spec_a_card_label_and_a_diff() {
        let vault = wiki_vault().await;
        vault
            .create_note(&note("/notes/a"), "# A\n\nAlpha.\n")
            .await
            .unwrap();
        let specs = crate::agent::tools::tool_specs(true, false, true, true);
        let propose = specs
            .iter()
            .find(|s| s.name == crate::agent::tools::PROPOSE_TOOL)
            .unwrap();
        let offered = &propose.schema["properties"]["kind"]["enum"];
        for kind in Proposal::KINDS {
            assert!(
                offered.as_array().unwrap().iter().any(|k| k == kind),
                "{kind} not offered"
            );
            assert!(propose.description.contains(kind), "{kind} not described");
            let proposal = proposal_of_kind(kind);
            assert_eq!(proposal.kind(), kind);
            if kind == "ingest_note" {
                assert!(ingest_note_path(&proposal).is_some());
                let g = ActionGroup::from_proposals(vec![proposal], 0).unwrap();
                assert!(g.items.is_empty());
                continue;
            }
            let mut g = ActionGroup::from_proposals(vec![proposal], 0).unwrap();
            assert_eq!(g.items.len(), 1, "{kind}");
            assert!(!g.items[0].label.is_empty(), "{kind}");
            super::super::diff::prepare_diffs(&mut g, &vault).await;
            let ItemAction::Vault(action) = &g.items[0].action else {
                panic!("{kind} is a vault action")
            };
            let shows_diff = match action {
                VaultAction::CreateNote { .. }
                | VaultAction::AppendNote { .. }
                | VaultAction::RenameNote { .. }
                | VaultAction::SetProperty { .. }
                | VaultAction::RemoveProperty { .. }
                | VaultAction::ReviseNote { .. }
                | VaultAction::AddToList { .. }
                | VaultAction::OverwriteNote { .. }
                | VaultAction::DeleteNote { .. }
                | VaultAction::JournalAppend { .. } => true,
                VaultAction::StampSources
                | VaultAction::Regroup(_)
                | VaultAction::CiteSource { .. }
                | VaultAction::AddLogEntry { .. } => false,
            };
            assert_eq!(g.items[0].diff.is_some(), shows_diff, "{kind}");
        }
    }
}
