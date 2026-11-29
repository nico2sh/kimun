//! The rules of the clip prompt, shared by every frontend: the address field,
//! the clipboard suggestion, the destination toggle, and the messages after a
//! clip. It names no UI crate.

use std::sync::Arc;

use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;

use crate::cli::commands::wiki::thin_page_warning;
use url::Url;

use crate::clip::{
    ClipDestination, ClipError, ClipFailure, ClipResult, FetchPolicy, check_url, clip_for_app,
};
use crate::logic::message::{AppMessage, AppTx, FileOp};

/// The caption of the address field, in words. The terminal app draws it in
/// capitals (`WEB ADDRESS`), as its other captions are.
pub const ADDRESS_LABEL: &str = "Web address";

/// The longest clipboard text that is offered as an address.
const MAX_SUGGESTION_CHARS: usize = 2048;

/// The clipboard text as an address to offer, or `None`. It must be one https
/// address with a host and no whitespace inside.
pub fn suggest_address(clipboard: &str) -> Option<String> {
    let text = clipboard.trim();
    if text.is_empty() || text.chars().count() > MAX_SUGGESTION_CHARS {
        return None;
    }
    if text.chars().any(char::is_whitespace) {
        return None;
    }
    let rest = text.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return None;
    }
    Some(text.to_string())
}

/// What the prompt asks the app to clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipRequest {
    pub address: String,
    pub destination: ClipDestination,
}

/// The state of the clip prompt.
#[derive(Debug, Clone)]
pub struct ClipPrompt {
    /// The address the user typed.
    pub field: String,
    /// An address found on the clipboard, offered to the user.
    pub suggestion: Option<String>,
    wiki_declared: bool,
    to_source: bool,
    folder: VaultPath,
}

impl ClipPrompt {
    /// A prompt for a vault. `folder` is the absolute folder for a plain note.
    /// A vault with a wiki declaration starts on a source. Any other vault
    /// can only make plain notes.
    pub fn new(wiki_declared: bool, folder: VaultPath) -> Self {
        Self {
            field: String::new(),
            suggestion: None,
            wiki_declared,
            to_source: wiki_declared,
            folder,
        }
    }

    pub fn set_clipboard(&mut self, text: Option<&str>) {
        self.suggestion = text.and_then(suggest_address);
    }

    /// Put the suggested address in the field.
    pub fn accept_suggestion(&mut self) {
        if let Some(address) = self.suggestion.take() {
            self.field = address;
        }
    }

    /// Switch between a source and a plain note. It does nothing when the
    /// vault has no wiki declaration.
    pub fn toggle_destination(&mut self) {
        if self.wiki_declared {
            self.to_source = !self.to_source;
        }
    }

    /// Choose where the clip goes: a source (`true`) or a plain note. It does
    /// nothing when the vault has no wiki declaration. Choosing the current
    /// destination changes nothing.
    pub fn choose_source(&mut self, source: bool) {
        if self.wiki_declared {
            self.to_source = source;
        }
    }

    pub fn set_folder(&mut self, folder: VaultPath) {
        self.folder = folder;
    }

    pub fn destination(&self) -> ClipDestination {
        if self.to_source {
            ClipDestination::Source
        } else {
            ClipDestination::Note {
                folder: self.folder.clone(),
            }
        }
    }

    /// True when the vault has a wiki declaration, so a choice exists.
    pub fn can_toggle(&self) -> bool {
        self.wiki_declared
    }

    /// True when the field has something other than blanks.
    pub fn has_address(&self) -> bool {
        !self.field.trim().is_empty()
    }

    /// What Enter does with the typed address. An empty field does nothing.
    /// A bad address is refused with its reason, before any request: the
    /// check is the one the fetch makes (`check_url` with the strict
    /// policy) and runs no network lookup.
    pub fn submit(&self) -> Submit {
        let address = self.field.trim();
        if address.is_empty() {
            return Submit::Empty;
        }
        let checked = Url::parse(address)
            .map_err(|e| ClipError::BadUrl(e.to_string()))
            .and_then(|url| check_url(&url, &FetchPolicy::strict()));
        match checked {
            Ok(()) => Submit::Ready(ClipRequest {
                address: address.to_string(),
                destination: self.destination(),
            }),
            Err(error) => Submit::Refused(error.to_string()),
        }
    }
}

