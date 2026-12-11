# One clipboard per app: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: every clipboard read and write in the GUI goes through GPUI, image paste included, and every one in the TUI goes through arboard. Every copy shows a notice, and no test reaches the OS clipboard.

Architecture: `logic::clipboard` defines a `Clipboard` trait with three operations and a few helpers on `dyn Clipboard`. The TUI implements it with a crate-private arboard adapter. The GUI implements it with a GPUI adapter that it builds around the app context for each call. The editor's calls that can copy or paste take a lent `&mut dyn Clipboard`. The image save path moves from the TUI screen code into a `logic` module, so the GUI can paste images too.

Tech stack: Rust, GPUI through `gpui-kit` 0.12, arboard 3, the `image` crate 0.25 in the GUI, the `png` crate in `kimun-notes`.

Spec: `design/specs/2026-12-10-clipboard-seam-design.md` (decisions 1 to 15). ADR: `design/adr/0080-one-clipboard-per-app-lent-to-each-editor-call.md`.

## Start condition

At the time of this plan, the tree held uncommitted click-select work: the peek copy, the final selection fixes and a Wayland freeze fix (`Workspace::copy_to_clipboard` in `gui/src/workspace.rs`). If `git status` still shows that work uncommitted, do not start. The line numbers below come from that tree.

## Global constraints

- The TUI behaves exactly as today: the same notices, the same reconnect rule, the same image paste (decision 10).
- The gpui-kit text fields do not change.
- No Linux primary selection, no rich text, no image copy out of the app.
- No test builds an arboard adapter.
- `logic` keeps its layer rules: run `bash .github/scripts/check-logic-layer.sh` after each task that touches `tui/src/logic/`.
- Run GUI tests with `--bin kimun-gui`, never `--lib`. Run TUI tests with `--lib`.
- A random GUI test fails in about one of three full runs under load. Run it again alone before you debug it.
- No absolute local paths in any file under `design/`.
- The user commits. Each task ends at a commit point, and the developer reports it. The developer does not run `git commit`.

## Decisions this plan settles

1. The clipboard rides as its own argument, `clip: &mut dyn Clipboard`, right after `tx`. No context value carries `tx` today. A new one changes the same calls for no gain.
2. No cargo feature for arboard. `.github/workflows/build.yml` builds `kimun` and `kimun-gui` in one cargo call, so cargo unifies the features and the shipped GUI links arboard anyway. Decision 8 is proved another way: the arboard adapter is `pub(crate)` in `kimun-notes`, and `gui/Cargo.toml` has no arboard dependency, so no GUI code can name it.
3. The GUI `image` crate gets the `bmp` and `tiff` features, next to `png`, `jpeg`, `gif` and `webp`. These cover the usual screenshot formats on macOS (PNG, TIFF), Windows (BMP, PNG) and Linux (PNG).
4. One write helper, `copy`, returns the notice text. `yank` is `copy` plus a `FlashMessage` on `tx`, for the logic and the TUI. The GUI workspace calls `copy` and shows the result with `Workspace::flash`.
5. The GUI decodes a clipboard image on the main thread inside the paste key, as the TUI reads its RGBA image inside the key. The PNG encode and the save stay off the main thread, as in the TUI.
6. The GUI probes for an image on the paste chord (`Editor::is_paste_chord`) in an editor that edits, with the find bar shut. This matches the TUI, which probes on Ctrl+V whenever the editor is active.

## Review focus

These cases can reach a user, and each one has a test in the task named.

1. On Wayland, a copy in a kit text field and then a paste in the editor must not hang. After Task 3 both go through GPUI. The automated test pastes after a GPUI write, and the hand check covers Wayland. (Task 3 and Task 6)
2. A clipboard can hold an SVG or a format the GUI cannot decode. Then the paste takes its text, and never makes an empty attachment. (Task 5)
3. A clipboard image with a wrong byte length shows "Clipboard image size mismatch" and pastes nothing, in both apps. (Task 5)
4. A paste in the GUI with an empty clipboard shows no notice and changes nothing (decision 7). In the TUI it still shows "clipboard is empty". (Task 1 and Task 3)
5. A vim paste with a count reads the clipboard once, not once per repeat. (Task 3)

## File map

