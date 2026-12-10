//! **Clip web page** (`ClipWebPage`, leader `n c`, FILES' `New` menu, the
//! palette): an address field, the address on the clipboard offered under
//! it, and where the clip goes. The rules (the suggestion, the destination,
//! what Enter asks for) are [`ClipPrompt`], shared with the TUI.
//!
//! The clipboard is read once, when the dialog opens. A vault with a wiki
//! declaration can clip to a source or a plain note; any other vault can only
//! make plain notes and the dialog never mentions a wiki. Enter does nothing
//! until the declaration has been read, so a quick Enter cannot make a plain
//! note in a wiki vault.
//!
//! Enter closes the dialog and the clip runs in the background. The result
//! applies only to the vault that started it ([`Workspace::clip_finished`]):
//! a plain note opens in the editor, a source stays closed and the message
//! carries an `Open` button.

use std::sync::Arc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonGroup};
use gpui_kit::component::input::{
    Enter, Escape, IndentInline, Input, InputEvent, InputState, MoveDown, MoveUp,
};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _, IntoElement,
    KeyDownEvent, Keystroke, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity, Window, div,
};
use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;
use kimun_notes::clip::{
    ClipDestination, ClipFailure, ClipResult, FetchPolicy, clip_for_app, host_of,
};
use kimun_notes::logic::clip_flow::{
    ADDRESS_LABEL, CLIP_STOPPED, ClipPrompt, ClipRequest, PLAIN_NOTE_LABEL, Submit,
    WIKI_SOURCE_LABEL, folder_line, read_declaration, result_message, should_open, suggestion_line,
};
use kimun_notes::logic::clipboard::Clipboard;
use kimun_notes::logic::message::{AppMessage, FileOp};

use super::ToastAction;
use super::Workspace;
use super::directory_choice::{DirectoryChoice, DirectoryChoiceEvent, directory_label};
use super::file_dialogs::footer;
use super::files::{ClickPolicy, with_click_cursor};
use super::modal::{self, ModalKind, Slot};
use super::route::NO_WORKSPACE;
use crate::clipboard::GpuiClipboard;
use crate::theme;

/// Element ids, for tests.
pub(crate) const CLIP_ENTRY_ID: &str = "clip-entry";
pub(crate) const CLIP_ENTRY_INPUT_ID: &str = "clip-entry-input";
pub(crate) const CLIP_ENTRY_SUGGESTION_ID: &str = "clip-entry-suggestion";
pub(crate) const CLIP_ENTRY_TOGGLE_ID: &str = "clip-entry-toggle";
pub(crate) const CLIP_ENTRY_WIKI_ID: &str = "clip-entry-wiki";
pub(crate) const CLIP_ENTRY_PLAIN_ID: &str = "clip-entry-plain";
pub(crate) const CLIP_ENTRY_ERROR_ID: &str = "clip-entry-error";
pub(crate) const CLIP_ENTRY_CHANGE_ID: &str = "clip-entry-change";

/// The dialog's width, in rems.
const DIALOG_REMS: f32 = 32.;

/// The button of a message that does not open the page by itself.
const OPEN_LABEL: &str = "Open";

/// The dialog's body. The title is the kit dialog's.
pub(crate) struct ClipEntryDialog {
    prompt: ClipPrompt,
    /// Why the last Enter was refused, until the field changes.
    error: Option<String>,
    pub(crate) input: Entity<InputState>,
    vault: Arc<NoteVault>,
    folder: VaultPath,
    workspace: WeakEntity<Workspace>,
    /// The folder choice, while it is open.
    choice: Option<Entity<DirectoryChoice>>,
    _choice_events: Option<Subscription>,
    _declaration: Task<()>,
    _input_events: Subscription,
}

