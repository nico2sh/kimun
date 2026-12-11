# 0080. One clipboard per app, lent to each editor call

Date: 2026-12-10

## Status

Accepted on 2026-12-10. Spec: `design/specs/2026-12-10-clipboard-seam-design.md`.

## Context

The GUI process uses two clipboard stacks. The shared editor logic (`tui/src/logic/clipboard.rs`) uses arboard for copy, cut, vim yank, paste and the image probe. The GUI's own copies (Copy path, the link menu, Ask) and every gpui-kit text field use the GPUI clipboard.

On Wayland, arboard reads its pipe with no timeout on the calling thread, and GPUI serves its own selection only from the main loop. So a GPUI copy followed by an editor paste through arboard hangs the app for good. The user must kill it and can lose unsaved work. X11 does not hang, but the two stacks also show different notices.

The user decided on 2026-11-12 that each app must have one clipboard, and confirmed it on 2026-12-10.

The logic reads the clipboard in the middle of a key or a press, for example on Ctrl+V or a vim `p` with a count. It needs the answer at once. A GPUI read needs the app context, which only lives for the length of one call.

## Decision

1. The logic defines a small `Clipboard` interface: read text, read an image, write text. The logic never names arboard or GPUI.
2. The frontend lends a clipboard to each editor call that can copy or paste (the key and pointer calls). The GUI builds a short-lived GPUI adapter around its app context for each call. The TUI passes an arboard adapter. Tests pass a fake.
3. In the GUI, every clipboard use goes through GPUI: the editor, image paste, the GUI's own copies and the kit text fields. In the TUI, every use goes through arboard.
4. Every copy goes through one helper on the lent clipboard, which writes the text and shows the notice.
5. The GPUI adapter decodes a clipboard image into the same RGBA image that arboard gives. The save path of a pasted image stays in the shared logic and does not change.

## Considered options

- The editor keeps a clipboard object from its creation. Rejected: no object can keep the GPUI app context, so it cannot work in the GUI.
- The logic asks and the frontend answers: a copy becomes a request, and a paste becomes "I need the clipboard", after which the frontend calls `paste(content)`. Rejected: a paste becomes two steps, and a vim paste with a count, a register or a dot-repeat must then pause and resume across them.
- Keep arboard for image reads in the GUI. Rejected: it keeps a second stack in the GUI, and on Wayland that path can still hang after a GPUI copy.
- Read only the GUI editor's text paste through GPUI (the reviewer's smaller option). Rejected as the end state, because the GUI keeps two stacks. It is a subset of this decision.

## Consequences

- The editor's key and pointer calls take one more argument, and every caller in both apps changes.
- No test can reach the real OS clipboard, because tests never build a real adapter. The fake replaces `capture_clipboard_writes` and `set_test_clipboard_text`.
- The GPUI image read was never run on Linux or Windows before this decision. The manual test by hand must cover a pasted image on each platform.
- The Linux primary selection (middle-click) stays out of both apps.

## Amendment, 2026-12-11: where the terminal app's adapter lives

The first build kept the arboard adapter in `tui/src/logic/clipboard.rs`, which broke decision 1. It now lives in `tui/src/clipboard.rs`, outside the logic. The logic keeps the `Clipboard` trait, its helpers and the test fake. `.github/scripts/check-logic-layer.sh` fails when code under `tui/src/logic/` names `arboard` or reaches `crate::clipboard`.

In the terminal app, every copy and paste borrows the clipboard through one function, `with_app_clipboard`, the editor component included. Under test that function lends one fake per thread, so a test can follow a copy in one part of the app into a read in another.
