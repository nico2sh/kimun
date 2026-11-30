//! The Ask workspace's coordination layer: Thread↔Sources sync, capability
//! refresh, async-result routing, and the show/stash transitions that keep the
//! resident thread alive across drawer view switches. The rules are the
//! logic's [`AskFlow`]; this layer only executes its answers against
//! `PanelSet`.

use std::sync::Arc;

use kimun_core::{NoteVault, VaultAction};

use crate::app_screen::panel_set::PanelSet;
use crate::ask::actions::{ActionGroup, GroupState, ItemAction, ItemDone};
use crate::logic::ask_flow::{AskFlow, Transition};
use crate::logic::message::{AppMessage, AppTx, AskData, FileOp};
use crate::logic::nav::DrawerView;
use crate::rag::RagStatus;
use crate::settings::SharedSettings;

/// Coordinates the Ask workspace's moving parts so the screen doesn't have to:
/// the resident `ThreadPanel`, the Sources drawer, and the background capability
/// probe all meet here. Owns cheap clones of the settings and vault handles so
/// capability refreshes don't thread them through every call.
pub struct AskCoordinator {
    settings: SharedSettings,
    vault: Arc<NoteVault>,
    /// The show/sync rules. `PanelSet` stays the record of what the editor area
    /// shows; each entry point adopts it first (`AskFlow::sync_showing`).
    flow: AskFlow,
}

impl AskCoordinator {
    pub fn new(settings: SharedSettings, vault: Arc<NoteVault>) -> Self {
        Self {
            settings,
            vault,
            flow: AskFlow::new(),
        }
    }

    /// Select or deselect the editor-area Ask content to match a drawer view
    /// switch. Entering ASK shows the resident thread and syncs its Sources;
    /// leaving ASK returns the note editor. The thread survives either way by
    /// residency — this only flips the content selector.
    pub fn transition(&mut self, panels: &mut PanelSet, target: DrawerView, tx: &AppTx) {
        self.flow.sync_showing(panels.is_showing_ask());
        match self.flow.switch_to(target == DrawerView::Ask) {
            Transition::Enter => {
                panels.show_ask();
                self.sync_sources_from_selected(panels, tx);
            }
            Transition::Leave => panels.hide_ask(),
            Transition::Stay => {}
        }
    }

    /// Deselect the Ask content so the note editor (or an attachment) can take
    /// the editor area. The resident thread panel is untouched — the
    /// conversation survives by residency.
    ///
    /// Also switches the drawer off Ask (to FILES) when it's still showing the
    /// conversation's Sources (see `AskFlow::hide_if_shown`). The switch uses
    /// `switch_drawer_view` (not `open_drawer_view`) so it never force-reveals
    /// a drawer the user explicitly hid.
    pub fn hide_if_shown(&mut self, panels: &mut PanelSet) {
        self.flow.sync_showing(panels.is_showing_ask());
        if self.flow.hide_if_shown() {
            panels.hide_ask();
            panels.switch_drawer_view(DrawerView::Files);
        }
    }

    /// Push the Ask capability decision into the resident panel: rebuild the
    /// client from config when the server can answer questions, else clear it,
    /// so the composer-enabled state follows client presence (no
    /// forever-`Thinking` turn; carry-forward #2). `set_ask_client` is the
    /// single injection point, so this one call is enough.
    pub async fn refresh_capability(&self, panels: &mut PanelSet, rag_status: RagStatus) {
        let client =
            crate::logic::rag_caps::ask_client(&self.settings, &self.vault, rag_status).await;
        panels.set_ask_vault(self.vault.clone());
        panels.set_ask_client(client);
    }

    /// Route an Ask async result. The answer always lands on the resident
    /// thread panel — whether or not Ask is on screen (an answer may complete
    /// while the user browses FILES). A reader note goes to the Sources
    /// drawer. When Ask *is* shown and the completed turn is the selected one,
    /// its sources are refreshed (rule 3).
    pub fn handle_data(&mut self, panels: &mut PanelSet, data: AskData, tx: &AppTx) {
        self.flow.sync_showing(panels.is_showing_ask());
        match &data {
            AskData::AnswerReady { turn_id, .. } => {
                let turn_id = *turn_id;
                panels.ask_mut().handle_data(data);
                let selected = panels.ask().thread().selected().map(|t| t.id);
                if self.flow.answer_ready(turn_id, selected) {
                    let sources = panels
                        .ask()
                        .thread()
                        .turns()
                        .iter()
                        .find(|t| t.id == turn_id)
                        .map(|t| t.sources.clone())
                        .unwrap_or_default();
                    panels.ask_sources_mut().refresh(turn_id, sources, tx);
                }
            }
            AskData::ActionsDone { turn_id, results } => {
                let turn_id = *turn_id;
                // Read the notices before the panel records the results: they
                // need the group while it is still `Running`.
                let notices = panels
                    .ask()
                    .thread()
                    .turns()
                    .iter()
                    .find(|t| t.id == turn_id)
                    .and_then(|t| t.actions.as_ref())
                    .map(|g| action_notices(g, results))
                    .unwrap_or_default();
                panels.ask_mut().handle_data(data);
                for notice in notices {
                    tx.send(notice).ok();
                }
                // A first ingest card that finished well starts the follow-up.
                panels.ask_mut().continue_ingest(turn_id, tx);
            }
            AskData::IngestStart { .. } => {
                if let AskData::IngestStart { turn_id, start } = data {
                    panels.ask_mut().handle_ingest_start(turn_id, start, tx);
                }
            }
            AskData::ReaderNote { .. } => {
                panels.ask_sources_mut().handle_data(data);
            }
        }
    }

