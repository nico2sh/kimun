use crate::logic::editor::claim::ClipboardImage;
use crate::logic::message::{AppMessage, AppTx};

/// One app's clipboard, lent to each call that can copy or paste
/// (ADR 0080). The terminal app lends its own adapter, the desktop app one
/// on GPUI, and tests `FakeClipboard`. The logic never names either stack.
pub trait Clipboard {
    /// The clipboard's text. `Err(Some(reason))`: the read failed, and the
    /// reason is worth a notice. `Err(None)`: nothing to read, and no
    /// reason is known (GPUI). `Ok("")` is an empty clipboard.
    fn read_text(&mut self) -> Result<String, Option<String>>;
    /// The clipboard's image as RGBA, or `None`.
    fn read_image(&mut self) -> Option<ClipboardImage>;
    /// Put `text` on the clipboard. `Err` holds the reason.
    fn write_text(&mut self, text: String) -> Result<(), String>;
}

impl dyn Clipboard + '_ {
    /// Write `text` and return the notice: `done`, or "clipboard: {reason}".
    pub fn copy(&mut self, text: String, done: impl Into<String>) -> String {
        match self.write_text(text) {
            Ok(()) => done.into(),
            Err(reason) => format!("clipboard: {reason}"),
        }
    }

    /// `copy`, and send its notice on `tx` as a
    /// `FlashMessage`. Every copy of the logic and the TUI goes here.
    pub fn yank(&mut self, text: String, done: impl Into<String>, tx: &AppTx) {
        let notice = self.copy(text, done);
        tx.send(AppMessage::FlashMessage(notice)).ok();
    }

    /// The text for a paste, with the notices on `tx`: "clipboard is
    /// empty" for an empty clipboard, "clipboard: {reason}" for a failed
    /// read, and nothing when no reason is known. The caller says "pasted".
    pub fn paste_text(&mut self, tx: &AppTx) -> Option<String> {
        let notice = match self.read_text() {
            Ok(text) if !text.is_empty() => return Some(text),
            Ok(_) => "clipboard is empty".to_string(),
            Err(Some(reason)) => format!("clipboard: {reason}"),
            Err(None) => return None,
        };
        tx.send(AppMessage::FlashMessage(notice)).ok();
        None
    }

    /// The text, or `None` when it is empty or cannot be read. No notice:
    /// a probe for a suggestion, where "nothing there" is the ordinary case.
    pub fn peek_text(&mut self) -> Option<String> {
        self.read_text().ok().filter(|text| !text.is_empty())
    }
}

/// The test clipboard: a set text and image, and a record of the writes
/// and the text reads. A write replaces the text. It never reaches the OS
/// clipboard.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default)]
pub struct FakeClipboard {
    /// What a text read gives. `None` reads as `Err(None)`: nothing there.
    pub text: Option<Result<String, Option<String>>>,
    pub image: Option<ClipboardImage>,
    /// Every text written, oldest first.
    pub writes: Vec<String>,
    /// How many text reads were made.
    pub reads: usize,
}

