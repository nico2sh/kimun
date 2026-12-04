//! Preferences > **AI provider**: the provider Ask uses,
//! kept in `llm.toml` next to the config file (the logic `LlmDraft`).
//!
//! It edits a draft like the other sections: a provider dropdown, a model field and,
//! for `openai` only, a base URL field (an OpenAI-compatible server such as
//! Ollama). The draft counts in the view's dirty check, and Save writes
//! `llm.toml` first (off the UI thread), then the settings. A changed
//! provider reopens the workspace, so Ask reads the new file.
//!
//! The section also holds the API key and the card switch, and both join
//! the draft: they count in the dirty check and only Save writes them.
//!
//! - The key field is the kit's masked input with its reveal toggle. It
//!   never shows the saved key: its placeholder says whether one is saved,
//!   and a typed key replaces it at Save, in the same write of `llm.toml`.
//!   "Remove key" marks the saved key for removal ("Undo remove" takes the
//!   mark back). One line says where the key comes from (`key: from file`,
//!   `key: from ANTHROPIC_API_KEY`, `key: not set`), and another says when
//!   the provider's environment variable overrides the saved key. A saved
//!   key change reopens the workspace, as a provider change does.
//! - The card switch is `write_cards` in the open vault's
//!   `.kimun/retrieval.toml` (the logic `RetrievalDraft`). Core reads and
//!   writes the file. The switch is read off the UI thread with the draft,
//!   and again when the window names another vault. A read for a folder that
//!   the window no longer names is dropped. Save writes the switch in the
//!   same background job as `llm.toml`. A switch change alone does not
//!   reopen the workspace: the agent reads it at the start of each question.
//!
//! A file that cannot be read is shown with its error and never written
//! over, since it may hold the key.

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, ClickEvent, Context, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div, rems,
};
use kimun_core::system::SystemPath;
use kimun_notes::agent::llm::Provider;
use kimun_notes::logic::preferences::{
    BASE_URL_HINT, KEY_LABEL, KEY_PLACEHOLDER_NEW, LlmDraft, REMOVE_KEY_LABEL, RetrievalDraft,
    UNDO_REMOVE_KEY_LABEL, WRITE_CARDS_HINT, WRITE_CARDS_LABEL,
};

use super::workspaces::button_row;
use super::{PreferencesView, field, help, note, unheaded_field};
use crate::tasks::blocking;
use crate::theme;

/// The provider dropdown, the two fields and the key line.
pub(crate) const LLM_PROVIDER_ID: &str = "preferences-llm-provider";
pub(crate) const LLM_MODEL_ID: &str = "preferences-llm-model";
pub(crate) const LLM_BASE_URL_ID: &str = "preferences-llm-base-url";
pub(crate) const LLM_KEY_ID: &str = "preferences-llm-key";
/// The masked key field, its hint, the override line and "Remove key".
pub(crate) const LLM_KEY_INPUT_ID: &str = "preferences-llm-key-input";
pub(crate) const LLM_KEY_HINT_ID: &str = "preferences-llm-key-hint";
pub(crate) const LLM_OVERRIDE_ID: &str = "preferences-llm-override";
pub(crate) const LLM_REMOVE_KEY_ID: &str = "preferences-llm-remove-key";
/// The card checkbox, its hint, and why it is disabled.
pub(crate) const LLM_CARDS_ID: &str = "preferences-llm-cards";
pub(crate) const LLM_CARDS_HINT_ID: &str = "preferences-llm-cards-hint";
pub(crate) const LLM_CARDS_REASON_ID: &str = "preferences-llm-cards-reason";
/// The line that says an unsaved card change was dropped.
pub(crate) const LLM_CARDS_NOTICE_ID: &str = "preferences-llm-cards-notice";
/// The line a file that cannot be read shows.
pub(crate) const LLM_ERROR_ID: &str = "preferences-llm-error";

/// One entry of the provider dropdown.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ProviderChoice(Provider);

impl SelectItem for ProviderChoice {
    type Value = Provider;

    fn title(&self) -> SharedString {
        self.0.label().into()
    }

    fn value(&self) -> &Provider {
        &self.0
    }
}

type ProviderSelect = SelectState<Vec<ProviderChoice>>;

/// A read of the card switch: the vault folder it ran on (`None`: no vault)
/// and what it gave.
pub(crate) type RetrievalRead = (Option<SystemPath>, RetrievalDraft);