    /// Mirror the live Ask panel's selected turn into the Sources drawer when
    /// it differs from the last synced turn, consuming the per-input citation
    /// signal. Called after every Ask input event (keyboard and mouse) so the
    /// drawer tracks the thread.
    pub fn sync_sources(&mut self, panels: &mut PanelSet, tx: &AppTx) {
        self.flow.sync_showing(panels.is_showing_ask());
        // Only track the drawer to the thread while Ask is actually on screen
        // (the citation signal stays untaken otherwise).
        if !self.flow.showing() {
            return;
        }
        let (selected, citation) = {
            let panel = panels.ask_mut();
            (
                panel.thread().selected().map(|t| t.id),
                panel.take_citation_target(),
            )
        };
        let step = self.flow.after_input(selected, citation);
        if step.sync_sources {
            self.sync_sources_from_selected(panels, tx);
        }
        if let Some(ordinal) = step.focus_citation {
            panels.ask_sources_mut().focus_source(ordinal);
        }
    }

    /// Point the Sources drawer at the live thread's currently-selected turn,
    /// unconditionally — the switch-into-Ask sync (rule 1), the post-answer
    /// refresh, and `sync_sources` above (once it knows the selection
    /// changed) all need the current turn's sources shown. Records the synced
    /// turn so a following `sync_sources` call doesn't redo the same work.
    pub fn sync_sources_from_selected(&mut self, panels: &mut PanelSet, tx: &AppTx) {
        let selected = panels
            .ask()
            .thread()
            .selected()
            .map(|t| (t.id, t.sources.clone()));
        if let Some((id, sources)) = selected {
            panels.ask_sources_mut().set_turn(id, sources, tx);
            self.flow.synced(id);
        }
    }
}

/// The messages that tell the editor and the file list about the confirmed
/// actions that succeeded, the same messages the sibling flows send: a
/// property write and an append reload the note from disk, a create and an
/// append report `FileOp::Created` (an append can create its note, and on an
/// existing note `Created` only refreshes a listing), a rename reports
/// `FileOp::Renamed`. Mirrors `ActionGroup::finish`: nothing unless the group
/// is `Running`, and nothing from the first failure on.
fn action_notices(
    group: &ActionGroup,
    results: &[(usize, Result<ItemDone, String>)],
) -> Vec<AppMessage> {
    if group.state != GroupState::Running {
        return Vec::new();
    }
    let mut notices = Vec::new();
    for (index, result) in results {
        let Ok(done) = result else {
            break;
        };
        let Some(item) = group.items.get(*index) else {
            continue;
        };
        let action = match &item.action {
            ItemAction::Vault(a) => a,
            // A client step saved a note: the file list shows it.
            ItemAction::Client(_) => {
                if let Some(path) = &done.saved {
                    notices.push(AppMessage::FileOp(FileOp::Created(path.clone())));
                }
                continue;
            }
        };
        match action {
            VaultAction::CreateNote { path, .. } => {
                notices.push(AppMessage::FileOp(FileOp::Created(path.clone())));
            }
            VaultAction::AppendNote { path, .. } => {
                notices.push(AppMessage::NoteReloadFromDisk(path.clone()));
                notices.push(AppMessage::FileOp(FileOp::Created(path.clone())));
            }
            VaultAction::RenameNote { from, to } => {
                notices.push(AppMessage::FileOp(FileOp::Renamed {
                    from: from.clone(),
                    to: to.clone(),
                }));
            }
            VaultAction::SetProperty { path, .. }
            | VaultAction::AddToList { path, .. }
            | VaultAction::RemoveProperty { path, .. }
            | VaultAction::ReviseNote { path, .. } => {
                notices.push(AppMessage::NoteReloadFromDisk(path.clone()));
            }
            // A stamp rewrites only the frontmatter of sources: no file is
            // added or moved, so the file list needs no notice. A `Created` of
            // the vault root would make the Files drawer jump to the root.
            VaultAction::StampSources => {}
        }
    }
    notices
}

#[cfg(test)]
mod tests {
    use kimun_core::nfs::VaultPath;

    use super::*;
    use crate::server_client::ProposedAction;

    fn np(s: &str) -> VaultPath {
        VaultPath::note_path_from(s)
    }

