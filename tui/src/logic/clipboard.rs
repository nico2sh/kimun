use crate::logic::editor::claim::ClipboardImage;
use crate::logic::message::{AppMessage, AppTx};

/// One app's clipboard, lent to each call that can copy or paste
/// (ADR 0080). The TUI lends `ArboardClipboard`, the GUI an adapter on
/// GPUI, and tests `FakeClipboard`. The logic never names either stack.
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

/// The TUI's clipboard: the process-wide arboard handle and its reconnect
/// rule (`with_clipboard`). Compiled out of test builds, so no test can
/// build it.
#[cfg(not(test))]
pub(crate) struct ArboardClipboard;

#[cfg(not(test))]
impl Clipboard for ArboardClipboard {
    fn read_text(&mut self) -> Result<String, Option<String>> {
        with_clipboard(|c| c.get_text()).map_err(|e| Some(e.to_string()))
    }

    /// Reads go through the same shared handle as writes: one connection
    /// and one reconnect rule. A probe run ahead of every Ctrl+V, so "no
    /// image" is the ordinary answer, not a failure.
    fn read_image(&mut self) -> Option<ClipboardImage> {
        let img = with_clipboard(|c| c.get_image()).ok()?;
        Some(ClipboardImage {
            width: img.width,
            height: img.height,
            rgba: img.bytes.into_owned(),
        })
    }

    fn write_text(&mut self, text: String) -> Result<(), String> {
        with_clipboard(|c| c.set_text(text)).map_err(|e| e.to_string())
    }
}

/// The test clipboard: a set text and image, and a record of the writes
/// and the text reads. It never reaches the OS clipboard.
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

    fn write_text(&mut self, text: String) -> Result<(), String> {
        self.writes.push(text);
        Ok(())
    }
}

/// The process-wide `arboard::Clipboard`.
///
/// **It must outlive the write.** On X11 `set_text` transfers *ownership* of the
/// CLIPBOARD selection to this process, and the contents are then served on
/// demand by arboard's background thread. Dropping the handle right after
/// writing can therefore lose what was just copied — arboard warns about exactly
/// this ("Clipboard was dropped very quickly after writing (0ms); clipboard
/// managers may not have seen the contents"). `set_text` still returns `Ok`, so
/// a per-call handle reports success while the paste silently fails.
///
/// One handle for the whole TUI, rather than the two policies that preceded it:
/// a per-call handle (loses ownership) and a per-component cached handle (kept
/// ownership, but a single failed `Clipboard::new()` at construction disabled
/// that component's clipboard for the entire session, silently). The `Option`
/// below is what avoids the latter — a failure is dropped, not cached, so the
/// next attempt opens a fresh connection.
#[cfg(not(test))]
static CLIPBOARD: std::sync::OnceLock<std::sync::Mutex<Option<arboard::Clipboard>>> =
    std::sync::OnceLock::new();

/// Run `f` against the shared clipboard, opening it if needed. A failing
/// operation drops the handle so the next call reconnects.
#[cfg(not(test))]
pub(crate) fn with_clipboard<T>(
    f: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
) -> Result<T, arboard::Error> {
    let cell = CLIPBOARD.get_or_init(|| std::sync::Mutex::new(None));
    // A poisoned lock means a previous holder panicked mid-operation; the
    // handle is suspect, so take the guard and rebuild from scratch.
    let mut guard = cell.lock().unwrap_or_else(|e| {
        let mut g = e.into_inner();
        *g = None;
        g
    });
    if guard.is_none() {
        *guard = Some(arboard::Clipboard::new()?);
    }
    let result = f(guard.as_mut().expect("just opened"));
    // Drop the handle only on a failure that suggests the *connection* is bad.
    // `ContentNotAvailable` is a statement about the clipboard's contents, not
    // about the handle — and it is the ordinary answer when `take_clipboard_image`
    // probes a text clipboard ahead of every Ctrl+V. Dropping on it would
    // release the X11 CLIPBOARD-selection ownership we hold from our own last
    // copy, losing the copied text: the exact failure this shared handle exists
    // to prevent.
    if matches!(&result, Err(e) if !matches!(e, arboard::Error::ContentNotAvailable)) {
        *guard = None;
    }
    result
}

/// The TUI's clipboard for one call that is not an editor call (a list
/// row's yank, the Ask copies, the clip dialog's probe): arboard in the
/// app. Under test it is this thread's [`FakeClipboard`], which a test
/// sets and reads with [`test_clipboard`], so no test reaches the OS
/// clipboard.
pub(crate) fn with_app_clipboard<T>(f: impl FnOnce(&mut dyn Clipboard) -> T) -> T {
    #[cfg(test)]
    {
        TEST_CLIPBOARD.with(|clip| f(&mut *clip.borrow_mut()))
    }
    #[cfg(not(test))]
    {
        f(&mut ArboardClipboard)
    }
}

#[cfg(test)]
thread_local! {
    /// The clipboard [`with_app_clipboard`] lends on this thread.
    static TEST_CLIPBOARD: std::cell::RefCell<FakeClipboard> =
        std::cell::RefCell::new(FakeClipboard::default());
}

/// Test seam: this thread's app clipboard, to set what it holds or to read
/// what was written to it.
#[cfg(test)]
pub(crate) fn test_clipboard<T>(f: impl FnOnce(&mut FakeClipboard) -> T) -> T {
    TEST_CLIPBOARD.with(|clip| f(&mut clip.borrow_mut()))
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

    #[test]
    fn the_app_clipboard_is_the_test_fake_under_test() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        test_clipboard(|fake| fake.text = Some(Ok("held".to_string())));
        with_app_clipboard(|clip| {
            clip.yank("hello".to_string(), "copied", &tx);
            assert_eq!(clip.peek_text().as_deref(), Some("held"));
        });
        assert_eq!(flashes(&mut rx), vec!["copied".to_string()]);
        assert_eq!(
            test_clipboard(|fake| fake.writes.clone()),
            vec!["hello".to_string()]
        );
    }
}
