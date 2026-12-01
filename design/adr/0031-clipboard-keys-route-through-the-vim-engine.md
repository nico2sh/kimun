# 0031. Clipboard keys route through the vim engine; `y`/`p` stay on the unnamed register

Date: 2026-07-29

## Status

Accepted

Amends ADR-0011 (see "Consequences").

## Context

ADR-0011 decided that the `vim` backend's **unnamed register** is engine-internal
and kept separate from the OS clipboard, which "stays on the existing `Ctrl-c/v`
textarea path". That separation is right. The routing claim was false.

The OS clipboard shortcuts live in `handle_textarea_key`
(`text_editor/mod.rs:1503-1535`). The vim engine runs *before* that function
(`text_editor/mod.rs:1965`), and in Normal/Visual it consumes every
Ctrl-modified char:

- Visual — `vim.rs:433,455-457`: `plain = NONE | SHIFT`; anything else → `NoOp`.
- Normal — `vim.rs:921-928`: falls to `Parsed::Nothing` → `NoOp` (`vim.rs:886`).

`NoOp` maps to `EventState::Consumed` (`text_editor/mod.rs:2000`), so the key
dies. Result: **Ctrl-C, Ctrl-X and Ctrl-V are unreachable in Normal and Visual
mode**. They work in Insert only, because Insert returns `PassThrough`.

This produced a confusing asymmetry: Ctrl-V with an *image* on the clipboard
works in every mode (the screen layer intercepts it as `EditorIntent::ImageProbe`
at `app_screen/editor_input.rs:228-238`, two layers above the engine), while
Ctrl-V with *text* silently does nothing outside Insert. Same key, opposite
outcomes depending on clipboard content.

Diagnosis was hard because the editor's clipboard path reports nothing: the
handle is built once as `Clipboard::new().ok()` (`text_editor/mod.rs:474`, so one
early failure disables the clipboard for the whole session), `set_text`'s error is
discarded (`text_editor/mod.rs:852`), and `paste_from_clipboard` returns silently
on all three failure modes (`text_editor/mod.rs:876-882`).

With the routing fixed, a second question follows: should `y`/`p` reach the OS
clipboard at all?

## Decision

**1. The engine owns the clipboard keys and defers the I/O.**

Ctrl-C / Ctrl-X / Ctrl-V parse into engine commands. The engine performs the
mode and selection transition itself, then returns
`VimHostAction::ClipboardCopy(String)`, `ClipboardCut(String)` or
`ClipboardPaste`. The host performs the `arboard` call.

`VimHostAction` is the existing "engine defers a host capability" valve
(`OpenPalette`, `OpenSearch`, `SearchNext/Prev` — `text_editor/mod.rs:2002-2021`).
Copy and Cut carry the selected text as a payload: the engine already owns the
vim-inclusive range, and having the host re-derive it via
`inclusive_visual_range` (`text_editor/mod.rs:861`) duplicates that knowledge
outside the engine.

**Nothing is destroyed before its replacement exists.** Copy is read-only and
Cut is unambiguous, but *Paste* is a two-step where the second step can fail for
ordinary reasons — an empty clipboard, an X11 hiccup — so the engine leaves the
range **selected** instead of cutting it, and the host's insert consumes the
selection atomically. Cutting up front would leave the user's text destroyed with
nothing in its place, unrecoverable through either channel (the OS clipboard is
what failed, and the unnamed register is deliberately untouched). The same rule
governs the image paste: see the `insert_at_cursor` note under Consequences.

For a **linewise** cut the buffer edit and the clipboard text are computed
separately. `select_lines_for_delete` — shared with `dd`/`cc` — consumes the
trailing newline, or the *preceding* one on the last line, so no blank remnant is
left; the clipboard independently gets the line bodies plus a trailing newline,
which is what another application expects regardless of which newline the buffer
edit happened to swallow.

**2. Mode semantics follow vim's `Ctrl-C` ≈ `Esc`.**

