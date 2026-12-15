//! The **save conflict** (ADR 0091, rules 9 to 12): a save of a group's note
//! refused, because another program changed the note on disk or removed it.
//! The person's text stays in the editor, every save of the note declines,
//! and this modal asks what to do:
//!
//! - *This note changed on disk*: Reload, Overwrite or Keep both.
//! - *This note was deleted or moved*: Save again or Discard.
//!
//! Cancel (or Escape) closes the modal and leaves the conflict open: the
//! autosave tick stays quiet, and the next save the person asks for (the
//! Save chord, a switch, a close, a file operation, leaving the note) asks
//! again. The modal is the window's one modal: another one gives way to it.
//! When two groups have a conflict, the second one asks once the first
//! one's modal closes, by a choice or by Cancel.
//!
//! A choice runs as a switch's flush does: the session prepares it
//! ([`NoteSession::begin_resolve`]), its I/O runs on tokio, and the result
//! comes back to the group that asked ([`NoteSession::finish_resolve`]).
//!
//! [`NoteSession::begin_resolve`]: kimun_notes::logic::session::NoteSession::begin_resolve
//! [`NoteSession::finish_resolve`]: kimun_notes::logic::session::NoteSession::finish_resolve

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{Context, IntoElement, ParentElement as _, Styled as _, Window, div};
use kimun_core::nfs::VaultPath;
use kimun_core::note::NoteDetails;
use kimun_notes::logic::layout_tree::GroupId;
use kimun_notes::logic::message::FileOp;
use kimun_notes::logic::session::{ConflictChoice, ResolveOutcome, Resolved, SaveConflict, Saved};
use tokio::task::JoinError;

use crate::theme;
use crate::workspace::Workspace;
use crate::workspace::file_dialogs::path_line;
use crate::workspace::modal::{self, ModalKind, Slot, footer_row};

/// The modal's width, in rems.
const DIALOG_REMS: f32 = 32.;

/// The modal's Cancel: closes it, the conflict stays open.
pub(crate) const CONFLICT_CANCEL_ID: &str = "save-conflict-cancel";

/// The button of `choice`.
pub(crate) fn choice_id(choice: ConflictChoice) -> &'static str {
    match choice {
        ConflictChoice::Reload => "save-conflict-reload",
        ConflictChoice::Overwrite => "save-conflict-overwrite",
        ConflictChoice::KeepBoth => "save-conflict-keep-both",
        ConflictChoice::SaveAgain => "save-conflict-save-again",
        ConflictChoice::Discard => "save-conflict-discard",
    }
}

/// The modal's title.
fn title(kind: SaveConflict) -> &'static str {
    match kind {
        SaveConflict::Changed => "This note changed on disk",
        SaveConflict::Gone => "This note was deleted or moved",
    }
}

/// What happened, under the note's path.
fn message(kind: SaveConflict) -> &'static str {
    match kind {
        SaveConflict::Changed => "Another program changed this note. Your text is not saved yet.",
        SaveConflict::Gone => {
            "Another program deleted or moved this note. Your text is not saved yet."
        }
    }
}

/// The choices of `kind`, in button order (left to right), with their
/// labels. The last one is the default (Enter): it loses nothing.
fn choices(kind: SaveConflict) -> &'static [(ConflictChoice, &'static str)] {
    match kind {
        SaveConflict::Changed => &[
            (ConflictChoice::Reload, "Reload"),
            (ConflictChoice::Overwrite, "Overwrite"),
            (ConflictChoice::KeepBoth, "Keep both"),
        ],
        SaveConflict::Gone => &[
            (ConflictChoice::Discard, "Discard"),
            (ConflictChoice::SaveAgain, "Save again"),
        ],
    }
}

/// The choice Enter picks: the one that loses nothing.
fn default_choice(kind: SaveConflict) -> ConflictChoice {
    match kind {
        SaveConflict::Changed => ConflictChoice::KeepBoth,
        SaveConflict::Gone => ConflictChoice::SaveAgain,
    }
}

