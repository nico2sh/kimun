//! The terminal app's clipboard (ADR 0080): arboard, behind the logic's
//! `Clipboard` trait. The logic never names arboard, so the adapter lives
//! here, on the app side. Every TUI copy and paste borrows it through
//! [`with_app_clipboard`]: the editor component for each editor call, and
//! the list yanks, the Ask copies and the clip dialog for theirs. Under
//! test the same function lends this thread's one `FakeClipboard`, so no
//! test reaches the OS clipboard and a test can follow one copy into a
//! later read.

use crate::logic::clipboard::Clipboard;
#[cfg(test)]
use crate::logic::clipboard::FakeClipboard;
#[cfg(not(test))]
use crate::logic::editor::claim::ClipboardImage;

/// The TUI's clipboard: the process-wide arboard handle and its reconnect
/// rule (`with_arboard`). Compiled out of test builds, so no test can
/// build it.
#[cfg(not(test))]
struct ArboardClipboard;

#[cfg(not(test))]
impl Clipboard for ArboardClipboard {
    fn read_text(&mut self) -> Result<String, Option<String>> {
        with_arboard(|c| c.get_text()).map_err(|e| Some(e.to_string()))
    }

    /// Reads go through the same shared handle as writes: one connection
    /// and one reconnect rule. A probe run ahead of every Ctrl+V, so "no
    /// image" is the ordinary answer, not a failure.
    fn read_image(&mut self) -> Option<ClipboardImage> {
        let img = with_arboard(|c| c.get_image()).ok()?;
        Some(ClipboardImage {
            width: img.width,
            height: img.height,
            rgba: img.bytes.into_owned(),
        })
    }

    fn write_text(&mut self, text: String) -> Result<(), String> {
        with_arboard(|c| c.set_text(text)).map_err(|e| e.to_string())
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
fn with_arboard<T>(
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

/// The TUI's clipboard for one call: arboard in the app. Under test it is
/// this thread's `FakeClipboard`, which a test sets and reads with
/// `test_clipboard`, so no test reaches the OS clipboard.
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
    use crate::logic::message::AppMessage;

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
    fn the_app_clipboard_is_the_test_fake_under_test() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        test_clipboard(|fake| fake.text = Some(Ok("held".to_string())));
        with_app_clipboard(|clip| {
            assert_eq!(clip.peek_text().as_deref(), Some("held"));
            clip.yank("hello".to_string(), "copied", &tx);
        });
        assert_eq!(
            with_app_clipboard(|clip| clip.peek_text()).as_deref(),
            Some("hello"),
            "a later call reads what an earlier one wrote"
        );
        assert_eq!(flashes(&mut rx), vec!["copied".to_string()]);
        assert_eq!(
            test_clipboard(|fake| fake.writes.clone()),
            vec!["hello".to_string()]
        );
    }
}
