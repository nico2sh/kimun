//! Preferences > **AI provider**: the provider Ask uses without a server,
//! kept in `llm.toml` next to the config file (the logic `LlmDraft`).
//!
//! It edits a draft like Server does: a provider dropdown, a model field and,
//! for `openai` only, a base URL field (an OpenAI-compatible server such as
//! Ollama). The draft counts in the view's dirty check, and Save writes
//! `llm.toml` first (off the UI thread, the file's key kept), then the
//! settings. A changed provider reopens the workspace, so Ask reads the new
//! file, as a changed server address does.
//!
//! The key is never shown or edited here: one line says where it comes from
//! (`key: from file`, `key: from ANTHROPIC_API_KEY`, `key: not set`) and
//! names `kimun llm key`. A file that cannot be read is shown with its error
//! and never written over, since it may hold the key.

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, rems,
};
use kimun_core::system::SystemPath;
use kimun_notes::agent::llm::Provider;
use kimun_notes::logic::preferences::{BASE_URL_HINT, LlmDraft};

use super::{PreferencesView, field, note};
use crate::theme;

/// The provider dropdown, the two fields and the key line.
pub(crate) const LLM_PROVIDER_ID: &str = "preferences-llm-provider";
pub(crate) const LLM_MODEL_ID: &str = "preferences-llm-model";
pub(crate) const LLM_BASE_URL_ID: &str = "preferences-llm-base-url";
pub(crate) const LLM_KEY_ID: &str = "preferences-llm-key";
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

/// The section's controls and the draft they edit.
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
}

impl LlmPane {
    /// The controls over the `llm.toml` at `path`, and the subscriptions
    /// that carry their edits to the draft.
    pub(crate) fn new(
        path: Option<SystemPath>,
        window: &mut Window,
        cx: &mut Context<PreferencesView>,
    ) -> (Self, Vec<Subscription>) {
        let choices: Vec<ProviderChoice> = Provider::ALL.into_iter().map(ProviderChoice).collect();
        let provider = cx.new(|cx| ProviderSelect::new(choices, None, window, cx));
        let model = cx.new(|cx| InputState::new(window, cx).placeholder("Model name"));
        let base_url = cx.new(|cx| InputState::new(window, cx).placeholder(BASE_URL_HINT));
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
        ];
        let pane = Self {
            draft: None,
            path,
            provider,
            model,
            base_url,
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
    }

    /// Apply `edit` to the draft; the dirty check is worked out again.
    fn llm_edit(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut LlmDraft)) {
        self.dirty.set(None);
        if let Some(draft) = self.llm.draft.as_mut() {
            edit(draft);
        }
        cx.notify();
    }

    /// Whether the draft would write `llm.toml`.
    pub(crate) fn llm_dirty(&self) -> bool {
        self.llm.draft.as_ref().is_some_and(LlmDraft::dirty)
    }

    /// What Save writes for this section: the draft and the file, when the
    /// draft changed and there is a file to write.
    pub(crate) fn llm_save_job(&self) -> Option<(LlmDraft, SystemPath)> {
        let draft = self.llm.draft.clone().filter(LlmDraft::dirty)?;
        Some((draft, self.llm.path.clone()?))
    }

    /// Whether one of the section's fields has the keyboard (Enter saves
    /// there, Esc cancels).
    pub(crate) fn llm_field_focused(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        [&self.llm.model, &self.llm.base_url]
            .into_iter()
            .any(|i| i.read(cx).focus_handle(cx).is_focused(window))
    }

    /// The draft, for a test.
    #[cfg(test)]
    pub(crate) fn llm_draft(&self) -> Option<&LlmDraft> {
        self.llm.draft.as_ref()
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

    /// The provider dropdown, for a test.
    #[cfg(test)]
    pub(crate) fn llm_provider_select(&self) -> &Entity<ProviderSelect> {
        &self.llm.provider
    }

    pub(crate) fn render_llm(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = theme::current(cx);
        let t = &*theme;
        let Some(draft) = self.llm.draft.as_ref() else {
            return note("Reading the AI provider…", t).into_any_element();
        };
        if let Some(error) = draft.load_error.clone() {
            return div()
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
                ))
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
        let key_line: SharedString = draft.key_line().into();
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
                    .id(LLM_KEY_ID)
                    .test_support()
                    .role(Role::Label)
                    .aria_label(key_line.clone())
                    .text_sm()
                    .text_color(theme::foreground(t))
                    .child(key_line),
            )
            .child(note(
                "Ask uses this provider when it is set. Saving a change reopens the \
                 workspace so Ask picks it up; the open note is saved first.",
                t,
            ))
            .into_any_element()
    }
}