- Visual: Ctrl-C copies, then exits to Normal.
- Normal: Ctrl-C cancels any pending sequence (same as `Esc`, `vim.rs:911-914`).
  It is not a "copy the current line" shortcut.

A real selection cannot exist in Normal mode — every mouse event reconciles the
engine's mode from the live selection (`text_editor/mod.rs:2093-2098` →
`backend.rs:203-211`), so a drag enters Visual and a click leaves it. Copy
therefore always runs with the engine in Visual.

**3. Every OS-clipboard write reports its outcome.**

Copy flashes `"copied"` on success and `clipboard: {e}` on failure, using the
shared `components::yank` seam. The editor's own cached `Clipboard` field is
deleted; every access — both writes and the two reads (`get_text`, `get_image`) —
goes through one **process-wide** handle behind `components::with_clipboard`.

Three policies were in play and only the third is correct:

- **Per-component cached handle** (what the editor had). Its stated justification
  was false — it claimed the editor "copies on every selection change", but
  `copy_selection_to_clipboard` has exactly three call sites (Ctrl-C, Ctrl-X,
  right-click). Its real defect was that one failed `Clipboard::new()` at
  construction disabled that component's clipboard for the whole session,
  silently.
- **A fresh handle per call** (this ADR's first attempt, and what the `yank` seam
  already did). Wrong on Linux: on X11 `set_text` transfers *ownership* of the
  CLIPBOARD selection to this process and the contents are served on demand by
  arboard's thread, so dropping the handle immediately can lose what was just
  copied. arboard says so out loud — "Clipboard was dropped very quickly after
  writing (0ms); clipboard managers may not have seen the contents". Worse,
  `set_text` still returns `Ok`, so the flash reports success while the paste
  fails. This was caught only by using the feature on a real X11 session; the
  "path copied" flash had looked like proof it worked.
- **One process-wide handle, opened lazily, dropped on error.** Keeps ownership
  alive for as long as the app runs, and a failure is discarded rather than
  cached so the next attempt reconnects. This is the decision.

**4. `y` and `p` stay on the unnamed register. ADR-0011's separation stands.**

The reported symptoms — copy not reaching the OS clipboard, paste not arriving
from it — are fully explained by the routing bug. Once Ctrl-C/Ctrl-X/Ctrl-V work
in every mode, both directions are covered, and no evidence remains for changing
what `y`/`p` mean.

The two channels stay independent:

| action | writes | reads |
| --- | --- | --- |
| `y` / `d` / `x` / `c` | unnamed register | — |
| `p` / `P` | — | unnamed register |
| Ctrl-C (Visual) | OS clipboard | — |
| Ctrl-V (any mode) | — | OS clipboard |

So `y` then Ctrl-V pastes what the *browser* last copied, not the yank. That is
the point: no crossover, no heuristics about which buffer "meant" it.

## Considered Options

### Routing

- **Host pre-filter — intercept Ctrl-C/X/V before `vim_handle_key`.** Rejected:
  Ctrl-X calls `ta.cut()` (`text_editor/mod.rs:1522`) behind the engine's back,
  leaving it in Visual with a selection that no longer exists. Correcting that
  needs a mode-reset entry point that exists only to patch a desync the host
  itself caused.
- **Return `PassThrough` and reuse `handle_textarea_key`.** Rejected for the
  mutating keys, for the same desync. Ctrl-C alone would be safe (read-only), but
  splitting the three keys across two mechanisms buys nothing.

### `y` / `p` semantics

- **`clipboard=unnamed` (unnamed register *is* the OS clipboard).** Rejected: the
  unnamed register is filled by every delete and change, not just yank
  (`vim.rs:213-216`), so every `dd` would destroy whatever was copied from
  another application.
- **Named registers (`"+y`, `"*y`).** Deferred, unchanged from ADR-0011. It is the
  vim-correct answer and nothing here forecloses it, but it asks the user to type
  *more* keys than Ctrl-C to solve a problem Ctrl-C already solves.
