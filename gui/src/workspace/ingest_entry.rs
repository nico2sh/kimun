//! **Ingest a source** (`AskStep::Ingest`: Ask's `Ingest` button, leader
//! `a i`, the palette): one input over a list of the vault's notes. The list
//! is the note picker ([`PickerKind::Ingest`](super::picker::PickerKind)), so
//! it filters, steps and clicks as the Finder does; it never offers `Create:`.
//!
//! Enter reads the input first. A blank input does nothing. A URL is ingested
//! as typed. Anything else ingests the highlighted note. What counts as a URL
//! is the terminal app's own rule ([`parse_ingest`]), so a typed `ingest <x>`
//! and this input never disagree.
//!
//! The modal closes when the run starts, and the Ask view takes the keyboard.

use std::sync::Arc;

use gpui_kit::{Context, Window};
use kimun_core::nfs::VaultPath;
use kimun_notes::ask::ingest::{IngestArg, parse_ingest};
use kimun_notes::logic::pickers::FileFinderProvider;

use super::Workspace;
use super::ask::AskThen;
use super::modal;
use super::picker::PickerKind;

/// The input's placeholder and accessible name.
pub(crate) const INGEST_PLACEHOLDER: &str = "Paste a URL, or pick a note to ingest";

/// What Enter asks for, from the text of the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IngestChoice {
    /// A blank input: nothing is chosen.
    Nothing,
    /// The input is a URL: ingest it.
    Url(IngestArg),
    /// Anything else: ingest the highlighted note.
    Pick,
}

/// Decide what the text of the input asks for.
pub(crate) fn ingest_choice(text: &str) -> IngestChoice {
    let text = text.trim();
    if text.is_empty() {
        return IngestChoice::Nothing;
    }
    match parse_ingest(&format!("ingest {text}")) {
        Some(arg @ IngestArg::Url(_)) => IngestChoice::Url(arg),
        _ => IngestChoice::Pick,
    }
}

impl Workspace {
    /// Open the chooser (`AskStep::Ingest`). Refused while a modal is open;
    /// says so without a workspace.
    pub(crate) fn open_ingest_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if modal::dialog_open(window, cx) {
            return;
        }
        let Some(vault) = self.vault_or_flash(cx) else {
            return;
        };
        let source = Arc::new(FileFinderProvider::notes_only(vault));
        if let Some(picker) = self.open_picker(
            PickerKind::Ingest,
            source,
            Some("Ingest a source".to_string()),
            None,
            String::new(),
            window,
            cx,
        ) {
            self.picker = Some(picker.downgrade());
        }
    }

    /// A note was picked: ingest it.
    pub(crate) fn ingest_note(
        &mut self,
        path: VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ingest_start(IngestArg::Note(path), window, cx);
    }

    /// Close the chooser, show the Ask view with the keyboard, and start the
    /// run there.
    pub(crate) fn ingest_start(
        &mut self,
        arg: IngestArg,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_modal(window, cx);
        self.enter_ask(AskThen::Composer, window, cx);
        if let Some(view) = self.ask.clone() {
            view.update(cx, |view, cx| view.ingest(arg, cx));
        }
    }
}