/// Read the card switch of the vault at `workspace`. Blocking: run it off
/// the UI thread.
pub(crate) fn read_retrieval(workspace: Option<SystemPath>) -> RetrievalRead {
    let draft = RetrievalDraft::load_for(workspace.as_ref());
    (workspace, draft)
}

/// The vault folder `settings` name now, as the terminal app finds it.
pub(crate) fn named_vault(settings: &kimun_notes::settings::AppSettings) -> Option<SystemPath> {
    settings.resolve_workspace_path()
}

/// The section's controls and the drafts they edit.
pub(crate) struct LlmPane {
    /// `None` until the view's model is read (they load together).
    pub(crate) draft: Option<LlmDraft>,
    /// The `llm.toml` Save writes (`AppSettings::llm_path`). `None` in tests
    /// unless a test gives one: a developer's own file must never change
    /// what a test sees.
    pub(crate) path: Option<SystemPath>,
    provider: Entity<ProviderSelect>,
    model: Entity<InputState>,
    base_url: Entity<InputState>,
    /// The masked key field. It holds only what the user typed here.
    key: Entity<InputState>,
    /// The placeholder the key field was last given.
    key_placeholder: &'static str,
    /// The card switch. `None` while it is read.
    retrieval: Option<RetrievalDraft>,
    /// The vault folder `retrieval` belongs to, or is being read for
    /// (`None` inside: no vault).
    retrieval_for: Option<SystemPath>,
    /// A read of the switch after the first, under way.
    retrieval_loading: Option<Task<()>>,
    /// The workspace changed while the switch held an unsaved change: the
    /// next read of the switch says that change was dropped.
    retrieval_dropped: bool,
    /// `llm.toml` was written, but the save that wrote it did not finish
    /// (the card switch or the settings failed after it). The workspace
    /// still owes a reopen, so Ask reads the new file: a later Save or
    /// close of the view gives it.
    pub(crate) reopen_owed: bool,
    /// Where the key line and the override line look up an environment
    /// variable: the process environment, or a test's own.
    env: fn(&str) -> Option<String>,
}

/// The process environment, for the key line and the override line.
fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

impl LlmPane {
    /// The controls over the `llm.toml` at `path` and the card switch of the
    /// vault at `workspace`, and the subscriptions that carry their edits to
    /// the drafts. The view reads both drafts with its model.
    pub(crate) fn new(
        path: Option<SystemPath>,
        workspace: Option<SystemPath>,
        window: &mut Window,
        cx: &mut Context<PreferencesView>,
    ) -> (Self, Vec<Subscription>) {
        let choices: Vec<ProviderChoice> = Provider::ALL.into_iter().map(ProviderChoice).collect();
        let provider = cx.new(|cx| ProviderSelect::new(choices, None, window, cx));
        let model = cx.new(|cx| InputState::new(window, cx).placeholder("Model name"));
        let base_url = cx.new(|cx| InputState::new(window, cx).placeholder(BASE_URL_HINT));
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(KEY_PLACEHOLDER_NEW)
        });
        let subscriptions = vec![
            cx.subscribe(
                &provider,
                |this, _, event: &SelectEvent<Vec<ProviderChoice>>, cx| {
                    if let SelectEvent::Confirm(Some(provider)) = event {
                        let provider = *provider;
                        this.llm_edit(cx, |d| d.set_provider(provider));
                    }
                },
            ),
            cx.subscribe(&model, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    this.llm_edit(cx, |d| d.set_model(&text));
                }
            }),
            cx.subscribe(&base_url, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    this.llm_edit(cx, |d| d.set_base_url(&text));
                }
            }),
            cx.subscribe(&key, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    this.llm_edit(cx, |d| d.set_key_text(&text));
                }
            }),
        ];
        let pane = Self {
            draft: None,
            path,
            provider,
            model,
            base_url,
            key,
            key_placeholder: KEY_PLACEHOLDER_NEW,
            retrieval: None,
            retrieval_for: workspace,
            retrieval_loading: None,
            retrieval_dropped: false,
            reopen_owed: false,
            env: process_env,
        };
        (pane, subscriptions)
    }
}

impl PreferencesView {
    /// The draft is read: the controls show it.
    pub(crate) fn llm_loaded(
        &mut self,
        draft: LlmDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let provider = draft.provider;
        let model = draft.model.clone();
        let base_url = draft.base_url.clone();
        self.llm.draft = Some(draft);
        self.llm.provider.update(cx, |s, cx| {
            s.set_selected_value(&provider, window, cx);
        });
        self.llm
            .model
            .update(cx, |i, cx| i.set_value(model, window, cx));
        self.llm
            .base_url
            .update(cx, |i, cx| i.set_value(base_url, window, cx));
        self.llm_sync_key(window, cx);
    }