impl ClipEntryDialog {
    fn new(
        vault: Arc<NoteVault>,
        folder: VaultPath,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut prompt = ClipPrompt::new(folder.clone());
        // Read once. Empty or not text: nothing is offered.
        let clipboard = {
            let clip: &mut dyn Clipboard = &mut GpuiClipboard::new(cx);
            clip.peek_text()
        };
        prompt.set_clipboard(clipboard.as_deref());
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("https://"));
        let events = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && this.error.take().is_some() {
                cx.notify();
            }
        });
        let read = {
            let vault = vault.clone();
            tokio::spawn(async move { read_declaration(&vault).await })
        };
        let declaration = cx.spawn(async move |this, cx| {
            let read = read.await.unwrap_or_else(|_| Err(CLIP_STOPPED.to_string()));
            this.update(cx, |dialog, cx| dialog.on_declaration(read, cx))
                .ok();
        });
        Self {
            prompt,
            error: None,
            _input_events: events,
            input,
            vault,
            folder,
            workspace,
            choice: None,
            _choice_events: None,
            _declaration: declaration,
        }
    }

    /// The wiki declaration was read: with one, a clip can go to a source,
    /// and does by default. A broken one leaves plain notes and its message
    /// on the error line.
    fn on_declaration(&mut self, read: Result<bool, String>, cx: &mut Context<Self>) {
        self.prompt.apply_declaration(read);
        cx.notify();
    }

    /// The error line: the last refusal, else why the declaration is broken.
    fn error_line(&self) -> Option<String> {
        self.error
            .clone()
            .or_else(|| self.prompt.declaration_problem().map(str::to_string))
    }

    #[cfg(test)]
    pub(crate) fn choice(&self) -> Option<&Entity<DirectoryChoice>> {
        self.choice.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn declaration_known(&self) -> bool {
        self.prompt.ready()
    }

    #[cfg(test)]
    pub(crate) fn destination(&self) -> ClipDestination {
        self.prompt.destination()
    }

    /// The text in the address field.
    #[cfg(test)]
    pub(crate) fn field(&self, cx: &gpui_kit::App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// Every line of copy the dialog shows besides the buttons (tests).
    #[cfg(test)]
    pub(crate) fn copy(&self) -> String {
        [
            self.prompt
                .can_toggle()
                .then(|| format!("{WIKI_SOURCE_LABEL}\n{PLAIN_NOTE_LABEL}\n{DESTINATION_KEY}")),
            self.suggestion_line(),
            self.folder_applies()
                .then(|| folder_line(&directory_label(&self.folder))),
            self.error_line(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n")
    }

    fn suggestion_line(&self) -> Option<String> {
        self.prompt.suggestion.as_deref().map(suggestion_line)
    }

    /// True when the clip would be a plain note, which has a folder.
    fn folder_applies(&self) -> bool {
        matches!(self.prompt.destination(), ClipDestination::Note { .. })
    }

    /// Put the suggested address in the field.
    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(address) = self.prompt.suggestion.clone() else {
            return false;
        };
        self.prompt.accept_suggestion();
        self.input
            .update(cx, |input, cx| input.set_value(address, window, cx));
        cx.notify();
        true
    }

    /// The request Enter would make, when it may be made now.
    pub(crate) fn request(&mut self, cx: &gpui_kit::App) -> Option<ClipRequest> {
        // Before the declaration is known the destination is not.
        if !self.prompt.ready() {
            return None;
        }
        self.prompt.field = self.input.read(cx).value().to_string();
        match self.prompt.submit() {
            Submit::Ready(request) => Some(request),
            Submit::Empty | Submit::Refused(_) => None,
        }
    }

    pub(crate) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(request) = self.request(cx) else {
            // A bad address stays in the dialog with its reason.
            if self.prompt.ready()
                && let Submit::Refused(reason) = self.prompt.submit()
            {
                self.error = Some(reason);
                cx.notify();
            }
            return;
        };
        let vault = self.vault.clone();
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.close_modal(window, cx);
                workspace.start_clip(vault, request, cx);
            })
            .ok();
    }

    /// Switch between a source and a plain note (a source has no folder, so
    /// an open folder choice goes).
    fn toggle_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt.toggle_destination();
        self.destination_changed(window, cx);
    }

    /// Choose a source (`true`) or a plain note: a click on an option.
    fn choose_destination(&mut self, source: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt.choose_source(source);
        self.destination_changed(window, cx);
    }

    fn destination_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.folder_applies() {
            self.close_choice(window, cx);
        }
        cx.notify();
    }

    /// `Change…`: open the folder choice (or close it), the keyboard in its
    /// filter.
    fn toggle_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.choice.is_some() {
            self.close_choice(window, cx);
            return;
        }
        if !self.folder_applies() {
            return;
        }
        let (vault, folder) = (self.vault.clone(), self.folder.clone());
        let choice = cx.new(|cx| DirectoryChoice::new(vault, folder, window, cx));
        self._choice_events = Some(cx.subscribe_in(
            &choice,
            window,
            |this, _, event: &DirectoryChoiceEvent, window, cx| {
                let DirectoryChoiceEvent::Chosen(dir) = event;
                this.folder = dir.clone().absolute();
                this.prompt.set_folder(this.folder.clone());
                this.close_choice(window, cx);
            },
        ));
        choice.update(cx, |choice, cx| choice.focus(window, cx));
        self.choice = Some(choice);
        cx.notify();
    }

    /// Close the folder choice, the keyboard back in the address.
    fn close_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.choice.take().is_some() {
            self._choice_events = None;
            self.input.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
        }
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace
            .update(cx, |workspace, cx| workspace.close_modal(window, cx))
            .ok();
    }
}