#[cfg(any(test, feature = "test-support"))]
impl FakeClipboard {
    /// A clipboard that holds `text`.
    pub fn with_text(text: &str) -> Self {
        Self {
            text: Some(Ok(text.to_string())),
            ..Self::default()
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Clipboard for FakeClipboard {
    fn read_text(&mut self) -> Result<String, Option<String>> {
        self.reads += 1;
        self.text.clone().unwrap_or(Err(None))
    }

    fn read_image(&mut self) -> Option<ClipboardImage> {
        self.image.clone()
    }

    /// Like a real clipboard, the fake then holds what was written.
    fn write_text(&mut self, text: String) -> Result<(), String> {
        self.text = Some(Ok(text.clone()));
        self.writes.push(text);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flashes(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok(message) = rx.try_recv() {
            if let AppMessage::FlashMessage(text) = message {
                out.push(text);
            }
        }
        out
    }

    #[test]
    fn copy_writes_the_text_and_returns_the_done_notice() {
        let mut fake = FakeClipboard::default();
        let clip: &mut dyn Clipboard = &mut fake;
        assert_eq!(clip.copy("sel".to_string(), "copied"), "copied");
        assert_eq!(fake.writes, vec!["sel".to_string()]);
    }

    #[test]
    fn yank_sends_the_notice_on_tx() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut fake = FakeClipboard::default();
        let clip: &mut dyn Clipboard = &mut fake;
        clip.yank("sel".to_string(), "path copied", &tx);
        assert_eq!(flashes(&mut rx), vec!["path copied".to_string()]);
        assert_eq!(fake.writes, vec!["sel".to_string()]);
    }

    /// A clipboard whose writes fail.
    struct Refusing;

    impl Clipboard for Refusing {
        fn read_text(&mut self) -> Result<String, Option<String>> {
            Err(None)
        }
        fn read_image(&mut self) -> Option<ClipboardImage> {
            None
        }
        fn write_text(&mut self, _: String) -> Result<(), String> {
            Err("no display".to_string())
        }
    }

    #[test]
    fn a_failed_write_returns_the_reason_as_the_notice() {
        let clip: &mut dyn Clipboard = &mut Refusing;
        assert_eq!(
            clip.copy("sel".to_string(), "copied"),
            "clipboard: no display"
        );
    }

    #[test]
    fn paste_text_says_when_the_clipboard_is_empty() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut fake = FakeClipboard {
            text: Some(Ok(String::new())),
            ..FakeClipboard::default()
        };
        let clip: &mut dyn Clipboard = &mut fake;
        assert_eq!(clip.paste_text(&tx), None);
        assert_eq!(flashes(&mut rx), vec!["clipboard is empty".to_string()]);
        assert_eq!(fake.reads, 1);
    }

    #[test]
    fn paste_text_reports_a_read_reason() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut fake = FakeClipboard {
            text: Some(Err(Some("x".to_string()))),
            ..FakeClipboard::default()
        };
        let clip: &mut dyn Clipboard = &mut fake;
        assert_eq!(clip.paste_text(&tx), None);
        assert_eq!(flashes(&mut rx), vec!["clipboard: x".to_string()]);
    }

    #[test]
    fn paste_text_is_silent_with_no_reason() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut fake = FakeClipboard::default();
        let clip: &mut dyn Clipboard = &mut fake;
        assert_eq!(clip.paste_text(&tx), None);
        assert!(flashes(&mut rx).is_empty());
        let mut fake = FakeClipboard {
            text: Some(Ok("hi".to_string())),
            ..FakeClipboard::default()
        };
        let clip: &mut dyn Clipboard = &mut fake;
        assert_eq!(clip.paste_text(&tx).as_deref(), Some("hi"));
        assert!(flashes(&mut rx).is_empty(), "the caller says pasted");
    }

    #[test]
    fn the_fake_holds_what_was_written() {
        let mut fake = FakeClipboard::with_text("old");
        let clip: &mut dyn Clipboard = &mut fake;
        clip.copy("new".to_string(), "copied");
        assert_eq!(clip.peek_text().as_deref(), Some("new"));
    }

    #[test]
    fn the_fake_gives_its_set_image() {
        let image = ClipboardImage {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 4],
        };
        let mut fake = FakeClipboard {
            image: Some(image.clone()),
            ..FakeClipboard::default()
        };
        let clip: &mut dyn Clipboard = &mut fake;
        assert_eq!(clip.read_image(), Some(image));
        let clip: &mut dyn Clipboard = &mut FakeClipboard::default();
        assert_eq!(clip.read_image(), None);
    }

    #[test]
    fn peek_text_is_silent() {
        for (text, want) in [
            (None, None),
            (Some(Ok(String::new())), None),
            (Some(Err(Some("x".to_string()))), None),
            (Some(Ok("hi".to_string())), Some("hi")),
        ] {
            let mut fake = FakeClipboard {
                text,
                ..FakeClipboard::default()
            };
            let clip: &mut dyn Clipboard = &mut fake;
            assert_eq!(clip.peek_text().as_deref(), want);
        }
    }
}