- Modify `tui/src/logic/clipboard.rs`: the trait, the helpers, `ArboardClipboard`, `FakeClipboard`. Later, delete the old free functions and test seams.
- Create `tui/src/logic/image_paste.rs`: the image save path moved from `tui/src/app_screen/editor.rs`.
- Modify `tui/src/logic/editor/editor.rs`: the six clipboard uses and the signatures of `handle_key`, `handle_pointer`, `press_with_count`, `copy_selection_to_clipboard`, `paste_from_clipboard`, `take_clipboard_image`, and their tests.
- Modify the TUI callers: `tui/src/components/text_editor/mod.rs`, `tui/src/app_screen/editor.rs`, `tui/src/components/ask_sources.rs`, `tui/src/components/ask_thread.rs`, `tui/src/components/dialogs/clip_dialog.rs`, `tui/src/components/mod.rs`, `tui/src/logic/editor/claim.rs`.
- Create `gui/src/clipboard.rs`: `GpuiClipboard`.
- Modify `gui/Cargo.toml`: the `image` features.
- Modify the GUI callers: `gui/src/editor_view/keys.rs`, `gui/src/editor_view/ime.rs`, `gui/src/editor_view/pointer.rs`, `gui/src/editor_view/read_only.rs`, `gui/src/editor_view/remote.rs`, `gui/src/find_bar.rs`, `gui/src/workspace.rs`, `gui/src/workspace/row_menu.rs`, `gui/src/workspace/link_menu.rs`, `gui/src/workspace/route.rs`, `gui/src/workspace/ask.rs`, `gui/src/workspace/ask/footer.rs`, `gui/src/workspace/clip_entry.rs`, `gui/src/workspace/footnote_peek.rs`.
- Tests: the `tests` modules of the files above, `gui/src/workspace/footnote_peek_tests.rs`, `gui/src/workspace/facet_tests.rs`.

---

### Task 1: The clipboard seam in the logic

Files:
- Modify: `tui/src/logic/clipboard.rs`

Interfaces:
- Produces, in `kimun_notes::logic::clipboard`:

```rust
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
    pub fn copy(&mut self, text: String, done: impl Into<String>) -> String;
    /// `copy`, and send its notice on `tx` as a `FlashMessage`.
    pub fn yank(&mut self, text: String, done: impl Into<String>, tx: &AppTx);
    /// The text for a paste, with today's notices on `tx`: "clipboard is
    /// empty" for `Ok("")`, "clipboard: {reason}" for `Err(Some(_))`, and
    /// nothing for `Err(None)`.
    pub fn paste_text(&mut self, tx: &AppTx) -> Option<String>;
    /// The text, or `None` when empty or unreadable. No notice.
    pub fn peek_text(&mut self) -> Option<String>;
}

/// The TUI's clipboard: today's shared arboard handle and reconnect rule.
pub(crate) struct ArboardClipboard;

/// The test clipboard: a set text and image, and a record of writes and reads.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default)]
pub struct FakeClipboard {
    pub text: Option<Result<String, Option<String>>>, // None reads as Err(None)
    pub image: Option<ClipboardImage>,
    pub writes: Vec<String>,
    pub reads: usize,
}
```

`ArboardClipboard` wraps `with_clipboard` exactly as `yank`, `read_raw` and `read_image` do today. An arboard error maps to `Err(Some(e.to_string()))`. The old free functions stay in this task, so nothing else breaks. Task 4 deletes them.

- [ ] Step 1: Write the failing tests in the `tests` module of `clipboard.rs`, on a `FakeClipboard` used as `&mut dyn Clipboard`.