/// What Enter does with the address field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Submit {
    /// The field is empty: nothing happens.
    Empty,
    /// The address is bad. The text is the reason, for the prompt.
    Refused(String),
    /// Start this clip.
    Ready(ClipRequest),
}

/// The text to show after a clip.
pub fn result_message(result: &Result<ClipResult, ClipFailure>) -> String {
    message(result, false)
}

/// The text to show after a clip in the terminal app. A saved page also
/// names its note path, because the terminal has no Open action.
pub fn terminal_message(result: &Result<ClipResult, ClipFailure>) -> String {
    message(result, true)
}

fn message(result: &Result<ClipResult, ClipFailure>, name_path: bool) -> String {
    match result {
        Ok(ClipResult::Saved(outcome)) => {
            let unit = if outcome.words == 1 { "word" } else { "words" };
            let mut text = if name_path {
                format!(
                    "Saved {} as {} ({} {unit}).",
                    outcome.title,
                    outcome.path.to_bare_string(),
                    outcome.words
                )
            } else {
                format!("Saved {} ({} {unit}).", outcome.title, outcome.words)
            };
            if outcome.is_thin() {
                text.push(' ');
                text.push_str(&thin_page_warning(outcome.words));
            }
            text
        }
        Ok(ClipResult::AlreadyClipped(path)) => {
            format!("Already clipped as {}", path.to_bare_string())
        }
        Err(failure) => {
            let mut text = failure.to_string();
            if matches!(
                failure,
                ClipFailure::Clip(
                    ClipError::Status(401) | ClipError::Status(403) | ClipError::NoContent
                )
            ) {
                text.push_str(" You can paste the text of the page into a new note.");
            }
            text
        }
    }
}

/// True when the app should open the clipped page: the clip went to a plain
/// note and saved it. A source stays closed, and an address that was already
/// clipped opens nothing.
pub fn should_open(destination: &ClipDestination, result: &ClipResult) -> bool {
    matches!(destination, ClipDestination::Note { .. }) && matches!(result, ClipResult::Saved(_))
}

/// Run a clip request in the background, for any frontend. It flashes
/// "Clipping HOST…" at once, then flashes [`result_message`] and, when
/// [`should_open`] says so, asks the app to open the saved note. It uses the
/// strict fetch policy and has no override.
pub fn start_clip(vault: Arc<NoteVault>, request: ClipRequest, tx: &AppTx) {
    let host = crate::clip::host_of(&request.address).unwrap_or_else(|| request.address.clone());
    tx.send(AppMessage::FlashMessage(format!("Clipping {host}…")))
        .ok();
    let tx = tx.clone();
    tokio::spawn(async move {
        let result = clip_for_app(
            &vault,
            &request.address,
            &FetchPolicy::strict(),
            &request.destination,
        )
        .await;
        finish_clip(&request.destination, &result, &tx);
    });
}