    /// A `Running` group built from `proposals`, every item ticked.
    fn running(proposals: Vec<ProposedAction>) -> ActionGroup {
        let mut group = ActionGroup::from_proposals(proposals, 0).unwrap();
        group.begin();
        group
    }

    fn append(path: &str) -> ProposedAction {
        ProposedAction::AppendNote {
            path: path.into(),
            text: "t".into(),
        }
    }

    /// The notices as comparable words: `reload a`, `created a`, `renamed a b`.
    fn words(notices: Vec<AppMessage>) -> Vec<String> {
        notices
            .into_iter()
            .map(|m| match m {
                AppMessage::NoteReloadFromDisk(p) => format!("reload {p}"),
                AppMessage::FileOp(FileOp::Created(p)) => format!("created {p}"),
                AppMessage::FileOp(FileOp::Renamed { from, to }) => {
                    format!("renamed {from} {to}")
                }
                other => format!("unexpected {other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_successful_append_reloads_its_note_and_reports_it_created() {
        let group = running(vec![append("a")]);
        let a = np("a");
        assert_eq!(
            words(action_notices(&group, &[(0, Ok(ItemDone::default()))])),
            vec![format!("reload {a}"), format!("created {a}")]
        );
    }

    #[test]
    fn create_rename_and_property_writes_send_the_sibling_messages() {
        let group = running(vec![
            ProposedAction::CreateNote {
                path: "c".into(),
                text: "t".into(),
            },
            ProposedAction::RenameNote {
                from: "old".into(),
                to: "new".into(),
            },
            ProposedAction::SetProperty {
                path: "s".into(),
                key: "k".into(),
                value: "v".into(),
            },
            ProposedAction::RemoveProperty {
                path: "r".into(),
                key: "k".into(),
            },
        ]);
        let results: Vec<_> = (0..4).map(|i| (i, Ok(ItemDone::default()))).collect();
        let (c, old, new, s, r) = (np("c"), np("old"), np("new"), np("s"), np("r"));
        assert_eq!(
            words(action_notices(&group, &results)),
            vec![
                format!("created {c}"),
                format!("renamed {old} {new}"),
                format!("reload {s}"),
                format!("reload {r}"),
            ]
        );
    }

    #[test]
    fn an_add_to_list_reloads_the_page_after_the_run() {
        let group = running(vec![ProposedAction::AddToList {
            path: "wiki/bees".into(),
            key: "sources".into(),
            item: "[[s]]".into(),
        }]);
        let bees = np("wiki/bees");
        assert_eq!(
            words(action_notices(&group, &[(0, Ok(ItemDone::default()))])),
            vec![format!("reload {bees}")]
        );
        assert!(words(action_notices(&group, &[(0, Err("boom".into()))])).is_empty());
    }

    #[test]
    fn action_notices_for_a_revise_and_a_stamp() {
        let group = running(vec![
            ProposedAction::ReviseNote {
                path: "wiki/bees".into(),
                old: "a".into(),
                new: "b".into(),
            },
            ProposedAction::StampSources,
        ]);
        let bees = np("wiki/bees");
        assert_eq!(
            words(action_notices(
                &group,
                &[(0, Ok(ItemDone::default())), (1, Ok(ItemDone::default()))]
            )),
            vec![format!("reload {bees}")],
            "a stamp sends no notice: a Created of the root would jump the Files drawer"
        );
        // A failed stamp refreshes nothing.
        assert!(words(action_notices(&group, &[(1, Err("boom".into()))])).is_empty());
    }

    #[test]
    fn a_failed_item_and_the_items_after_it_send_nothing() {
        let group = running(vec![append("a"), append("b"), append("c")]);
        let results = vec![
            (0, Err("boom".to_string())),
            (1, Ok(ItemDone::default())),
            (2, Ok(ItemDone::default())),
        ];
        assert!(action_notices(&group, &results).is_empty());
    }

    #[test]
    fn a_client_step_that_saved_a_note_reports_it_created_and_none_saved_sends_nothing() {
        use crate::ask::actions::ClientStep;
        let mut group = ActionGroup::client(
            ClientStep::ClipSource {
                url: "https://a.example/x".into(),
            },
            "Save it".into(),
        );
        group.begin();
        let saved = np("sources/page");
        let done = ItemDone {
            saved: Some(saved.clone()),
            already: false,
        };
        assert_eq!(
            words(action_notices(&group, &[(0, Ok(done))])),
            vec![format!("created {saved}")]
        );
        assert!(action_notices(&group, &[(0, Ok(ItemDone::default()))]).is_empty());
        assert!(action_notices(&group, &[(0, Err("boom".into()))]).is_empty());
    }

    #[test]
    fn a_group_that_is_not_running_sends_nothing() {
        let group = ActionGroup::from_proposals(vec![append("a")], 0).unwrap();
        assert!(action_notices(&group, &[(0, Ok(ItemDone::default()))]).is_empty());
    }
}
