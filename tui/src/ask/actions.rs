//! The note actions an answer proposes, and the user's choice over them. Pure
//! state with no drawing code, so a GUI can share it. The group is built from
//! the proposals of the server or the in-app agent, the user ticks items, and
//! [`ActionGroup::begin`] hands the ticked ones to a job that applies them
//! through core, as the actor that [`ActionGroup::generated_by`] names.

use kimun_core::nfs::VaultPath;
use kimun_core::{NoteVault, RegroupFolder, RegroupParent, RegroupPlan, VaultAction};

use crate::logic::sort::truncate_cells;
use crate::server_client::ProposedAction;
use crate::server_client::dto::{RegroupFolderWire, RegroupParentWire};
use crate::util::text::plural;

/// The actor of the actions the Kimün server proposes.
pub const SERVER_ACTOR: &str = "kimun/server";

/// The actor of a group of client steps. A client step runs no vault action,
/// so nothing stamps it.
pub const APP_ACTOR: &str = "kimun";

/// The actor of the actions the in-app agent proposes with `model`.
pub fn agent_actor(model: &str) -> String {
    format!("kimun/{model}")
}

/// A proposal as the cards read it: the server's wire form, or a kind that
/// only the in-app agent proposes. The server keeps its wire form until it
/// is removed (plan decision 8 of the OKF wiki plan), so the new kinds live
/// here and not in [`ProposedAction`].
#[derive(Debug, Clone, PartialEq)]
pub enum CardProposal {
    Wire(ProposedAction),
    /// Cite the source note `source` on the wiki page `path`.
    CiteSource {
        path: String,
        source: String,
    },
    /// Add one entry to the wiki log.
    AddLogEntry {
        text: String,
    },
}

impl From<ProposedAction> for CardProposal {
    fn from(p: ProposedAction) -> Self {
        CardProposal::Wire(p)
    }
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

/// A step that only the frontend can run: it fetches a page or copies a note
/// through the clip module and core, and no vault action stands for it.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientStep {
    /// Save the page at `url` as a wiki source.
    ClipSource { url: String },
    /// Save the page at `url` as a plain note in `folder`.
    ClipNote { url: String, folder: VaultPath },
    /// Copy the note `from` into the sources folder.
    CopyToSources { from: VaultPath },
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupState {
    Open,
    Running,
    Finished,
    Dismissed,
}

impl ActionItem {
    /// The card row text: the label, then the state word once the item has one.
    pub fn row_text(&self) -> String {
        row_text_of(&self.label, &self.state)
    }

