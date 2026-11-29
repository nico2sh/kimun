//! The rules of the clip prompt, shared by every frontend: the address field,
//! the clipboard suggestion, the destination toggle, and the messages after a
//! clip. It names no UI crate.

use std::sync::Arc;

use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;

use url::Url;

use crate::clip::{
    ClipDestination, ClipError, ClipFailure, ClipResult, FetchPolicy, check_url, clip_for_app,
    thin_page_warning,
};
use crate::logic::message::{AppMessage, AppTx, FileOp};

/// The caption of the address field, in words. The terminal app draws it in
/// capitals (`WEB ADDRESS`), as its other captions are.
pub const ADDRESS_LABEL: &str = "Web address";

/// The words before the suggested address, and after it.
pub const SUGGESTION_LEAD: &str = "Paste from clipboard: ";
pub const SUGGESTION_TAIL: &str = " (Tab)";

/// The two destinations, as the dialogs name them.
pub const WIKI_SOURCE_LABEL: &str = "Wiki source";
pub const PLAIN_NOTE_LABEL: &str = "Plain note";

/// The words before the folder of a plain note.
pub const FOLDER_LEAD: &str = "Saving in: ";

/// What a clip that stopped without an answer (its task panicked) says.
pub const CLIP_STOPPED: &str = "The clip stopped with an error.";

/// The suggestion line: `Paste from clipboard: ADDRESS (Tab)`.
pub fn suggestion_line(address: &str) -> String {
    format!("{SUGGESTION_LEAD}{address}{SUGGESTION_TAIL}")
}

/// The folder line: `Saving in: FOLDER`.
pub fn folder_line(folder: &str) -> String {
    format!("{FOLDER_LEAD}{folder}")
}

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
    /// Whether the vault has a wiki declaration; `None` until it is known.
    declared: Option<bool>,
    /// Why the declaration could not be read, for the error line.
    declaration_problem: Option<String>,
    to_source: bool,
    folder: VaultPath,
}

impl ClipPrompt {
    /// A prompt for a vault whose wiki declaration is not read yet.
    /// `folder` is the absolute folder for a plain note. Until
    /// [`Self::set_declared`] is called the prompt is not [`Self::ready`] and
    /// can only make plain notes.
    pub fn new(folder: VaultPath) -> Self {
        Self {
            field: String::new(),
            suggestion: None,
            declared: None,
            declaration_problem: None,
            to_source: false,
            folder,
        }
    }

    /// The vault's declaration was read. A vault with one starts on a source;
    /// any other can only make plain notes. The field, the suggestion and
    /// the folder stay.
    pub fn set_declared(&mut self, wiki_declared: bool) {
        self.declared = Some(wiki_declared);
        self.declaration_problem = None;
        self.to_source = wiki_declared;
    }

    /// The declaration could not be read. `message` is the vault's own
    /// words. The prompt is ready for a plain note and offers no source.
    pub fn set_declaration_problem(&mut self, message: String) {
        self.set_declared(false);
        self.declaration_problem = Some(message);
    }

    /// Why the declaration could not be read, when it could not.
    pub fn declaration_problem(&self) -> Option<&str> {
        self.declaration_problem.as_deref()
    }

    /// True once the declaration is known, so the destination is.
    pub fn ready(&self) -> bool {
        self.declared.is_some()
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
        if self.can_toggle() {
            self.to_source = !self.to_source;
        }
    }