    /// Apply `edit` to the draft; the dirty check is worked out again.
    fn llm_edit(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut LlmDraft)) {
        self.dirty.set(None);
        if let Some(draft) = self.llm.draft.as_mut() {
            edit(draft);
        }
        cx.notify();
    }

    /// Whether Save would write for this section: `llm.toml` or the card
    /// switch.
    pub(crate) fn llm_dirty(&self) -> bool {
        self.llm.draft.as_ref().is_some_and(LlmDraft::dirty)
            || self
                .llm
                .retrieval
                .as_ref()
                .is_some_and(RetrievalDraft::dirty)
    }

    /// What Save writes to `llm.toml`: the draft and the file, when the
    /// draft changed and there is a file to write.
    pub(crate) fn llm_save_job(&self) -> Option<(LlmDraft, SystemPath)> {
        let draft = self.llm.draft.clone().filter(LlmDraft::dirty)?;
        Some((draft, self.llm.path.clone()?))
    }

    /// What Save writes to the vault: the card switch, when it changed and
    /// belongs to the vault the window names now.
    pub(crate) fn llm_cards_save_job(&self) -> Option<RetrievalDraft> {
        if self.llm.retrieval_for != self.llm_vault() {
            return None;
        }
        self.llm.retrieval.clone().filter(RetrievalDraft::dirty)
    }

    /// `llm.toml` is written: the draft is the saved one, and the key field
    /// is cleared, since the typed key is the saved key now. The workspace
    /// owes a reopen until the save finishes or the view closes.
    pub(crate) fn llm_saved(
        &mut self,
        draft: LlmDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.llm.reopen_owed = true;
        self.dirty.set(None);
        self.llm.draft = Some(draft);
        self.llm.key.update(cx, |i, cx| i.set_value("", window, cx));
        self.llm_sync_key(window, cx);
        cx.notify();
    }

    /// The card switch is written: the draft is the saved one.
    pub(crate) fn llm_cards_saved(&mut self, draft: RetrievalDraft, cx: &mut Context<Self>) {
        self.dirty.set(None);
        self.llm.retrieval = Some(draft);
        cx.notify();
    }

    /// Whether one of the section's fields has the keyboard (Enter saves
    /// there, Esc cancels).
    pub(crate) fn llm_field_focused(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        [&self.llm.model, &self.llm.base_url, &self.llm.key]
            .into_iter()
            .any(|i| i.read(cx).focus_handle(cx).is_focused(window))
    }

    /// The key field's placeholder follows the draft: it changes after a
    /// save and when the endpoint changes. Called on every frame of the
    /// section, and only sets a placeholder that differs.
    pub(crate) fn llm_sync_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(placeholder) = self.llm.draft.as_ref().map(LlmDraft::key_placeholder) else {
            return;
        };
        if placeholder != self.llm.key_placeholder {
            self.llm.key_placeholder = placeholder;
            self.llm
                .key
                .update(cx, |i, cx| i.set_placeholder(placeholder, window, cx));
        }
    }

    /// "Remove key" marks the saved key for removal and clears a typed key.
    /// "Undo remove" takes the mark back.
    fn llm_toggle_remove_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let removing = self.llm.draft.as_ref().is_some_and(LlmDraft::removing_key);
        if removing {
            self.llm_edit(cx, LlmDraft::undo_remove_key);
        } else {
            self.llm_edit(cx, LlmDraft::remove_key);
            // An empty field keeps the mark (`set_key_text`).
            self.llm.key.update(cx, |i, cx| i.set_value("", window, cx));
        }
    }

    // ---- the card switch ----------------------------------------------------

    /// The vault folder the window names now.
    fn llm_vault(&self) -> Option<SystemPath> {
        named_vault(&self.settings.read().unwrap_or_else(|e| e.into_inner()))
    }

    /// A read of the card switch landed. Dropped when the window names
    /// another vault now, or another read was asked for since.
    pub(crate) fn llm_retrieval_loaded(&mut self, read: RetrievalRead, cx: &mut Context<Self>) {
        let (ran_on, draft) = read;
        if ran_on != self.llm.retrieval_for || ran_on != self.llm_vault() {
            return;
        }
        self.llm.retrieval_loading = None;
        let mut draft = draft;
        draft.set_dropped_edit(std::mem::take(&mut self.llm.retrieval_dropped));
        self.llm.retrieval = Some(draft);
        self.dirty.set(None);
        cx.notify();
    }

    /// The window may name another vault than the switch was read for (a
    /// workspace change): read the new one, off the UI thread. An unsaved
    /// edit of the old vault's switch is dropped, and the new read says so.
    /// Called on every frame of the section.
    pub(crate) fn llm_follow_vault(&mut self, cx: &mut Context<Self>) {
        let now = self.llm_vault();
        if now == self.llm.retrieval_for {
            return;
        }
        // A change in a read still under way (`retrieval` is `None`) was
        // already counted.
        if let Some(old) = self.llm.retrieval.as_ref() {
            self.llm.retrieval_dropped = old.dirty();
        }
        self.dirty.set(None);
        self.llm.retrieval = None;
        self.llm.retrieval_for = now.clone();
        let task = cx.spawn(async move |this, cx| {
            let ran_on = now.clone();
            let read = blocking(move || read_retrieval(now))
                .await
                .unwrap_or_else(|e| {
                    let mut draft = RetrievalDraft::load_for(None);
                    draft.load_error = Some(e);
                    (ran_on, draft)
                });
            this.update(cx, |view, cx| view.llm_retrieval_loaded(read, cx))
                .ok();
        });
        self.llm.retrieval_loading = Some(task);
        cx.notify();
    }

    /// The checkbox: edits the switch's draft.
    fn llm_set_write_cards(&mut self, on: bool, cx: &mut Context<Self>) {
        self.dirty.set(None);
        if let Some(draft) = self.llm.retrieval.as_mut() {
            draft.set_write_cards(on);
        }
        cx.notify();
    }

    // ---- reading (the tests) ----------------------------------------------

    /// The draft, for a test.
    #[cfg(test)]
    pub(crate) fn llm_draft(&self) -> Option<&LlmDraft> {
        self.llm.draft.as_ref()
    }

    /// The card switch's draft, for a test.
    #[cfg(test)]
    pub(crate) fn llm_retrieval(&self) -> Option<&RetrievalDraft> {
        self.llm.retrieval.as_ref()
    }

    /// Point Save at `path` and read the draft from it, for a test.
    #[cfg(test)]
    pub(crate) fn set_llm_path(
        &mut self,
        path: SystemPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.llm.path = Some(path);
        let draft = LlmDraft::load_from(self.llm.path.as_ref());
        self.dirty.set(None);
        self.llm_loaded(draft, window, cx);
    }

    /// The model field, for a test.
    #[cfg(test)]
    pub(crate) fn llm_model_input(&self) -> &Entity<InputState> {
        &self.llm.model
    }

    /// Look environment variables up in `env` instead of the process
    /// environment, for a test.
    #[cfg(test)]
    pub(crate) fn set_llm_env(&mut self, env: fn(&str) -> Option<String>) {
        self.llm.env = env;
    }

    /// The key field, for a test.
    #[cfg(test)]
    pub(crate) fn llm_key_input(&self) -> &Entity<InputState> {
        &self.llm.key
    }

    /// The provider dropdown, for a test.
    #[cfg(test)]
    pub(crate) fn llm_provider_select(&self) -> &Entity<ProviderSelect> {
        &self.llm.provider
    }

    // ---- drawing ------------------------------------------------------------

    pub(crate) fn render_llm(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = theme::current(cx);
        let t = &*theme;
        let Some(draft) = self.llm.draft.as_ref() else {
            return note("Reading the AI provider…", t).into_any_element();
        };
        let cards = self.render_cards(cx);
        if let Some(error) = draft.load_error.clone() {
            return div()
                .flex()
                .flex_col()
                .gap_6()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .id(LLM_ERROR_ID)
                                .test_support()
                                .role(Role::Label)
                                .aria_label(error.clone())
                                .text_sm()
                                .text_color(theme::error(t))
                                .child(error),
                        )
                        .child(note(
                            "Fix the file by hand (it may hold your key), or delete it and run `kimun llm set`.",
                            t,
                        )),
                )
                .child(cards)
                .into_any_element();
        }
        let saving = self.saving.is_some();
        let input = |state: &Entity<InputState>, id: &'static str, name: &'static str| {
            Input::new(state)
                .id(id)
                .aria_label(name)
                .disabled(saving)
                .bg(theme::background(t))
                .border_color(theme::divider(t))
                .text_color(theme::foreground(t))
        };
        let provider = div().w(rems(18.)).child(
            Select::new(&self.llm.provider)
                .id(LLM_PROVIDER_ID)
                .accessibility_label("AI provider")
                .disabled(saving),
        );
        let model = input(&self.llm.model, LLM_MODEL_ID, "Model");
        // The label is a constant: it never holds what was typed.
        let key = input(&self.llm.key, LLM_KEY_INPUT_ID, KEY_LABEL).mask_toggle();
        let key_hint = draft.key_hint().map(|hint| help(LLM_KEY_HINT_ID, hint, t));
        let key_line: SharedString = draft.key_line_with(&self.llm.env).into();
        let removing = draft.removing_key();
        let remove = (draft.has_saved_key() || removing).then(|| {
            Button::new(LLM_REMOVE_KEY_ID)
                .small()
                .outline()
                .label(if removing {
                    UNDO_REMOVE_KEY_LABEL
                } else {
                    REMOVE_KEY_LABEL
                })
                .disabled(saving)
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.llm_toggle_remove_key(window, cx)
                }))
        });
        let override_line = draft.override_line_with(&self.llm.env).map(|line| {
            let line: SharedString = line.into();
            div()
                .id(LLM_OVERRIDE_ID)
                .test_support()
                .role(Role::Label)
                .aria_label(line.clone())
                .child(note(line, t))
        });
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(field("Provider", provider, None::<AnyElement>, t))
            .child(field(
                "Model",
                model,
                [note("The model name as the provider spells it.", t)],
                t,
            ))
            .when(draft.shows_base_url(), |col| {
                col.child(field(
                    "Base URL",
                    input(&self.llm.base_url, LLM_BASE_URL_ID, "Base URL"),
                    [note(
                        "Optional. The address of an OpenAI-compatible server, such as \
                         Ollama. A local server needs no key.",
                        t,
                    )],
                    t,
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(field(KEY_LABEL, key, key_hint, t))
                    .child(
                        button_row()
                            .child(
                                div()
                                    .id(LLM_KEY_ID)
                                    .test_support()
                                    .role(Role::Label)
                                    .aria_label(key_line.clone())
                                    .text_sm()
                                    .text_color(theme::foreground(t))
                                    .child(key_line),
                            )
                            .children(remove),
                    )
                    .children(override_line),
            )
            .child(note(
                "Ask uses this provider when it is set. Saving a change to the provider, \
                 the model, the base URL or the key reopens the workspace so Ask picks it \
                 up. The open note is saved first.",
                t,
            ))
            .child(cards)
            .into_any_element()
    }

    /// The card checkbox, its hint, and why it is disabled when it is. While
    /// the switch is read, the checkbox shows checked (the default) and
    /// disabled.
    fn render_cards(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = theme::current(cx);
        let t = &*theme;
        let retrieval = self.llm.retrieval.as_ref();
        let checked = retrieval.is_none_or(RetrievalDraft::write_cards);
        let enabled = retrieval.is_some_and(RetrievalDraft::enabled);
        let reason = retrieval.and_then(|r| {
            let text: SharedString = r.disabled_reason()?.to_string().into();
            let color = if r.load_error.is_some() {
                theme::error(t)
            } else {
                theme::muted(t)
            };
            Some(
                div()
                    .id(LLM_CARDS_REASON_ID)
                    .test_support()
                    .role(Role::Label)
                    .aria_label(text.clone())
                    .text_xs()
                    .text_color(color)
                    .child(text),
            )
        });
        let checkbox = Checkbox::new(LLM_CARDS_ID)
            .label(WRITE_CARDS_LABEL)
            .checked(checked)
            .disabled(self.saving.is_some() || !enabled)
            .on_click(
                cx.listener(|this, checked: &bool, _, cx| this.llm_set_write_cards(*checked, cx)),
            );
        let notice = retrieval.and_then(RetrievalDraft::notice).map(|text| {
            div()
                .id(LLM_CARDS_NOTICE_ID)
                .test_support()
                .role(Role::Label)
                .aria_label(text)
                .text_xs()
                .text_color(theme::muted(t))
                .child(text)
        });
        let mut helps = vec![help(LLM_CARDS_HINT_ID, WRITE_CARDS_HINT, t).into_any_element()];
        helps.extend(reason.map(IntoElement::into_any_element));
        helps.extend(notice.map(IntoElement::into_any_element));
        unheaded_field(checkbox, helps).into_any_element()
    }
}