    /// Whether the row shows in the error style: the item failed.
    pub fn is_failed(&self) -> bool {
        matches!(self.state, ItemState::Failed(_))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionGroup {
    pub items: Vec<ActionItem>,
    /// Proposals not shown: the server dropped them, or their path did not parse.
    pub dropped: usize,
    pub state: GroupState,
    /// The actor the confirmed actions run as. Core writes it into the
    /// `generated` stamp of each wiki page they change.
    pub generated_by: String,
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

fn convert(p: CardProposal) -> Option<VaultAction> {
    match p {
        CardProposal::Wire(p) => convert_wire(p),
        CardProposal::CiteSource { path: page, source } => Some(VaultAction::CiteSource {
            page: path(&page)?,
            source: path(&source)?,
        }),
        // An empty entry is no change to confirm, and core refuses it.
        CardProposal::AddLogEntry { text } => {
            (!text.trim().is_empty()).then_some(VaultAction::AddLogEntry { text })
        }
    }
}

fn convert_wire(p: ProposedAction) -> Option<VaultAction> {
    Some(match p {
        ProposedAction::CreateNote { path: p, text } => VaultAction::CreateNote {
            path: path(&p)?,
            text,
        },
        ProposedAction::AppendNote { path: p, text } => VaultAction::AppendNote {
            path: path(&p)?,
            text,
        },
        ProposedAction::RenameNote { from, to } => VaultAction::RenameNote {
            from: path(&from)?,
            to: path(&to)?,
        },
        ProposedAction::SetProperty {
            path: p,
            key,
            value,
        } => VaultAction::SetProperty {
            path: path(&p)?,
            key,
            value,
        },
        ProposedAction::AddToList { path: p, key, item } => VaultAction::AddToList {
            path: path(&p)?,
            key,
            item,
        },
        ProposedAction::RemoveProperty { path: p, key } => VaultAction::RemoveProperty {
            path: path(&p)?,
            key,
        },
        ProposedAction::ReviseNote { path: p, old, new } => {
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
        ProposedAction::StampSources => VaultAction::StampSources,
        ProposedAction::Regroup { folders, parent } => {
            VaultAction::Regroup(regroup_plan(folders, parent)?)
        }
    })
}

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
                description: f.summary,
                pages: f.pages.iter().map(|p| path(p)).collect::<Option<_>>()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let parent = match parent {
        Some(p) => Some(RegroupParent {
            group_page: path(&p.group_page)?,
            description: p.summary,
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
        VaultAction::CreateNote { path, text } => {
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
    }
}

impl ActionGroup {
    /// Whether the group waits for the user to confirm or dismiss it.
    pub fn is_open(&self) -> bool {
        self.state == GroupState::Open
    }

    /// Whether the group's job is running.
    pub fn is_running(&self) -> bool {
        self.state == GroupState::Running
    }

    /// The number key of row `index` (0-based): shown only while the group is
    /// open and for the first nine rows.
    pub fn key_hint(&self, index: usize) -> Option<usize> {
        (self.is_open() && index < 9).then_some(index + 1)
    }

    /// Whether the card offers only `Dismiss`: it is open and no item is left to
    /// confirm.
    pub fn only_dismiss(&self) -> bool {
        self.is_open() && self.items.is_empty()
    }

    /// Builds the group from the server proposals, run as [`SERVER_ACTOR`];
    /// see [`Self::from_card_proposals`].
    pub fn from_proposals(p: Vec<ProposedAction>, server_dropped: usize) -> Option<ActionGroup> {
        let p = p.into_iter().map(CardProposal::Wire).collect();
        Self::from_card_proposals(p, server_dropped, SERVER_ACTOR.to_string())
    }

    /// Builds the group from the proposals, run as `generated_by`. A
    /// proposal whose path does not parse is dropped and counted. `dropped`
    /// is `server_dropped` plus that count. Returns `None` only when no item
    /// is left and `dropped` is 0. With no item but `dropped > 0` the group
    /// has empty `items`, so the card can still say that N items were hidden.
    pub fn from_card_proposals(
        p: Vec<CardProposal>,
        server_dropped: usize,
        generated_by: String,
    ) -> Option<ActionGroup> {
        let total = p.len();
        let items: Vec<ActionItem> = p
            .into_iter()
            .filter_map(convert)
            .map(|action| ActionItem {
                label: label(&action),
                action: ItemAction::Vault(action),
                ticked: true,
                state: ItemState::Pending,
                saved: None,
                details: Vec::new(),
                expanded: false,
            })
            .collect();
        let dropped = server_dropped + (total - items.len());
        if items.is_empty() && dropped == 0 {
            return None;
        }
        Some(ActionGroup {
            items,
            dropped,
            state: GroupState::Open,
            generated_by,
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
            }],
            dropped: 0,
            state: GroupState::Open,
            generated_by: APP_ACTOR.to_string(),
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

    /// Whether an item has a list to show.
    pub fn has_details(&self) -> bool {
        self.items.iter().any(|i| !i.details.is_empty())
    }

    /// Whether `d` can open or close the lists: the card is on screen (not
    /// dismissed) and an item has a list. It also holds after a confirm, when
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
            .filter(|i| !i.details.is_empty())
            .all(|i| i.expanded);
        for item in self.items.iter_mut().filter(|i| !i.details.is_empty()) {
            item.expanded = !all_open;
        }
    }

    /// Opens or closes the details of one item. Nothing happens for an item
    /// with no details or an index out of range.
    pub fn toggle_details(&mut self, index: usize) {
        if let Some(item) = self.items.get_mut(index)
            && !item.details.is_empty()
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

    fn create(path: &str) -> ProposedAction {
        ProposedAction::CreateNote {
            path: path.into(),
            text: "t".into(),
        }
    }

    fn group(n: usize) -> ActionGroup {
        let p = (0..n).map(|i| create(&format!("n{i}"))).collect();
        ActionGroup::from_proposals(p, 0).unwrap()
    }

    fn regroup(pages: &[&str]) -> ProposedAction {
        ProposedAction::Regroup {
            folders: vec![RegroupFolderWire {
                folder: "/wiki/bees".into(),
                summary: "Bee biology".into(),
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
        let empty = ProposedAction::Regroup {
            folders: vec![],
            parent: None,
        };
        let bad_parent = ProposedAction::Regroup {
            folders: vec![RegroupFolderWire {
                folder: "wiki/bees".into(),
                summary: "s".into(),
                pages: vec!["wiki/a.md".into()],
            }],
            parent: Some(RegroupParentWire {
                group_page: "wiki/bad?.md".into(),
                summary: "s".into(),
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

    fn only(p: ProposedAction) -> VaultAction {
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
        let VaultAction::AppendNote { path, .. } = only(ProposedAction::AppendNote {
            path: "projects/todo".into(),
            text: "t".into(),
        }) else {
            panic!()
        };
        assert!(path.ensure_note().is_ok());
        let VaultAction::RenameNote { from, to } = only(ProposedAction::RenameNote {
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
        let rename = ProposedAction::RenameNote {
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

    fn label_of(p: ProposedAction) -> String {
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
        let l = label_of(ProposedAction::CreateNote {
            path: "notes/idea".into(),
            text: "Buy milk".into(),
        });
        assert_eq!(l, format!("Create {}: \"Buy milk\"", bare("notes/idea")));
    }

    #[test]
    fn an_append_label_cuts_a_long_text_and_counts_its_characters() {
        let text = "word ".repeat(48);
        let l = label_of(ProposedAction::AppendNote {
            path: "log".into(),
            text: text.clone(),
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
        let l = label_of(ProposedAction::CreateNote {
            path: "n".into(),
            text: "\nFirst line\nSecond line".into(),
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
        let l = label_of(ProposedAction::AppendNote {
            path: "n".into(),
            text,
        });
        assert!(l.ends_with("\" (80 characters)"), "{l}");
        assert!(l.contains('…'), "{l}");
    }

    #[test]
    fn a_property_label_shows_the_key_and_the_value() {
        let l = label_of(ProposedAction::SetProperty {
            path: "n".into(),
            key: "status".into(),
            value: "draft".into(),
        });
        assert_eq!(l, format!("Set status = draft on {}", bare("n")));
        let l = label_of(ProposedAction::RemoveProperty {
            path: "n".into(),
            key: "status".into(),
        });
        assert_eq!(l, format!("Remove status from {}", bare("n")));
    }

    #[test]
    fn the_add_to_list_label_names_the_item_the_key_and_the_page() {
        let l = label_of(ProposedAction::AddToList {
            path: "n".into(),
            key: "sources".into(),
            item: "[[a]]\nb".into(),
        });
        assert_eq!(l, format!("Add \"[[a]]\" to sources on {}", bare("n")));
    }

    #[test]
    fn convert_add_to_list_uses_a_note_path_and_drops_a_bad_path() {
        let VaultAction::AddToList { path, key, item } = only(ProposedAction::AddToList {
            path: "wiki/bees".into(),
            key: "sources".into(),
            item: "[[a]]".into(),
        }) else {
            panic!()
        };
        assert_eq!(path, note("wiki/bees"));
        assert_eq!((key.as_str(), item.as_str()), ("sources", "[[a]]"));
        let g = ActionGroup::from_proposals(
            vec![ProposedAction::AddToList {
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
        let l = label_of(ProposedAction::RenameNote {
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

    fn revise(path: &str, old: &str, new: &str) -> ProposedAction {
        ProposedAction::ReviseNote {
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
        assert_eq!(
            only(ProposedAction::StampSources),
            VaultAction::StampSources
        );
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

    fn agent_group(p: CardProposal) -> Option<ActionGroup> {
        ActionGroup::from_card_proposals(vec![p], 0, "kimun/test-model".into())
    }

    #[test]
    fn cite_source_becomes_a_vault_action_with_a_label() {
        let g = agent_group(CardProposal::CiteSource {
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
            let g = agent_group(CardProposal::CiteSource {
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
        let g = agent_group(CardProposal::AddLogEntry {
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
        let g = agent_group(CardProposal::AddLogEntry { text: "  ".into() }).unwrap();
        assert!(g.items.is_empty(), "an empty entry is no change");
        assert_eq!(g.dropped, 1);
    }

    #[test]
    fn a_server_group_runs_as_the_server_and_a_client_group_as_kimun() {
        assert_eq!(group(1).generated_by, "kimun/server");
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
            label_of(ProposedAction::StampSources),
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
        };
        g.finish(vec![(0, Ok(done))]);
        assert_eq!(g.items[0].state, ItemState::DoneAlready);
        assert_eq!(g.items[0].saved, Some(note("sources/a")));
    }
}