/// Report a finished clip: flash the message, tell FILES about a new note
/// (the quick note does the same), and open a saved plain note.
fn finish_clip(
    destination: &ClipDestination,
    result: &Result<ClipResult, ClipFailure>,
    tx: &AppTx,
) {
    tx.send(AppMessage::FlashMessage(terminal_message(result)))
        .ok();
    if let Ok(ClipResult::Saved(outcome)) = result {
        tx.send(AppMessage::FileOp(FileOp::Created(outcome.path.clone())))
            .ok();
        if let Ok(saved) = result
            && should_open(destination, saved)
        {
            tx.send(AppMessage::open(outcome.path.clone())).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{ClipOutcome, THIN_PAGE_WORDS};
    use crate::logic::message::FileOp;

    fn folder() -> VaultPath {
        VaultPath::new("/notes")
    }

    #[test]
    fn choosing_a_destination_sets_it_and_never_toggles() {
        let mut declared = ClipPrompt::new(true, folder());
        declared.choose_source(false);
        assert!(matches!(
            declared.destination(),
            ClipDestination::Note { .. }
        ));
        declared.choose_source(false);
        assert!(matches!(
            declared.destination(),
            ClipDestination::Note { .. }
        ));
        declared.choose_source(true);
        declared.choose_source(true);
        assert_eq!(declared.destination(), ClipDestination::Source);
        let mut plain = ClipPrompt::new(false, folder());
        plain.choose_source(true);
        assert!(matches!(plain.destination(), ClipDestination::Note { .. }));
    }

    #[test]
    fn the_address_caption_is_one_phrase_for_both_apps() {
        assert_eq!(ADDRESS_LABEL, "Web address");
    }

    #[test]
    fn suggest_address_accepts_one_https_address_and_trims_it() {
        assert_eq!(
            suggest_address("https://example.com/a").as_deref(),
            Some("https://example.com/a")
        );
        assert_eq!(
            suggest_address("  https://example.com/a\n").as_deref(),
            Some("https://example.com/a")
        );
    }

    #[test]
    fn suggest_address_rejects_everything_else() {
        for text in [
            "http://x.com",
            "two words",
            "https://a.com\nhttps://b.com",
            "example.com",
            "",
            "https://",
            "https:///path",
        ] {
            assert_eq!(suggest_address(text), None, "{text:?}");
        }
        assert_eq!(suggest_address(&"a".repeat(5000)), None);
        assert_eq!(
            suggest_address(&format!("https://a.com/{}", "a".repeat(5000))),
            None
        );
    }

    #[test]
    fn a_vault_without_a_declaration_cannot_toggle_and_defaults_to_a_plain_note() {
        let mut prompt = ClipPrompt::new(false, folder());
        assert!(!prompt.can_toggle());
        let plain = ClipDestination::Note { folder: folder() };
        assert_eq!(prompt.destination(), plain);
        prompt.toggle_destination();
        assert_eq!(prompt.destination(), plain);
    }

    #[test]
    fn a_wiki_vault_defaults_to_source_and_the_toggle_switches_to_a_plain_note_and_back() {
        let mut prompt = ClipPrompt::new(true, folder());
        assert!(prompt.can_toggle());
        assert_eq!(prompt.destination(), ClipDestination::Source);
        prompt.toggle_destination();
        assert_eq!(
            prompt.destination(),
            ClipDestination::Note { folder: folder() }
        );
        prompt.set_folder(VaultPath::new("/other"));
        assert_eq!(
            prompt.destination(),
            ClipDestination::Note {
                folder: VaultPath::new("/other")
            }
        );
        prompt.toggle_destination();
        assert_eq!(prompt.destination(), ClipDestination::Source);
    }

    #[test]
    fn the_field_starts_empty_and_accept_suggestion_fills_it() {
        let mut prompt = ClipPrompt::new(false, folder());
        assert_eq!(prompt.field, "");
        assert_eq!(prompt.suggestion, None);
        prompt.set_clipboard(Some("not an address"));
        assert_eq!(prompt.suggestion, None);
        prompt.set_clipboard(Some(" https://example.com/a "));
        assert_eq!(prompt.suggestion.as_deref(), Some("https://example.com/a"));
        prompt.accept_suggestion();
        assert_eq!(prompt.field, "https://example.com/a");
    }

    #[test]
    fn submit_on_an_empty_field_is_empty() {
        let mut prompt = ClipPrompt::new(false, folder());
        assert_eq!(prompt.submit(), Submit::Empty);
        prompt.field = "   ".into();
        assert_eq!(prompt.submit(), Submit::Empty);
    }

    #[test]
    fn submit_refuses_a_bad_address_with_the_reason() {
        let mut prompt = ClipPrompt::new(true, folder());
        for (text, error) in [
            (
                "http://example.com/a",
                ClipError::NotHttps("http://example.com/a".into()),
            ),
            (
                "https://127.0.0.1/x",
                ClipError::PrivateAddress("127.0.0.1".into()),
            ),
        ] {
            prompt.field = text.into();
            assert_eq!(
                prompt.submit(),
                Submit::Refused(error.to_string()),
                "{text}"
            );
        }
        prompt.field = "not an address".into();
        let Submit::Refused(reason) = prompt.submit() else {
            panic!("a bad address must be refused");
        };
        assert!(
            reason.starts_with("This is not a usable web address"),
            "{reason}"
        );
    }

    #[test]
    fn submit_trims_the_field() {
        let mut prompt = ClipPrompt::new(true, folder());
        prompt.field = "  https://example.com/a \n".into();
        assert_eq!(
            prompt.submit(),
            Submit::Ready(ClipRequest {
                address: "https://example.com/a".into(),
                destination: ClipDestination::Source,
            })
        );
    }

    fn saved(words: usize) -> Result<ClipResult, ClipFailure> {
        Ok(ClipResult::Saved(ClipOutcome {
            path: VaultPath::new("/notes/a-page"),
            title: "A page".into(),
            words,
        }))
    }

    #[test]
    fn result_message_shows_the_title_and_word_count_of_a_plain_note() {
        let text = result_message(&saved(250));
        assert_eq!(text, "Saved A page (250 words).");
        assert!(
            result_message(&saved(THIN_PAGE_WORDS + 1))
                .find("Warning")
                .is_none()
        );
    }

    #[test]
    fn terminal_message_names_the_note_path() {
        assert_eq!(
            terminal_message(&saved(250)),
            "Saved A page as /notes/a-page (250 words)."
        );
        assert!(terminal_message(&saved(1)).contains("(1 word)"));
    }

    #[test]
    fn result_message_adds_the_thin_page_warning() {
        let text = terminal_message(&saved(8));
        assert!(
            text.starts_with("Saved A page as /notes/a-page (8 words)."),
            "{text}"
        );
        assert!(text.ends_with(&thin_page_warning(8)), "{text}");
        assert!(text.contains("login page or a block page"), "{text}");
    }

    #[test]
    fn result_message_for_already_clipped_reads_already_clipped_as_path() {
        let result = Ok(ClipResult::AlreadyClipped(VaultPath::new("/notes/a-page")));
        assert_eq!(result_message(&result), "Already clipped as /notes/a-page");
    }

    #[test]
    fn result_message_shows_the_clip_error_display_text() {
        let error = ClipError::NotHttps("http://x.com".into());
        let expected = error.to_string();
        let text = result_message(&Err(ClipFailure::Clip(error)));
        assert_eq!(text, expected);
    }

    #[test]
    fn result_message_for_status_401_suggests_pasting_the_text_into_a_new_note() {
        let error = ClipError::Status(401);
        let shown = error.to_string();
        let text = result_message(&Err(ClipFailure::Clip(error)));
        assert!(text.starts_with(&shown), "{text}");
        assert!(text.contains("paste the text"), "{text}");
        assert!(text.contains("new note"), "{text}");
        let other = result_message(&Err(ClipFailure::Clip(ClipError::Status(404))));
        assert!(!other.contains("paste"), "{other}");
    }

    #[test]
    fn result_message_suggests_pasting_for_403_and_a_page_with_no_content() {
        for error in [ClipError::Status(403), ClipError::NoContent] {
            let shown = error.to_string();
            let text = result_message(&Err(ClipFailure::Clip(error)));
            assert!(text.starts_with(&shown), "{text}");
            assert!(text.contains("paste the text"), "{text}");
        }
    }

    fn drain(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>) -> Vec<AppMessage> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    #[test]
    fn a_saved_clip_tells_files_about_the_new_note() {
        for destination in [
            ClipDestination::Source,
            ClipDestination::Note { folder: folder() },
        ] {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            finish_clip(&destination, &saved(250), &tx);
            let created = drain(&mut rx).into_iter().any(|m| {
                matches!(
                    m,
                    AppMessage::FileOp(FileOp::Created(p)) if p == VaultPath::new("/notes/a-page")
                )
            });
            assert!(created, "{destination:?}");
        }
    }

    #[test]
    fn a_clip_that_saved_nothing_does_not_tell_files() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let already = Ok(ClipResult::AlreadyClipped(VaultPath::new("/notes/a")));
        finish_clip(&ClipDestination::Source, &already, &tx);
        finish_clip(
            &ClipDestination::Source,
            &Err(ClipFailure::Clip(ClipError::Timeout)),
            &tx,
        );
        assert!(
            !drain(&mut rx)
                .iter()
                .any(|m| matches!(m, AppMessage::FileOp(_)))
        );
    }

    #[test]
    fn should_open_only_for_a_saved_plain_note() {
        let ClipResult::Saved(outcome) = saved(250).unwrap() else {
            unreachable!()
        };
        let saved = ClipResult::Saved(outcome);
        let already = ClipResult::AlreadyClipped(VaultPath::new("/notes/a"));
        let note = ClipDestination::Note { folder: folder() };
        assert!(should_open(&note, &saved));
        assert!(!should_open(&note, &already));
        assert!(!should_open(&ClipDestination::Source, &saved));
        assert!(!should_open(&ClipDestination::Source, &already));
    }
}
