# One clipboard per app

Date: 2026-12-10. Status: approved by the user on 2026-12-10.

ADR: `design/adr/0080-one-clipboard-per-app-lent-to-each-editor-call.md`.

## Intent

Each app must have one clipboard path, so every copy and paste goes through the same code and shows the same kind of notice. In the GUI that path is GPUI, because the gpui-kit text fields already use it. In the TUI it stays arboard.

The main reason is a hang on Wayland. Today a GPUI copy followed by an editor paste through arboard freezes the GUI for good, and the user can lose unsaved work. The second reason is consistency: the two stacks show different notices.

## Findings that shaped the design

- The shared logic clipboard is `tui/src/logic/clipboard.rs`: `with_clipboard`, `yank` (write and notice), `read_text`, `read_text_quiet`, `read_image`. Its test helpers are `capture_clipboard_writes` and `set_test_clipboard_text`.
- The logic editor touches the clipboard in six places in `tui/src/logic/editor/editor.rs`: copy, cut, vim yank, the right-click copy, the text paste and the image probe (`take_clipboard_image`). Each one runs in the middle of a key or a press.
- GUI writers through GPUI: `row_menu.rs` (Copy path), the list row yank in `workspace.rs`, `link_menu.rs`, `route.rs`, `editor_view/remote.rs`, `ask.rs`, `ask/footer.rs`. GUI readers through GPUI: the find bar paste in `editor_view/keys.rs`, `ask.rs`, `clip_entry.rs`. The GUI read-only and peek copies go through arboard (`Workspace::copy_to_clipboard`).
- TUI users of the logic clipboard: `app_screen/editor.rs`, `components/ask_sources.rs`, `components/ask_thread.rs`, `components/dialogs/clip_dialog.rs`, `components/mod.rs`, `components/text_editor/mod.rs`, `logic/editor/claim.rs`.
- GPUI gives a clipboard image as encoded bytes and a format. arboard gives decoded RGBA. The GUI `image` crate already decodes some raster formats for inline images.

## Goals

1. In the GUI, every clipboard read and write goes through GPUI, image paste included.
2. In the TUI, every clipboard read and write goes through arboard, with the same behavior as today.
3. Every copy in both apps shows a notice.
4. No test reaches the real OS clipboard.

## Non-goals

- The Linux primary selection (middle-click). Neither app reads or writes it.
- New clipboard features, such as rich text or copying images out of the app.
- A change to the gpui-kit text fields. They already use GPUI.

## Approaches

- A. The frontend lends a clipboard to each editor call. The logic defines a small interface, and the GUI builds a GPUI adapter around its app context for each call. Synchronous, so vim paste with a count or a dot-repeat works as today. The cost is one more argument on the editor's key and pointer calls.
- B. The editor keeps a clipboard object from its creation. It cannot work in the GUI, because no object can keep the GPUI app context.
- C. The logic asks and the frontend answers. A paste becomes two steps, and the vim engine must pause and resume a paste across them.

The user chose A. ADR 0080 records it.

## Decisions

### The seam

1. The logic defines a `Clipboard` interface with three operations: read text, read an image (as the existing `ClipboardImage`, RGBA and size), and write text. It lives in `logic::clipboard`.
2. The logic editor's calls that can copy or paste take a lent `Clipboard`. The six uses in `editor.rs` go through it.
3. One helper on the lent clipboard writes the text and shows the notice. It replaces `yank`. Every copy in both apps calls it.

### The GUI

4. The GUI has one GPUI adapter. It is built around the app context for each call and dropped after it.
5. Every GUI clipboard use goes through it. The editor and the find bar paste use it. The read-only and peek copies, Copy path and the list row yank use it. The link menu, `route.rs`, the remote image menu, Ask and the web clip entry use it.
6. The adapter decodes a clipboard image into the RGBA `ClipboardImage`. Each format that the GUI `image` crate can decode works. A format it cannot decode, or an SVG, counts as no image, so the paste falls back to text.
7. A paste with nothing to read does nothing and shows no message, because GPUI gives no reason.
8. After the build, no GUI code path calls arboard.

### The TUI

9. The TUI has one arboard adapter. It holds today's shared handle, reconnect rule and error notice.
10. Every TUI clipboard use goes through it. The TUI behaves exactly as today.

### The notice

11. Each copy keeps today's words for its action: "copied", "cut", "path copied" and the other "<thing> copied" labels. GUI copies that show no notice today get one, with a word that names what was copied.

### Tests

12. One fake adapter serves every test. It records writes and returns a set text or image. It replaces `capture_clipboard_writes` and `set_test_clipboard_text`.
13. Tests never build a real adapter, so no test reaches the OS clipboard.

## Left to the builder

- The exact names and signatures. Whether the clipboard rides as its own argument or inside a context value that the calls already take.
- Whether to put arboard behind a default cargo feature of `kimun-notes`. Then the GUI build does not link it, and the compiler proves decision 8. If this is cheap, do it.
- Which `image` crate formats to turn on for clipboard images. macOS often gives PNG or TIFF, and Windows often gives BMP.
- The split into tasks.

## Tests

- Logic: each of the six editor uses writes to or reads from the fake, with the right notice.
- Vim: `p` with a count, a register and a dot-repeat read the fake once per paste, as today.
- GUI: a copy in each GUI place lands in the fake and shows its notice. A paste reads the fake. An image in each supported format pastes as an attachment. An undecodable image falls back to text.
- TUI: the existing clipboard tests pass on the fake.
- Hand check: on Wayland, copy in a kit text field, then paste in the editor, with no hang. Paste a screenshot in the GUI on macOS, Linux and Windows.

## Amendment, 2026-12-10: the GUI test clipboard and the image save path

The planner found two facts that the decisions above did not name. The user settled the first one on 2026-12-10.

14. The GUI tests use the in-memory clipboard of the GPUI test platform. They run the real GPUI adapter against it, so the adapter and its image decode get tests too. The fake adapter of decision 12 serves the logic and TUI tests. No test reaches the OS clipboard, so decision 13 holds.
15. The GUI has no image paste today, and the save path of a pasted image lives in the TUI screen code (`try_paste_image` and `encode_rgba_to_png` in `tui/src/app_screen/editor.rs`), not in `logic`. The build moves that path, without a change in behavior, into a `logic` module that both apps call. This is what ADR 0080 decision 5 needs for the GUI.