- **Asymmetric mirroring — `y` writes to both, delete does not, `p` still reads
  the register.** Deferred with an explicit trigger: if yanking and then hunting
  for the text in another application becomes a recurring annoyance, this is the
  option to take. It is a change to `Registers::fill` plus one host action, not a
  redesign. Not built on speculation.

## Consequences

- **ADR-0011's final bullet is corrected.** Its *decision* — register separate
  from clipboard, `"+` deferred — is unchanged and reaffirmed here. Only its claim
  that the clipboard "stays on the existing `Ctrl-c/v` textarea path" was wrong:
  in Normal and Visual there was no such path.
- `VimHostAction` becomes the contract any future `"+`-register work extends: the
  engine names a clipboard operation, the host performs it. The engine still
  never links `arboard`.
- One clipboard policy across the TUI (a shared long-lived handle, flash the
  outcome) instead of two. The permanent-`None` trap disappears with the
  per-component field, and clipboard ownership survives the write.
- The handle lives in a `OnceLock<Mutex<Option<Clipboard>>>`, so clipboard access
  serializes across the app. Every call site is a discrete user action, so
  contention is not a concern; a poisoned lock rebuilds the handle rather than
  propagating the panic.
- **X11 ownership is why this is not a per-call handle.** A future reader
  "simplifying" `with_clipboard` back into `Clipboard::new()` at each call site
  would reintroduce a bug that passes every test and every success flash, and
  only shows up when pasting into another application.
- For the same reason, `with_clipboard` drops the handle only on errors that
  suggest the *connection* is bad. `arboard::Error::ContentNotAvailable` is a
  statement about the clipboard's contents, and it is the ordinary answer when
  `take_clipboard_image` probes a text clipboard — which happens ahead of *every*
  Ctrl+V. Treating it as a failure would release the selection ownership held
  from our own last copy, i.e. lose the copied text on the very next paste.
- `insert_at_cursor` replaces the selection, rather than the image-paste path
  doing it up front. The PNG encode and the attachment save can both fail (disk
  full, read-only vault, a sync conflict), and each failure returns without
  inserting anything — so an early cut would destroy the selection and leave only
  a save error to explain it. Replacing at insert time also keeps the vim-engine
  reconciliation (`take_selection_for_external_paste`) paired with the edit that
  justifies it.
- Ctrl-C/Ctrl-X fill **only** the OS clipboard — the unnamed register is left
  untouched, the mirror of `dd` not being allowed to clobber the OS clipboard.
  Pinned by `clipboard_chords_never_touch_the_unnamed_register`.
- A Ctrl-chord is no longer accepted as the target of a one-key continuation:
  `r` then Ctrl-C abandons the replace instead of overwriting with a literal `c`,
  and the same for `f`/`t` and the `i`/`a` object scope. That was a latent bug the
  clipboard work surfaced, not one it introduced.
- **Not fixed here**: pasting an image while in Visual mode still desyncs the
  engine. That path is intercepted at the screen layer
  (`app_screen/editor_input.rs:228`) and never reaches the engine, so it collapses
  the selection while the engine still believes it is in Visual. Tracked
  separately; pre-existing and orthogonal.
- Other clipboard actions still returned silently when there was nothing to act
  on (e.g. `yank_selected_path` with no row selected, `query_panel.rs:633-635`).
  The "always report" policy argues for closing those too; **ADR-0032** does, by
  moving the list-surface yank onto the row itself.
- `arboard` is built without the `wayland-data-control` feature (`Cargo.lock`
  lists `x11rb`, not `wl-clipboard-rs`), so Linux clipboard access goes through
  XWayland — which is why the X11 ownership semantics above apply even on a
  Wayland session. This was investigated and ruled out as the cause of the
  original routing bug, but it remains the first thing to check for any
  *platform-specific* clipboard report.