impl Workspace {
    /// Ask about the open conflict of `group`'s note: the conflict modal,
    /// unless it is open already. Another open modal gives way to it, so
    /// two never show at once. Runs once the current update is done (it
    /// needs the window); a conflict answered meanwhile asks nothing.
    pub(in crate::workspace) fn show_conflict_in(
        &mut self,
        group: GroupId,
        kind: SaveConflict,
        cx: &mut Context<Self>,
    ) {
        self.with_window(cx, move |workspace, window, cx| {
            workspace.open_conflict_modal(group, kind, window, cx)
        });
    }

    fn open_conflict_modal(
        &mut self,
        group: GroupId,
        kind: SaveConflict,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.host_in(group) else {
            return;
        };
        if host.session.conflict() != Some(kind) || host.is_resolving() {
            return;
        }
        if self.open_modal(window, cx) == Some(ModalKind::SaveConflict) {
            return;
        }
        let path = host.session.path().clone();
        if modal::dialog_open(window, cx) {
            self.close_modal(window, cx);
        }
        let workspace = cx.entity().downgrade();
        self.show_modal(
            Slot::Own(ModalKind::SaveConflict),
            DIALOG_REMS,
            |_, _| {},
            move |dialog, _, cx| {
                let t = theme::current(cx);
                let enter = workspace.clone();
                let cancel = workspace.clone();
                let escape = workspace.clone();
                let mut footer =
                    footer_row().child(Button::new(CONFLICT_CANCEL_ID).label("Cancel").on_click(
                        move |_, window, cx| {
                            cancel
                                .update(cx, |workspace, cx| {
                                    workspace.cancel_conflict_in(group, window, cx)
                                })
                                .ok();
                        },
                    ));
                for &(choice, label) in choices(kind) {
                    let pick = workspace.clone();
                    let button = Button::new(choice_id(choice)).label(label).on_click(
                        move |_, window, cx| {
                            pick.update(cx, |workspace, cx| {
                                workspace.resolve_conflict_in(group, choice, window, cx)
                            })
                            .ok();
                        },
                    );
                    let button = match choice {
                        ConflictChoice::Discard => button.danger(),
                        choice if choice == default_choice(kind) => button.primary(),
                        _ => button,
                    };
                    footer = footer.child(button);
                }
                dialog
                    .title(title(kind))
                    // Escape and a click outside: as Cancel.
                    .on_cancel(move |_, window, cx| {
                        escape
                            .update(cx, |workspace, cx| {
                                workspace.cancel_conflict_in(group, window, cx)
                            })
                            .ok();
                        false
                    })
                    // Enter: the choice that loses nothing.
                    .on_ok(move |_, window, cx| {
                        enter
                            .update(cx, |workspace, cx| {
                                workspace.resolve_conflict_in(
                                    group,
                                    default_choice(kind),
                                    window,
                                    cx,
                                )
                            })
                            .ok();
                        false
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(path_line("Note", &path, &t))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme::foreground(&t))
                                    .child(message(kind)),
                            )
                            .child(footer)
                            .into_any_element(),
                    )
            },
            window,
            cx,
        );
    }

    /// Cancel on the conflict modal of `group`: it closes, the conflict
    /// stays open, and the open conflict of another group asks next.
    fn cancel_conflict_in(&mut self, group: GroupId, window: &mut Window, cx: &mut Context<Self>) {
        self.close_modal(window, cx);
        self.ask_next_conflict(group, cx);
    }

    /// Ask about the open conflict of a group other than `done`, the active
    /// group first. The modal is the window's one modal, so a second
    /// group's conflict waits for the first one's modal to close.
    fn ask_next_conflict(&mut self, done: GroupId, cx: &mut Context<Self>) {
        let next = self
            .group_ids_active_first()
            .into_iter()
            .filter(|group| *group != done)
            .find_map(|group| {
                let host = self.host_in(group)?;
                if host.is_resolving() {
                    return None;
                }
                host.session.conflict().map(|kind| (group, kind))
            });
        if let Some((group, kind)) = next {
            self.show_conflict_in(group, kind, cx);
        }
    }

    /// Run the person's `choice` on the conflict of `group`'s note: the
    /// modal closes, the editor takes no input until it lands, and
    /// [`Self::conflict_resolved`] shows what it did. Ignored while an
    /// answer already runs, or when no conflict is open.
    pub(in crate::workspace) fn resolve_conflict_in(
        &mut self,
        group: GroupId,
        choice: ConflictChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open_modal(window, cx) == Some(ModalKind::SaveConflict) {
            self.close_modal(window, cx);
        }
        let Some((editor, host)) = self.editor_and_host_in(group) else {
            return;
        };
        if host.is_resolving() {
            return;
        }
        let Some(request) = host.session.begin_resolve(choice, &editor.read(cx).editor) else {
            return;
        };
        host.resolving = Some(cx.spawn(async move |this, cx| {
            let done = tokio::spawn(request.run()).await;
            this.update(cx, |workspace, cx| {
                workspace.conflict_resolved(group, done, cx)
            })
            .ok();
        }));
        // The buffer may be replaced (Reload, Keep both): keys typed now
        // would be lost.
        self.block_input_in(group, true, cx);
        cx.notify();
    }

    /// A choice landed: show what it did, then ask about the open conflict
    /// of another group. Keep both names the copy and FILES lists it;
    /// Discard leaves the group empty; a failure is flashed and the
    /// conflict stays open.
    fn conflict_resolved(
        &mut self,
        group: GroupId,
        done: Result<Resolved, JoinError>,
        cx: &mut Context<Self>,
    ) {
        self.show_resolved(group, done, cx);
        self.ask_next_conflict(group, cx);
        cx.notify();
    }

    /// What [`Self::conflict_resolved`] shows of one choice.
    fn show_resolved(
        &mut self,
        group: GroupId,
        done: Result<Resolved, JoinError>,
        cx: &mut Context<Self>,
    ) {
        let note = self.note_name_in(group);
        if let Some(host) = self.host_in_mut(group) {
            host.resolving = None;
        }
        self.block_input_in(group, false, cx);
        let Some(tx) = self.tx.clone() else {
            return;
        };
        let done = match done {
            Ok(done) => done,
            Err(e) => {
                self.flash_error(format!("Couldn't save {note}: {e}"), cx);
                return;
            }
        };
        let Some((editor, host)) = self.editor_and_host_in(group) else {
            return;
        };
        let outcome = editor.update(cx, |view, cx| {
            let outcome = host.session.finish_resolve(done, &mut view.editor, &tx);
            // A composition in progress belonged to the old text.
            view.preedit = None;
            cx.notify();
            outcome
        });
        match outcome {
            ResolveOutcome::Reloaded | ResolveOutcome::Overwritten => {
                self.after_resolve(group, note, cx);
            }
            ResolveOutcome::KeptBoth { copy } => {
                self.after_resolve(group, note, cx);
                self.files_file_op(&FileOp::Created(copy.clone()), cx);
                self.flash(format!("Your text is in {copy}"), cx);
            }
            ResolveOutcome::Discarded { .. } => self.release_note_in(group, cx),
            ResolveOutcome::Failed(e) => {
                self.flash_error(format!("Couldn't save {note}: {e}"), cx);
            }
        }
    }

    /// The buffer of `group` holds what is on disk at `note` now: FILES
    /// retitles its row, and the views that follow the note's text follow.
    fn after_resolve(&mut self, group: GroupId, note: VaultPath, cx: &mut Context<Self>) {
        let Some(state) = self.state(group) else {
            return;
        };
        let title = NoteDetails::get_title_from_text(state.editor.read(cx).editor.get_text());
        self.files_note_saved(
            &Saved {
                path: note.clone(),
                title,
            },
            cx,
        );
        self.refresh_facets(&note, cx);
        self.refresh_note_properties_in(group);
        self.refresh_git();
        if group == self.layout.active_group() {
            self.outline_saved(cx);
        }
    }
}