    /// Choose where the clip goes: a source (`true`) or a plain note. It does
    /// nothing when the vault has no wiki declaration. Choosing the current
    /// destination changes nothing.
    pub fn choose_source(&mut self, source: bool) {
        if self.can_toggle() {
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
        self.declared == Some(true)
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

/// The text to show after a clip, the same in both apps. A saved page is
/// named by its note path, because the terminal has no Open action.
pub fn result_message(result: &Result<ClipResult, ClipFailure>) -> String {
    match result {
        Ok(ClipResult::Saved(outcome)) => {
            let unit = if outcome.words == 1 { "word" } else { "words" };
            let mut text = format!(
                "Saved {} ({} {unit}).",
                outcome.path.to_bare_string(),
                outcome.words
            );
            if outcome.is_thin() {
                text.push(' ');
                text.push_str(&thin_page_warning(outcome.words));
            }
            text
        }
        Ok(ClipResult::AlreadyClipped(path)) => {
            format!("Already clipped as {}.", path.to_bare_string())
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

/// Read the vault's wiki declaration for the prompt: whether it has one, or
/// the vault's own words when the declaration is broken.
pub async fn read_declaration(vault: &NoteVault) -> Result<bool, String> {
    match vault.wiki_declaration().await {
        Ok(declaration) => Ok(declaration.is_some()),
        Err(error) => Err(ClipFailure::from(error).to_string()),
    }
}

impl ClipPrompt {
    /// Apply what [`read_declaration`] found.
    pub fn apply_declaration(&mut self, read: Result<bool, String>) {
        match read {
            Ok(declared) => self.set_declared(declared),
            Err(message) => self.set_declaration_problem(message),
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
    spawn_reported(job, destination, tx.clone());
}

/// Run `job` as its own task and report its end. A job that panics ends in
/// [`CLIP_STOPPED`] rather than silence.
fn spawn_reported(
    job: impl std::future::Future<Output = Result<ClipResult, ClipFailure>> + Send + 'static,
    destination: ClipDestination,
    tx: AppTx,
) {
    let inner = tokio::spawn(job);
    tokio::spawn(async move {
        match inner.await {
            Ok(result) => finish_clip(&destination, &result, &tx),
            Err(_) => {
                tx.send(AppMessage::FlashMessage(CLIP_STOPPED.to_string()))
                    .ok();
            }
        }
    });
}

/// Report a finished clip: tell the editor, tell FILES about a new note
/// (the quick note does the same), and ask to open a saved plain note.
fn finish_clip(
    destination: &ClipDestination,
    result: &Result<ClipResult, ClipFailure>,
    tx: &AppTx,
) {
    let open = match result {
        Ok(saved @ ClipResult::Saved(outcome)) if should_open(destination, saved) => {
            Some(outcome.path.clone())
        }
        _ => None,
    };
    // A plain saved note opens, which is its own answer. Everything else
    // (a failure, a thin page, a source, an address clipped before) has no
    // other place to be read.
    let thin = matches!(result, Ok(ClipResult::Saved(outcome)) if outcome.is_thin());
    let notice = open.is_none() || thin;
    tx.send(AppMessage::ClipFinished {
        text: result_message(result),
        notice,
        open,
    })
    .ok();
    if let Ok(ClipResult::Saved(outcome)) = result {
        tx.send(AppMessage::FileOp(FileOp::Created(outcome.path.clone())))
            .ok();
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

    /// A prompt whose declaration is known.
    fn prompt_for(declared: bool) -> ClipPrompt {
        let mut prompt = ClipPrompt::new(folder());
        prompt.set_declared(declared);
        prompt
    }

    #[test]
    fn choosing_a_destination_sets_it_and_never_toggles() {
        let mut declared = prompt_for(true);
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
        let mut plain = prompt_for(false);
        plain.choose_source(true);
        assert!(matches!(plain.destination(), ClipDestination::Note { .. }));
    }

    #[test]
    fn a_new_prompt_is_not_ready_until_the_declaration_is_known() {
        let mut prompt = ClipPrompt::new(folder());
        assert!(!prompt.ready());
        assert!(!prompt.can_toggle());
        prompt.set_declared(false);
        assert!(prompt.ready());
    }

    #[test]
    fn set_declared_keeps_the_field_the_suggestion_and_the_folder() {
        let mut prompt = ClipPrompt::new(folder());
        prompt.field = "https://typed.example/".into();
        prompt.set_clipboard(Some("https://clip.example/"));
        prompt.set_folder(VaultPath::new("/other"));
        prompt.set_declared(true);
        assert_eq!(prompt.field, "https://typed.example/");
        assert_eq!(prompt.suggestion.as_deref(), Some("https://clip.example/"));
        assert_eq!(prompt.destination(), ClipDestination::Source);
        prompt.toggle_destination();
        assert_eq!(
            prompt.destination(),
            ClipDestination::Note {
                folder: VaultPath::new("/other")
            }
        );
    }

    #[test]
    fn a_declaration_problem_leaves_a_ready_plain_note_prompt_with_the_message() {
        let mut prompt = ClipPrompt::new(folder());
        prompt.apply_declaration(Err("The wiki file is broken.".into()));
        assert!(prompt.ready());
        assert!(!prompt.can_toggle());
        assert_eq!(
            prompt.declaration_problem(),
            Some("The wiki file is broken.")
        );
        assert!(matches!(prompt.destination(), ClipDestination::Note { .. }));
        prompt.apply_declaration(Ok(true));
        assert_eq!(prompt.declaration_problem(), None);
        assert!(prompt.can_toggle());
    }

    #[test]
    fn the_copy_is_one_set_of_words() {
        assert_eq!(
            suggestion_line("https://a.com/"),
            "Paste from clipboard: https://a.com/ (Tab)"
        );
        assert_eq!(folder_line("/notes"), "Saving in: /notes");
        assert_eq!(
            (WIKI_SOURCE_LABEL, PLAIN_NOTE_LABEL),
            ("Wiki source", "Plain note")
        );
        assert_eq!(CLIP_STOPPED, "The clip stopped with an error.");
    }

    #[tokio::test]
    async fn a_clip_that_panics_flashes_the_stopped_message() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        spawn_reported(async { panic!("forced") }, ClipDestination::Source, tx);
        let message = rx.recv().await.unwrap();
        assert!(matches!(message, AppMessage::FlashMessage(t) if t == CLIP_STOPPED));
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
        let mut prompt = prompt_for(false);
        assert!(!prompt.can_toggle());
        let plain = ClipDestination::Note { folder: folder() };
        assert_eq!(prompt.destination(), plain);
        prompt.toggle_destination();
        assert_eq!(prompt.destination(), plain);
    }

    #[test]
    fn a_wiki_vault_defaults_to_source_and_the_toggle_switches_to_a_plain_note_and_back() {
        let mut prompt = prompt_for(true);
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
        let mut prompt = prompt_for(false);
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
        let mut prompt = prompt_for(false);
        assert_eq!(prompt.submit(), Submit::Empty);
        prompt.field = "   ".into();
        assert_eq!(prompt.submit(), Submit::Empty);
    }

    #[test]
    fn submit_refuses_a_bad_address_with_the_reason() {
        let mut prompt = prompt_for(true);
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
        let mut prompt = prompt_for(true);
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
    fn result_message_names_the_note_path_and_the_word_count() {
        assert_eq!(
            result_message(&saved(250)),
            "Saved /notes/a-page (250 words)."
        );
        assert!(result_message(&saved(1)).contains("(1 word)"));
        assert!(
            result_message(&saved(THIN_PAGE_WORDS + 1))
                .find("Warning")
                .is_none()
        );
    }

    #[test]
    fn result_message_adds_the_thin_page_warning() {
        let text = result_message(&saved(8));
        assert!(text.starts_with("Saved /notes/a-page (8 words)."), "{text}");
        assert!(text.ends_with(&thin_page_warning(8)), "{text}");
        assert!(text.contains("login page or a block page"), "{text}");
    }

    #[test]
    fn result_message_for_already_clipped_reads_already_clipped_as_path() {
        let result = Ok(ClipResult::AlreadyClipped(VaultPath::new("/notes/a-page")));
        assert_eq!(result_message(&result), "Already clipped as /notes/a-page.");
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

    fn finished(
        destination: &ClipDestination,
        result: &Result<ClipResult, ClipFailure>,
    ) -> (String, bool, Option<VaultPath>) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        finish_clip(destination, result, &tx);
        drain(&mut rx)
            .into_iter()
            .find_map(|m| match m {
                AppMessage::ClipFinished { text, notice, open } => Some((text, notice, open)),
                _ => None,
            })
            .expect("a ClipFinished message")
    }

    #[test]
    fn a_plain_saved_note_opens_without_a_notice() {
        let note = ClipDestination::Note { folder: folder() };
        let (_, notice, open) = finished(&note, &saved(250));
        assert!(!notice);
        assert_eq!(open, Some(VaultPath::new("/notes/a-page")));
    }

    #[test]
    fn results_that_need_reading_are_notices() {
        let note = ClipDestination::Note { folder: folder() };
        // A thin page opens and still warns.
        let (_, notice, open) = finished(&note, &saved(5));
        assert!(notice && open.is_some());
        // A source save does not open.
        let (_, notice, open) = finished(&ClipDestination::Source, &saved(250));
        assert!(notice && open.is_none());
        // A failure does not open.
        let failed = Err(ClipFailure::Clip(ClipError::Timeout));
        let (text, notice, open) = finished(&note, &failed);
        assert!(notice && open.is_none());
        assert_eq!(text, result_message(&failed));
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