```rust
#[test] fn copy_writes_the_text_and_returns_the_done_notice() {}
#[test] fn yank_sends_the_notice_on_tx() {}
#[test] fn a_failed_write_returns_the_reason_as_the_notice() {}   // a FakeClipboard field or a tiny failing impl
#[test] fn paste_text_says_when_the_clipboard_is_empty() {}         // Ok("") -> None, "clipboard is empty"
#[test] fn paste_text_reports_a_read_reason() {}                    // Err(Some("x")) -> None, "clipboard: x"
#[test] fn paste_text_is_silent_with_no_reason() {}                 // Err(None) -> None, no message
#[test] fn peek_text_is_silent() {}
```

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib logic::clipboard`. Expected: the build fails.
- [ ] Step 3: Write the trait, the helpers, `ArboardClipboard` and `FakeClipboard`.
- [ ] Step 4: Run the same command, then `bash .github/scripts/check-logic-layer.sh`. Expected: all pass.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `feat: a clipboard seam in the logic`.

### Task 2: The GPUI adapter

Files:
- Create: `gui/src/clipboard.rs`, declared in `gui/src/main.rs`
- Modify: `gui/Cargo.toml` (the `image` features)

Interfaces:
- Consumes: Task 1's `Clipboard`, `ClipboardImage`.
- Produces: `pub(crate) struct GpuiClipboard<'a>(&'a mut App)` with `pub(crate) fn new(cx: &'a mut App) -> Self`, and `impl Clipboard for GpuiClipboard<'_>`:
  - `read_text`: the item's text. With no item or no text, it returns `Err(None)` (decision 7).
  - `read_image`: the first image entry, decoded with `image::load_from_memory_with_format` and `to_rgba8`. The GPUI formats PNG, JPEG, GIF, WebP, BMP and TIFF map to their `image` formats. SVG and any other format, or a decode error, give `None` (decision 6).
  - `write_text`: `write_to_clipboard(ClipboardItem::new_string(text))`, always `Ok`.

- [ ] Step 1: Write the failing tests in `gui/src/clipboard.rs`. Use a `TestAppContext`, write to the GPUI test clipboard, and read it back through the adapter. Encode the test images in memory with the `image` crate.

```rust
#[gpui_kit::test] fn reads_the_text_the_platform_holds(cx: &mut TestAppContext) {}
#[gpui_kit::test] fn an_empty_clipboard_reads_as_nothing_with_no_reason(cx: &mut TestAppContext) {}
#[gpui_kit::test] fn writes_land_on_the_platform_clipboard(cx: &mut TestAppContext) {}
#[gpui_kit::test] fn decodes_each_supported_image_format(cx: &mut TestAppContext) {}   // png, jpeg, gif, webp, bmp, tiff: a 2x3 image comes back 2x3 with 24 bytes
#[gpui_kit::test] fn an_svg_or_broken_image_is_no_image(cx: &mut TestAppContext) {}
```

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui clipboard`. Expected: the build fails.
- [ ] Step 3: Write the adapter and add the features.
- [ ] Step 4: Run the same command. Expected: all pass.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `feat(gui): a GPUI clipboard adapter`.

### Task 3: The editor takes a lent clipboard

Files:
- Modify: `tui/src/logic/editor/editor.rs` (the six uses near lines 988, 1013, 1027, 1145, 1465, 1469, and the signatures)
- Modify: every caller in both crates (see the file map)
- Test: the `tests` module of `editor.rs`, `tui/src/logic/editor/vim_tests.rs`, and the tests in `tui/src/components/text_editor/mod.rs`

Interfaces:
- Consumes: Task 1, Task 2.
- Produces, on `Editor`:
  - `handle_key(&mut self, key: KeyInput, tx: &AppTx, clip: &mut dyn Clipboard) -> (Handled, KeyPath)`
  - `handle_pointer(&mut self, pointer: &PointerInput, tx: &AppTx, clip: &mut dyn Clipboard) -> Handled`
  - `press_with_count(&mut self, pointer: &PointerInput, count: usize, tx: &AppTx, clip: &mut dyn Clipboard) -> Handled`
  - `copy_selection_to_clipboard(&mut self, tx: &AppTx, clip: &mut dyn Clipboard)`
  - `paste_from_clipboard(&mut self, tx: &AppTx, clip: &mut dyn Clipboard) -> bool`
  - `take_clipboard_image(&mut self, clip: &mut dyn Clipboard) -> Option<ClipboardImage>`
  - The same new argument on the matching `TextEditorComponent` methods in `tui/src/components/text_editor/mod.rs`.

Rules:
- The six uses call `clip.yank(..)`, `clip.paste_text(tx)` and `clip.read_image()`. Each keeps its words: "copied", "cut", "pasted", "nothing to copy".
- The TUI passes `&mut ArboardClipboard`. The GUI builds `GpuiClipboard::new(cx)` for each call and drops it after. In an `EditorView` method with `cx: &mut Context<Self>`, the adapter borrows the app part of `cx` while `self.editor` is borrowed: keep the adapter in a short block.
- The GUI find bar paste (`keys.rs`, `find_key`) reads through `GpuiClipboard` too.
- Tests pass `&mut FakeClipboard::default()`, or a fake with set text. Add a helper `fn clip() -> FakeClipboard` beside `tx()` in each test module.
- Replace `set_test_clipboard_text` and `test_clipboard_reads` in the TUI tests (`editor.rs:2759`, `text_editor/mod.rs:1916, 5377, 5385, 5412, 5433`, `clip_dialog.rs:445`) with a `FakeClipboard` and its `reads`.

- [ ] Step 1: Write the failing tests in the `tests` module of `editor.rs`.

```rust
#[test] fn ctrl_c_writes_the_selection_to_the_lent_clipboard() {}     // writes == ["sel"], flash "copied"
#[test] fn ctrl_x_writes_and_cuts() {}                                  // vim and plain: flash "cut"
#[test] fn vim_yank_to_the_clipboard_writes_it() {}                     // the ClipboardCopy host action
#[test] fn a_right_press_with_a_selection_copies() {}                   // handle_pointer, Down(Right)
#[test] fn ctrl_v_pastes_the_lent_text_and_reads_once() {}               // reads == 1, flash "pasted"
#[test] fn a_vim_paste_with_a_count_reads_once() {}                      // Review focus 5
#[test] fn an_empty_paste_says_so_in_the_tui_shape() {}                  // Ok("") -> "clipboard is empty"
#[test] fn take_clipboard_image_reads_the_lent_image() {}
```

In GUI tests, add `a_paste_after_a_gpui_write_pastes_that_text` to `gui/src/workspace/follow_tests.rs` or a nearby editor test file: write with `cx.write_to_clipboard`, press the paste chord in the editor, and the text is in the note (Review focus 1).

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib logic::editor`. Expected: the build fails.
- [ ] Step 3: Change the signatures and every caller in both crates.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-notes --lib`, then `rtk proxy cargo test -p kimun-gui --bin kimun-gui`, then `bash .github/scripts/check-logic-layer.sh`. Expected: all pass.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `refactor: the editor copies and pastes through a lent clipboard`.

### Task 4: Every GUI and TUI copy through the seam

Files:
- Modify: `gui/src/workspace.rs`, at `copy_to_clipboard` near line 1452 and the list row yank near line 1821.
- Modify: `gui/src/workspace/row_menu.rs:321`, `gui/src/workspace/link_menu.rs:599`, `gui/src/workspace/route.rs:223`, `gui/src/editor_view/remote.rs:195`, `gui/src/workspace/ask.rs:976` and `:3096`, `gui/src/workspace/ask/footer.rs:147`, `gui/src/workspace/clip_entry.rs:94`, and the read-only and peek copies that call `copy_to_clipboard`
- Modify: the TUI callers of the old free functions: `app_screen/editor.rs:2123`, `components/ask_sources.rs:601`, `components/ask_thread.rs:988`, `components/mod.rs:70`, `components/dialogs/clip_dialog.rs:73`, `components/text_editor/mod.rs:749`
- Modify: `tui/src/logic/clipboard.rs`: delete `yank`, `read_text`, `read_text_quiet`, `read_image`, `capture_clipboard_writes`, `CapturedWrites`, `set_test_clipboard_text`, `test_clipboard_reads` and their thread-locals
- Test: `gui/src/workspace/footnote_peek_tests.rs:962, 982`, `gui/src/workspace/facet_tests.rs:3892`

Rules:
- Each GUI write calls `GpuiClipboard::new(cx).copy(text, word)` and flashes the result (decision 4 of this plan). Keep each site's word: `PATH_COPIED`, "{noun} copied", `LINK_COPIED`, `LABEL_COPIED`, the route's `label`, `ADDRESS_COPIED`, `COPIED`. `copy_to_clipboard` keeps "copied".
- The Ask footer's Copy selection shows no notice today. It gets "copied", as the Ask answer copy does (decision 11).
- `copy_to_clipboard` loses its Wayland comment. That reason is gone, because the editor paste now reads through GPUI too.
- Each GUI read (`ask.rs:976`, `clip_entry.rs:94`) calls `GpuiClipboard::new(cx).peek_text()`.
- The TUI callers use `ArboardClipboard` with `yank`, `peek_text` and `read_image`.
- The GUI tests that captured writes read `cx.read_from_clipboard()` instead.

- [ ] Step 1: Change the three GUI tests first, and add `the_ask_selection_copy_shows_a_notice` in the Ask tests. Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui footnote_peek_tests facet_tests ask`. Expected: the peek and facet tests fail while the copy still goes through arboard, and the Ask test fails for the missing notice.
- [ ] Step 2: Change the sites and delete the old functions.
- [ ] Step 3: Run `rtk proxy grep -rn "arboard\|logic::clipboard::yank\|capture_clipboard_writes" gui/src`. Expected: no hit. Run `rtk proxy cargo test -p kimun-notes --lib` and `rtk proxy cargo test -p kimun-gui --bin kimun-gui`. Expected: all pass.
- [ ] Step 4: Stop at a commit point and report it. Suggested message: `refactor: one clipboard per app`.

### Task 5: Image paste through the seam

Files:
- Create: `tui/src/logic/image_paste.rs`, declared in `tui/src/logic/mod.rs`
- Modify: `tui/src/app_screen/editor.rs` (`try_paste_image` near line 219, `encode_rgba_to_png` near line 194)
- Modify: `gui/src/editor_view/keys.rs` (the probe), `gui/src/editor_view.rs` (a new event), `gui/src/workspace.rs` (its handler)
- Test: `tui/src/logic/image_paste.rs`, `tui/src/app_screen/editor.rs` tests, a GUI editor test file such as `gui/src/workspace/inline_image_tests.rs`

Interfaces:
- Produces, in `kimun_notes::logic::image_paste`, the code of `try_paste_image` split in two, with the same checks and words:
  - `pub fn prepare(vault: &NoteVault, note: &VaultPath, image: ClipboardImage) -> Result<ImagePaste, String>`: checks that the RGBA length is `width * height * 4`, else `Err("Clipboard image size mismatch")`. It builds the asset path with `generate_attachment_path("image", "png")` and the markdown `![](link)`.
  - `pub struct ImagePaste { pub asset_path: VaultPath, pub markdown: String, width: u32, height: u32, rgba: Vec<u8> }`.
  - `pub async fn save(vault: Arc<NoteVault>, paste: ImagePaste) -> Result<String, String>`: encodes PNG in `spawn_blocking` and saves the attachment. `Ok` gives the markdown. `Err` gives today's texts: "Image encode failed: {e}", "Image encode task failed: {e}", "Image save failed: {e}".
- `try_paste_image` in the TUI calls these and sends the same messages as today.
- `EditorEvent::PasteImage(ClipboardImage)`: the GUI editor view found an image on the paste chord (decision 6 of this plan). It does not hand the key to the editor.
- The workspace handles it for the active editor's note: `prepare`, then `save` on a background task, then on `Ok` the editor view's `editor.paste_text(&markdown)` and the flash "image pasted". An `Err` flashes the text as an error.

- [ ] Step 1: Write the failing tests.

```rust
// image_paste.rs
#[test] fn prepare_refuses_a_wrong_byte_length() {}       // Review focus 3
#[test] fn prepare_links_the_asset_from_the_note() {}      // a note in a subfolder gets a relative link
#[tokio::test] async fn save_writes_a_png_the_vault_can_read() {}

// GUI
#[gpui_kit::test] fn pasting_a_png_inserts_an_image_embed(cx: &mut TestAppContext) {}   // the attachment exists, the note holds ![](…)
#[gpui_kit::test] fn pasting_an_svg_pastes_its_text_instead(cx: &mut TestAppContext) {} // Review focus 2
#[gpui_kit::test] fn pasting_with_an_empty_clipboard_does_nothing(cx: &mut TestAppContext) {}  // Review focus 4: no flash, text unchanged
```

Keep the existing TUI image paste tests green. They show that the TUI did not change.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib image_paste` and `rtk proxy cargo test -p kimun-gui --bin kimun-gui pasting`. Expected: the builds fail.
- [ ] Step 3: Move the code, add the event, the probe and the handler.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-notes --lib`, `rtk proxy cargo test -p kimun-gui --bin kimun-gui` and `bash .github/scripts/check-logic-layer.sh`. Expected: all pass.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `feat(gui): paste a clipboard image as an attachment`.

### Task 6: Records, gates and the hand checks

Files:
- Modify: `docs/content/using-kimun/desktop-app.md`: say that `Ctrl+V` (`Cmd+V` on macOS) pastes an image from the clipboard as an attachment, as the terminal app does. If the TUI docs describe the same feature, use their words.
- Search `CONTEXT.md` for arboard and for a GUI clipboard rule. Change only what it says about them.

- [ ] Step 1: Edit the docs.
- [ ] Step 2: Run the full gate set from `.github/workflows/check.yml`. Read the file again first. Use `rtk proxy` for clippy and the tests. Expected: all pass.
- [ ] Step 3: Stop at a commit point and report it, with the gate results. Suggested message: `docs: image paste in the desktop app`.
- [ ] Step 4: Hand the hand checks to the user, who runs them. Do not mark them done yourself.
  - On Wayland: copy in a kit text field (for example the Ask input), then paste in the editor. The app must not hang.
  - On macOS, Linux and Windows: take a screenshot to the clipboard, then paste it in the GUI editor. An image embed appears, and the file is in the vault.
  - In the TUI: copy, cut, paste and image paste behave as before.

## Self-review record

- Decisions 1 to 3 are in Tasks 1 and 3. Decisions 4 to 8 are in Tasks 2 to 5. Decisions 9 and 10 are in Tasks 1, 3 and 4. Decision 11 is in Task 4. Decisions 12 to 14 are in Tasks 1 to 4. Decision 15 is in Task 5.
- Names used across tasks: `Clipboard`, `copy`, `yank`, `paste_text`, `peek_text`, `ArboardClipboard`, `FakeClipboard`, `GpuiClipboard`, `image_paste::prepare`, `image_paste::save`, `ImagePaste`, `EditorEvent::PasteImage`.

## Amendment, 2026-12-10: build notes for Tasks 1 and 2

- Task 1: the old free functions (`yank`, `read_text`, `read_image`) now call `ArboardClipboard`, so the adapter has users at once and the TUI keeps its behavior. `FakeClipboard::with_text` is a small extra constructor for the tests.
- Task 2: GPUI already turns on the `bmp` and `tiff` features of `image`, so those formats decoded before the change to `gui/Cargo.toml`. The GUI now names them itself, so it does not depend on GPUI's choice.
- Task 2: `GpuiClipboard` has no caller until Task 3, and clippy refuses dead code. It carries `allow(dead_code)` outside tests until Task 3 removes it.

## Amendment, 2026-12-10: build notes for Task 3

- The TUI editor component keeps its clipboard in a field and lends it to each editor call. Its input methods keep their signatures. Under `cfg(test)` the field defaults to a `FakeClipboard`, so no TUI editor test reaches the OS clipboard, and a test sets the text by replacing the field.
- Plain `Ctrl+X` keeps today's notice "copied", because it copies through `copy_selection_to_clipboard` before it cuts. Only the vim cut says "cut". The test `ctrl_x_writes_and_cuts` pins both words. The plan's test list said "cut" for both, which would change the TUI.
- `logic::clipboard::read_text` and `read_image` lost their last callers in this task, so this task deletes them, not Task 4.
- The clip dialog tests keep `set_test_clipboard_text` until Task 4, because the dialog still reads through `read_text_quiet`.
- The GUI test `a_paste_after_a_gpui_write_pastes_that_text` is in `footnote_peek_tests.rs`, next to the peek copy that caused the Wayland freeze. The decision 36 test there now reads the GPUI test clipboard.
- Three rustdoc links that Task 1 added did not resolve under `cargo doc -D warnings`. They are plain code text now.

## Amendment, 2026-12-10: build notes for Task 4

- The TUI copies that are not editor calls (the list row yank, the Ask copies, the leader yank) and the clip dialog's probe get their clipboard from `logic::clipboard::with_app_clipboard`. It lends arboard in the app and a per-thread `FakeClipboard` under test, which tests set and read with `test_clipboard`. A lent argument through every TUI component's key method would change many signatures for no gain.
- `ArboardClipboard` and its shared handle are compiled out of test builds (`cfg(not(test))`), so the compiler proves decision 13 for the TUI.
- `Workspace::copy_to_clipboard` takes the notice word. Every workspace copy calls it: Copy path, the list row yank, the link menu, the leader yank, the Ask answer copy, and the read-only and peek copies. The remote image menu and the Ask footer's Copy selection, which live in their own views, call `GpuiClipboard` themselves.
- The Ask footer's Copy selection flashes "copied" (`SELECTION_COPIED`). The plan's `the_ask_selection_copy_shows_a_notice` is an added assertion in the existing test `the_answer_menu_copies_the_selection`.
- The Ask composer paste reads with `peek_text`, so an empty clipboard text now counts as no text, and the input handles the key itself. Before, an empty text was pasted as nothing.
- The test `yank_flashes_outcome_on_tx`, which wrote the OS clipboard on every run, is replaced by `the_app_clipboard_is_the_test_fake_under_test`.

## Amendment, 2026-12-10: build notes for Task 5

- `image_paste::prepare` returns `Result<Option<ImagePaste>, String>`. `Ok(None)` is an image with no pixels, which the TUI already treated as no image, so the paste takes the text. The check moved with the rest of the code.
- The GUI inserts the image link with `Editor::insert_at_cursor`, as the TUI's `InsertAtCursor` message does, not with `paste_text`. `paste_text` can wrap a selected word in a link, which the TUI image paste never does.
- `ClipboardImage` derives `PartialEq` and `Eq`, because `EditorEvent` compares its variants.
- The GUI tests are in a new module, `gui/src/workspace/image_paste_tests.rs`. The TUI had no image paste tests to keep green. The four tests of `logic::image_paste` are the first.
- When the note's group has no note open, the GUI image paste does nothing. The TUI paste always has a note.

## Amendment, 2026-12-10: build notes for Task 6

- `CONTEXT.md` names neither arboard nor a GUI clipboard rule, so it is unchanged.
- The Linux gates of `.github/workflows/check.yml` pass on 2026-12-11. The PowerShell install test and the cross-target `cargo check` need Windows and other targets, and did not run here.
- The hand checks are open. The user runs them.

## Amendment, 2026-12-11: review fixes

- The flash words of the image paste are shared constants in `logic::image_paste`: `IMAGE_PASTED` ("image pasted"), which both apps use, and `NO_NOTE_OPEN` ("no note open"), the terminal app's words for a note action with no note.
- `Workspace::paste_image` flashes `NO_NOTE_OPEN` when the editor's group has no open note. The review expected this case after a note is closed or deleted, but then the group shows its "No note open" empty state and does not draw the editor, so no paste key reaches it. The flash is a guard. The test `an_image_paste_with_no_note_open_makes_nothing` pins both: no file and no text through the window, and the notice on a direct call.
- On X11, GPUI offers the image formats before text and gives one entry, so a clipboard with an SVG and its text can come back as the SVG alone, and then nothing pastes. On Wayland the text comes too. This is read from the GPUI source, not run. The desktop app docs say that the text pastes "when your system offers that text".
- Two doc comments that the build moved onto the wrong items are back on `LAST_ON_SIDE` and `TextEditorComponent`.

## Amendment, 2026-12-11: a pasted image showed "image not found"

The user's hand check found that the link of a pasted image showed "image not found" in the GUI until the note was opened again. Cause: each editor lists the vault's attachments once for its note (`prepare_images` in `gui/src/editor_view/images.rs`), and the pasted file was saved after that listing, so the new link did not resolve. After a successful save, `Workspace::paste_image` now calls `relist_inline_images`, the route that file operations already use when they add, rename or delete an entry. The test `a_pasted_image_draws_without_a_reopen` failed with the user's message before the fix.

The terminal app draws no images, so its image paste does not have this bug.

## Amendment, 2026-12-11: the arboard adapter leaves the logic

Reviewer findings 5 and 6, approved by the user.

- `ArboardClipboard`, the shared `arboard` handle and its reconnect rule (now `with_arboard`), `with_app_clipboard` and the per-thread test fake moved from `tui/src/logic/clipboard.rs` to `tui/src/clipboard.rs`. `ArboardClipboard` is private there.
- The TUI editor component no longer keeps its own clipboard field. It borrows through `with_app_clipboard` for each editor call, so the TUI has one test fake. The test `an_address_copied_in_the_editor_is_the_suggestion` (clip dialog) copies in the editor and sees the address offered by the clip dialog. It fails when the editor uses a separate fake.
- `FakeClipboard` now holds what was last written, like a real clipboard. The test `the_fake_holds_what_was_written` pins it.
- `.github/scripts/check-logic-layer.sh` fails when code under `tui/src/logic/` names `arboard` or reaches `crate::clipboard`. Comment lines are skipped, so the note in `vim.rs` stays. Each of three temporary violations made the script fail.
- ADR 0080 has a dated amendment on where the adapter lives.