/// The key that switches the destination, shown beside the choice (the text
/// the tests read; the chip is drawn from the stroke below).
#[cfg(test)]
const DESTINATION_KEY: &str = "F2";
/// The same key as GPUI names it.
const DESTINATION_KEY_STROKE: &str = "f2";

impl Render for ClipEntryDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = theme::current(cx);
        let t = &*theme;
        let ready = self.prompt.ready() && !self.input.read(cx).value().trim().is_empty();
        let confirm = cx.entity().downgrade();
        let cancel = cx.entity().downgrade();
        let suggestion = self.suggestion_line();
        div()
            .id(CLIP_ENTRY_ID)
            .flex()
            .flex_col()
            .gap_3()
            .capture_action(cx.listener(|this, _: &Enter, window, cx| {
                match this.choice.clone() {
                    // With nothing to choose, Enter closes the list rather
                    // than leave the keyboard dead.
                    Some(choice) => {
                        if !choice.update(cx, |choice, cx| choice.choose(cx)) {
                            this.close_choice(window, cx);
                        }
                    }
                    None => this.confirm(window, cx),
                }
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.choice.is_some() {
                    this.close_choice(window, cx);
                } else {
                    this.cancel(window, cx);
                }
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                if let Some(choice) = this.choice.clone() {
                    choice.update(cx, |choice, cx| choice.step(false, cx));
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                if let Some(choice) = this.choice.clone() {
                    choice.update(cx, |choice, cx| choice.step(true, cx));
                    cx.stop_propagation();
                }
            }))
            // F2 switches the destination, as in the terminal app.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "f2" && this.prompt.can_toggle() {
                    this.toggle_destination(window, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.accept(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::muted(t))
                            .child(ADDRESS_LABEL),
                    )
                    .child(
                        Input::new(&self.input)
                            .id(CLIP_ENTRY_INPUT_ID)
                            .aria_label(ADDRESS_LABEL),
                    ),
            )
            .when_some(self.error_line(), |column, reason| {
                column.child(
                    div()
                        .id(CLIP_ENTRY_ERROR_ID)
                        .test_support()
                        .text_sm()
                        .text_color(theme::error(t))
                        .child(SharedString::from(reason)),
                )
            })
            .when_some(suggestion, |column, line| {
                let quiet = theme::muted(t);
                let hover = theme::foreground(t);
                let row = div()
                    .id(CLIP_ENTRY_SUGGESTION_ID)
                    .text_sm()
                    .text_color(quiet)
                    .truncate()
                    .hover(move |style| style.text_color(hover))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.accept(window, cx);
                    }))
                    .child(line);
                column.child(with_click_cursor(row, ClickPolicy::Open, true).test_support())
            })
            .when(self.prompt.can_toggle(), |column| {
                let source = !self.folder_applies();
                column.child(
                    div()
                        .id(CLIP_ENTRY_TOGGLE_ID)
                        .test_support()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(
                            ButtonGroup::new("clip-entry-options")
                                .compact()
                                .outline()
                                .small()
                                .child(
                                    Button::new(CLIP_ENTRY_WIKI_ID)
                                        .label(WIKI_SOURCE_LABEL)
                                        .selected(source)
                                        .on_click(cx.listener(
                                            |this, _: &ClickEvent, window, cx| {
                                                this.choose_destination(true, window, cx)
                                            },
                                        )),
                                )
                                .child(
                                    Button::new(CLIP_ENTRY_PLAIN_ID)
                                        .label(PLAIN_NOTE_LABEL)
                                        .selected(!source)
                                        .on_click(cx.listener(
                                            |this, _: &ClickEvent, window, cx| {
                                                this.choose_destination(false, window, cx)
                                            },
                                        )),
                                ),
                        )
                        .children(Keystroke::parse(DESTINATION_KEY_STROKE).ok().map(Kbd::new)),
                )
            })
            .when(self.folder_applies(), |column| {
                let choosing = self.choice.is_some();
                column.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_sm()
                                        .text_color(theme::muted(t))
                                        .truncate()
                                        .child(SharedString::from(folder_line(&directory_label(
                                            &self.folder,
                                        )))),
                                )
                                .child(
                                    Button::new(CLIP_ENTRY_CHANGE_ID)
                                        .label(if choosing { "Done" } else { "Change…" })
                                        .on_click(cx.listener(
                                            |this, _: &ClickEvent, window, cx| {
                                                this.toggle_choice(window, cx)
                                            },
                                        )),
                                ),
                        )
                        .children(self.choice.clone()),
                )
            })
            .child(footer(
                "Clip",
                ready,
                false,
                move |_, window, cx| {
                    confirm
                        .update(cx, |dialog, cx| dialog.confirm(window, cx))
                        .ok();
                },
                move |_, window, cx| {
                    cancel
                        .update(cx, |dialog, cx| dialog.cancel(window, cx))
                        .ok();
                },
            ))
    }
}

