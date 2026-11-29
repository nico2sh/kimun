//! The note actions an answer proposes, and the user's choice over them. Pure
//! state with no drawing code, so a GUI can share it. The group is built from
//! the server proposals, the user ticks items, and [`ActionGroup::begin`] hands
//! the ticked ones to a job that applies them through core.

use kimun_core::VaultAction;
use kimun_core::nfs::VaultPath;

use crate::server_client::ProposedAction;

/// Where one action stands.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemState {
    Pending,
    Done,
    Failed(String),
    /// Skipped: an earlier action failed, or the item was not ticked.
    NotRun,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionItem {
    pub action: VaultAction,
    /// Plain words for the card, such as `Create notes/idea`.
    pub label: String,
    pub ticked: bool,
    pub state: ItemState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupState {
    Open,
    Running,
    Finished,
    Dismissed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionGroup {
    pub items: Vec<ActionItem>,
    /// Proposals not shown: the server dropped them, or their path did not parse.
    pub dropped: usize,
    pub state: GroupState,
}

/// A note path from the model's raw string. `None` when the raw string is not
/// usable: empty, or not valid on every supported filesystem (checked before
/// `note_path_from`, which would silently repair it). A missing note extension
/// is added.
fn path(s: &str) -> Option<VaultPath> {
    if s.trim().is_empty() || !VaultPath::is_valid(s) {
        return None;
    }
    // A path that climbs out of its folder is not a note the model may name.
    let raw = VaultPath::new(s);
    if raw.is_root_or_empty() || raw.flatten() != raw {
        return None;
    }
    let p = VaultPath::note_path_from(s);
    p.ensure_note().is_ok().then_some(p)
}

fn convert(p: ProposedAction) -> Option<VaultAction> {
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
        ProposedAction::RemoveProperty { path: p, key } => VaultAction::RemoveProperty {
            path: path(&p)?,
            key,
        },
    })
}

fn label(action: &VaultAction) -> String {
    match action {
        VaultAction::CreateNote { path, .. } => format!("Create {}", path.to_bare_string()),
        VaultAction::AppendNote { path, .. } => format!("Append to {}", path.to_bare_string()),
        VaultAction::RenameNote { from, to } => {
            format!(
                "Rename {} to {}",
                from.to_bare_string(),
                to.to_bare_string()
            )
        }
        VaultAction::SetProperty { path, key, .. } => {
            format!("Set {key} on {}", path.to_bare_string())
        }
        VaultAction::RemoveProperty { path, key } => {
            format!("Remove {key} from {}", path.to_bare_string())
        }
    }
}

impl ActionGroup {
    /// Builds the group from the server proposals. A proposal whose path does
    /// not parse is dropped and counted. `dropped` is `server_dropped` plus
    /// that count. Returns `None` only when no item is left and `dropped` is 0.
    /// With no item but `dropped > 0` the group has empty `items`, so the card
    /// can still say that N items were hidden.
    pub fn from_proposals(p: Vec<ProposedAction>, server_dropped: usize) -> Option<ActionGroup> {
        let total = p.len();
        let items: Vec<ActionItem> = p
            .into_iter()
            .filter_map(convert)
            .map(|action| ActionItem {
                label: label(&action),
                action,
                ticked: true,
                state: ItemState::Pending,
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
        })
    }

    /// Flips one item. Ignored for an index out of range or a group that is
    /// not open.
    pub fn toggle(&mut self, index: usize) {
        if self.state != GroupState::Open {
            return;
        }
        if let Some(item) = self.items.get_mut(index) {
            item.ticked = !item.ticked;
        }
    }

    pub fn dismiss(&mut self) {
        if self.state == GroupState::Open {
            self.state = GroupState::Dismissed;
        }
    }

    /// The ticked items with their index, and the group becomes `Running`.
    /// Returns `None` unless the group is `Open`, so a double press runs once.
    pub fn begin(&mut self) -> Option<Vec<(usize, VaultAction)>> {
        if self.state != GroupState::Open {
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
    /// ticked item `NotRun`. An unticked item is `NotRun` too.
    /// Ignored unless the group is `Running`, so a repeat cannot overwrite the
    /// real results.
    pub fn finish(&mut self, results: Vec<(usize, Result<(), String>)>) {
        if self.state != GroupState::Running {
            return;
        }
        for item in &mut self.items {
            item.state = ItemState::NotRun;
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
                Ok(()) => item.state = ItemState::Done,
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

    #[test]
    fn from_proposals_drops_an_unparsable_path_and_counts_it() {
        let g =
            ActionGroup::from_proposals(vec![create("notes/idea"), create("bad?name")], 2).unwrap();
        assert_eq!(g.items.len(), 1);
        assert_eq!(g.dropped, 3);
        assert!(g.items[0].label.starts_with("Create "));
        assert!(g.items[0].ticked);
    }

    fn only(p: ProposedAction) -> VaultAction {
        ActionGroup::from_proposals(vec![p], 0)
            .unwrap()
            .items
            .remove(0)
            .action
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
    fn begin_returns_ticked_items_once() {
        let mut g = group(3);
        g.toggle(1);
        let run = g.begin().unwrap();
        assert_eq!(run.iter().map(|(i, _)| *i).collect::<Vec<_>>(), vec![0, 2]);
        assert_eq!(g.state, GroupState::Running);
        assert!(g.begin().is_none());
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
        g.finish(vec![(0, Ok(())), (1, Err("boom".into())), (2, Ok(()))]);
        assert_eq!(g.items[0].state, ItemState::Done);
        assert_eq!(g.items[1].state, ItemState::Failed("boom".into()));
        assert_eq!(g.items[2].state, ItemState::NotRun);
        assert_eq!(g.items[3].state, ItemState::NotRun);
        assert_eq!(g.state, GroupState::Finished);
    }

    #[test]
    fn finish_is_ignored_unless_the_group_is_running() {
        let mut g = group(1);
        g.finish(vec![(0, Ok(()))]);
        assert_eq!(g.state, GroupState::Open);
        assert_eq!(g.items[0].state, ItemState::Pending);
        g.begin();
        g.finish(vec![(0, Err("boom".into()))]);
        g.finish(vec![(0, Ok(()))]);
        assert_eq!(g.items[0].state, ItemState::Failed("boom".into()));
    }
}
