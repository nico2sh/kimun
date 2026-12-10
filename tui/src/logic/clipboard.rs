use crate::logic::editor::claim::ClipboardImage;
use crate::logic::message::{AppMessage, AppTx};

/// One app's clipboard, lent to each call that can copy or paste
/// (ADR 0080). The TUI lends [`ArboardClipboard`], the GUI an adapter on
/// GPUI, and tests [`FakeClipboard`]. The logic never names either stack.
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

    /// [`copy`](Self::copy), and send its notice on `tx` as a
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
/// rule ([`with_clipboard`]). Never built by a test.
pub(crate) struct ArboardClipboard;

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
static CLIPBOARD: std::sync::OnceLock<std::sync::Mutex<Option<arboard::Clipboard>>> =
    std::sync::OnceLock::new();

/// Run `f` against the shared clipboard, opening it if needed. A failing
/// operation drops the handle so the next call reconnects.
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

#[cfg(test)]
thread_local! {
    /// What a test says the clipboard holds; consulted by [`read_text`] and
    /// [`read_text_quiet`] only.
    static TEST_TEXT: std::cell::RefCell<Option<Result<String, String>>> =
        const { std::cell::RefCell::new(None) };
    /// How many reads the text readers made on this thread.
    static TEST_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Test seam: how many clipboard text reads this thread has made.
#[cfg(test)]
pub(crate) fn test_clipboard_reads() -> usize {
    TEST_READS.with(|n| n.get())
}

/// Test seam: make [`read_text`] see `text` instead of the OS clipboard, on
/// this thread only. The override clears when the guard drops.
#[cfg(test)]
pub(crate) fn set_test_clipboard_text(text: Result<String, String>) -> TestClipboardGuard {
    TEST_TEXT.with(|t| *t.borrow_mut() = Some(text));
    TestClipboardGuard
}

/// Clears the [`set_test_clipboard_text`] override on drop.
#[cfg(test)]
pub(crate) struct TestClipboardGuard;

#[cfg(test)]
impl Drop for TestClipboardGuard {
    fn drop(&mut self) {
        TEST_TEXT.with(|t| *t.borrow_mut() = None);
    }
}

/// Put `text` on the OS clipboard and flash the outcome: `done_msg` on
/// success, `"clipboard: {e}"` on failure. **The** seam for every OS-clipboard
/// write in the TUI — list-row yanks, ask answers and sources, and the editor's
/// own Ctrl+C/Ctrl+X.
pub fn yank(text: String, done_msg: impl Into<String>, tx: &AppTx) {
    #[cfg(any(test, feature = "test-support"))]
    let Some(text) = captured(text) else {
        tx.send(AppMessage::FlashMessage(done_msg.into())).ok();
        return;
    };
    let clip: &mut dyn Clipboard = &mut ArboardClipboard;
    clip.yank(text, done_msg, tx);
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The texts [`yank`] wrote on this thread while a
    /// [`capture_clipboard_writes`] guard lives. `None`: no capture.
    static CAPTURED: std::cell::RefCell<Option<Vec<String>>> =
        const { std::cell::RefCell::new(None) };
}

/// `text` back when no capture is on, or `None` once the capture took it.
#[cfg(any(test, feature = "test-support"))]
fn captured(text: String) -> Option<String> {
    CAPTURED.with(|c| match c.borrow_mut().as_mut() {
        Some(writes) => {
            writes.push(text);
            None
        }
        None => Some(text),
    })
}

/// Test seam: while the guard lives, [`yank`] on this thread writes a list
/// in place of the OS clipboard, and flashes its done message. A test must
/// not write the clipboard of the machine that runs it.
#[cfg(any(test, feature = "test-support"))]
pub fn capture_clipboard_writes() -> CapturedWrites {
    CAPTURED.with(|c| *c.borrow_mut() = Some(Vec::new()));
    CapturedWrites { _private: () }
}

/// The writes a [`capture_clipboard_writes`] guard holds. The capture ends
/// when it drops.
#[cfg(any(test, feature = "test-support"))]
pub struct CapturedWrites {
    _private: (),
}

#[cfg(any(test, feature = "test-support"))]
impl CapturedWrites {
    /// The texts written so far, oldest first.
    pub fn texts(&self) -> Vec<String> {
        CAPTURED.with(|c| c.borrow().clone().unwrap_or_default())
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for CapturedWrites {
    fn drop(&mut self) {
        CAPTURED.with(|c| *c.borrow_mut() = None);
    }
}

/// Read the OS clipboard's text for a paste. An empty clipboard and a failed
/// read are both reported on `tx` and yield `None` — silence here is what made
/// the vim-mode paste bug so hard to place.
pub(crate) fn read_text(tx: &AppTx) -> Option<String> {
    match read_raw() {
        Ok(t) if !t.is_empty() => Some(t),
        Ok(_) => {
            tx.send(AppMessage::FlashMessage("clipboard is empty".into()))
                .ok();
            None
        }
        Err(e) => {
            tx.send(AppMessage::FlashMessage(format!("clipboard: {e}")))
                .ok();
            None
        }
    }
}

/// The clipboard's text, or `None` when it is empty or cannot be read. No
/// flash: this is a probe for a suggestion (the clip dialog asks when it
/// opens), where "nothing there" is the ordinary case and not a failure.
pub(crate) fn read_text_quiet() -> Option<String> {
    read_raw().ok().filter(|t| !t.is_empty())
}

/// One read of the clipboard's text, from the test override when set.
fn read_raw() -> Result<String, String> {
    #[cfg(test)]
    {
        TEST_READS.with(|n| n.set(n.get() + 1));
        if let Some(injected) = TEST_TEXT.with(|t| t.borrow().clone()) {
            return injected;
        }
    }
    ArboardClipboard
        .read_text()
        .map_err(|reason| reason.unwrap_or_default())
}

/// Snapshot of the clipboard image, if any: owned RGBA bytes plus dimensions.
///
/// Reads go through the same shared handle as writes — not for ownership (only
/// writes need that) but so there is one connection and one reconnect policy.
/// No flash: this is a *probe* run ahead of every Ctrl+V, and "no image on the
/// clipboard" is the ordinary case, not a failure to report.
pub(crate) fn read_image() -> Option<ClipboardImage> {
    ArboardClipboard.read_image()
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
    fn a_captured_yank_writes_the_list_and_flashes_done() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let writes = capture_clipboard_writes();
        yank("hello".to_string(), "copied", &tx);
        assert_eq!(writes.texts(), vec!["hello".to_string()]);
        match rx.try_recv().expect("one event") {
            AppMessage::FlashMessage(msg) => assert_eq!(msg, "copied"),
            other => panic!("expected FlashMessage, got {other:?}"),
        }
        drop(writes);
        let again = capture_clipboard_writes();
        assert!(again.texts().is_empty(), "a new capture starts empty");
    }

    #[test]
    fn yank_flashes_outcome_on_tx() {
        // Headless test runs may have no OS clipboard, so this asserts a
        // FlashMessage arrives either way — success or the "clipboard: {e}"
        // error form — not which one.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        yank("hello".to_string(), "hello copied", &tx);
        let ev = rx.try_recv().expect("yank sends exactly one event");
        match ev {
            AppMessage::FlashMessage(msg) => {
                assert!(
                    msg == "hello copied" || msg.starts_with("clipboard: "),
                    "unexpected flash message: {msg}"
                );
            }
            other => panic!("expected FlashMessage, got {other:?}"),
        }
    }
}