// ---- The workspace's side ----------------------------------------------------------

impl Workspace {
    /// `ClipWebPage` (leader `n c`, the palette, FILES' `New` menu): the
    /// dialog, plain notes going into the folder a new note would. Refused
    /// while a modal is open; says so without a workspace.
    pub(crate) fn open_clip_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if modal::dialog_open(window, cx) {
            return;
        }
        let Some(vault) = self.vault() else {
            self.flash(NO_WORKSPACE, cx);
            return;
        };
        let folder = self.new_entry_base(cx).absolute();
        let workspace = cx.entity().downgrade();
        let view = cx.new(|cx| ClipEntryDialog::new(vault, folder, workspace, window, cx));
        self.clip_entry = Some(view.downgrade());
        let input = view.read(cx).input.clone();
        self.show_modal(
            Slot::Own(ModalKind::ClipWebPage),
            DIALOG_REMS,
            move |window, cx| input.update(cx, |input, cx| input.focus(window, cx)),
            move |dialog, _, _| {
                let ok = view.downgrade();
                dialog
                    .title("Clip web page")
                    // Enter reaches the body's own capture first; this is
                    // the kit's fallback for a click-focused dialog.
                    .on_ok(move |_, window, cx| {
                        ok.update(cx, |dialog, cx| dialog.confirm(window, cx)).ok();
                        false
                    })
                    .child(view.clone())
            },
            window,
            cx,
        );
    }

    /// Run a clip in the background with the strict fetch policy. The result
    /// comes back to [`Self::clip_finished`] with the vault that started it.
    /// It does not use `clip_flow::start_clip`: that one reports to the app
    /// whichever vault is open, but here the result must belong to the vault
    /// that started the clip, and its message has an `Open` button.
    pub(crate) fn start_clip(
        &mut self,
        vault: Arc<NoteVault>,
        request: ClipRequest,
        cx: &mut Context<Self>,
    ) {
        let host = host_of(&request.address).unwrap_or_else(|| request.address.clone());
        self.flash(format!("Clipping {host}…"), cx);
        let started = vault.clone();
        let destination = request.destination.clone();
        let job = async move {
            clip_for_app(
                &vault,
                &request.address,
                &FetchPolicy::strict(),
                &request.destination,
            )
            .await
        };
        self.run_clip_job(job, started, destination, cx);
    }

    /// Run `job` as its own task and report its end. A job that panics ends
    /// in [`CLIP_STOPPED`] as an error flash.
    pub(crate) fn run_clip_job(
        &mut self,
        job: impl std::future::Future<Output = Result<ClipResult, ClipFailure>> + Send + 'static,
        started: Arc<NoteVault>,
        destination: ClipDestination,
        cx: &mut Context<Self>,
    ) {
        let job = tokio::spawn(job);
        cx.spawn(async move |this, cx| {
            let result = job.await;
            this.update(cx, |workspace, cx| match result {
                Ok(result) => workspace.clip_finished(&started, &destination, result, cx),
                Err(_) => {
                    if workspace.is_clip_vault(&started) {
                        workspace.flash_error(CLIP_STOPPED, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Whether `vault` is the one open now.
    fn is_clip_vault(&self, vault: &Arc<NoteVault>) -> bool {
        self.vault().is_some_and(|open| Arc::ptr_eq(&open, vault))
    }

    /// A clip ended. It applies only when `vault`, the one that started it,
    /// is still open: after a switch nothing opens and nothing is said. A
    /// saved plain note opens; any other saved or already clipped page is
    /// named in a message with an `Open` button.
    pub(crate) fn clip_finished(
        &mut self,
        vault: &Arc<NoteVault>,
        destination: &ClipDestination,
        result: Result<ClipResult, ClipFailure>,
        cx: &mut Context<Self>,
    ) {
        if !self.is_clip_vault(vault) {
            return;
        }
        let text = result_message(&result);
        let page = match &result {
            Ok(ClipResult::Saved(outcome)) => Some((outcome.path.clone(), true)),
            Ok(ClipResult::AlreadyClipped(path)) => Some((path.clone(), false)),
            Err(_) => None,
        };
        let Some((path, fresh)) = page else {
            self.flash_error(text, cx);
            return;
        };
        if fresh && let Some(tx) = self.tx.as_ref() {
            // FILES learns of the new note (the GUI has no file watcher).
            tx.send(AppMessage::FileOp(FileOp::Created(path.clone())))
                .ok();
        }
        if let Ok(saved) = &result
            && should_open(destination, saved)
        {
            self.flash(text, cx);
            if let Some(tx) = self.tx.as_ref() {
                tx.send(AppMessage::open(path)).ok();
            }
            return;
        }
        let vault = vault.clone();
        self.flash_with_action(
            text,
            ToastAction::new(OPEN_LABEL, move |workspace, _, _| {
                if workspace.is_clip_vault(&vault)
                    && let Some(tx) = workspace.tx.as_ref()
                {
                    tx.send(AppMessage::open(path.clone())).ok();
                }
            }),
            cx,
        );
    }
}
