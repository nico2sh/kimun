# 0043. Following a link with the mouse is a double-click, not a modifier-click

Date: 2026-08-05

## Status

Accepted. Amended 2026-11-19: Ctrl+click and Alt+click now also follow in the
TUI, and the GUI follows on the primary modifier (see **Amendment** at the end).
Amended 2026-12-10: in the GUI editor a double-click selects a word, and only
the primary-modifier click follows (see the second amendment).

## Context

A plain left-click on a `[[wikilink]]`, a markdown link, or a `#tag` in the
editor follows it (`tui/src/components/text_editor/mod.rs`). Two complaints:

- **The cursor cannot be placed inside link text with the mouse.** Clicking into
  `[[some note]]` to edit the words navigates away instead.
- **A stray click on an external URL leaves the app.** `open::that_detached`
  hands off to the OS browser, which takes the focus with it. A `#tag` is worse
  still: it opens a `NoteBrowserModal` over the editor, stealing all input.

The obvious fix is the one every IDE uses — Ctrl+Click, or Cmd+Click on macOS.
Neither is available in a terminal:

- **Cmd+Click cannot exist.** xterm mouse reporting (SGR, modes 1000–1006)
  encodes exactly three modifier bits: Shift (4), Alt (8), Control (16).
  crossterm 0.29's `parse_cb` reads those three and no others. There is no Super
  bit to set, so no terminal can send the gesture and no parser could read it.
  Independently, macOS terminals consume Cmd+Click for their own URL opening, so
  it would never be forwarded even if the encoding existed.
- **Ctrl+Click is macOS's right-click.** Terminal.app and iTerm2 both synthesise
  a right-click from Ctrl+Click *before* mouse reporting, so the application
  receives `Down(Right)` — already bound to the note context menu. The chord
  would follow a link on Linux and open a context menu on macOS.
- **Shift+Click never arrives.** Most terminals use Shift to bypass application
  mouse reporting entirely — the escape hatch ADR 0015 documents and relies on.
- **Alt+Click** is forwarded on Linux and Windows, but Terminal.app requires
  "Use Option as Meta key" (off by default) and iTerm2 rebinds Option+click.
  It fails silently on the platform the request came from.

A double-click needs no modifier bit and no terminal cooperation beyond the
mouse reporting kimün already requires, so it behaves identically on all three
supported platforms.

## Decision

**Following a link or a label with the mouse is a double-click — two left
clicks on the same cell within 400 ms. A single click only places the cursor.
The double-click produces `EditorIntent::FollowLink`, the same intent Ctrl+N
produces, so keyboard and mouse follow through one path.**

- The gesture rule lives in a module that holds no clock: the caller passes
  `now`, mirroring `TypingRun`. It records `(column, row, Instant)` and answers
  a bool, which reaches the classifier through `InputCtx`.
- **Doubleness is an input to classification, not an output.** It selects
  between `EditorIntent::Mouse` and `EditorIntent::FollowLink`; no intent
  variant names the gesture that produced it. An **Intent** says what an event
  *means*, and "a double-click happened" is not a meaning.
- **The same cell exactly, no tolerance.** The terminal grid is coarse enough to
  absorb ordinary hand drift for free. A ±1 tolerance would make two deliberate
  clicks on adjacent characters — nudging the cursor one column over — navigate,
  which is the bug this decision exists to fix.
- **The tracker resets after firing**, and on any drag, key, or focus change.
  Without the reset, a third click reads as a second double against the second
  click — and by then the first double has already opened a *different note*
  under the pointer.
- **Neither the release nor pointer motion resets the run, but a scroll does.**
  A press is always followed by a release, and `EnableMouseCapture` turns on
  any-event tracking (`?1003h`), so a `Moved` also arrives for every pixel of
  travel. Both are noise between the two presses rather than actions, and
  ending the run on either means no double-click can *ever* complete — which
  is exactly how the first implementation shipped broken. Drift is already
  covered by requiring the same cell, so both can simply be ignored. A scroll
  is the opposite case: it moves no cursor, but it moves the *viewport*, so the
  same cell now shows different text and a second press there would follow a
  link the user never saw.

  Note that the button in a release carries no information: SGR encodes every
  release as button 3, which crossterm surfaces as `Up(Left)` whichever button
  was let go (`parse_cb`). A rule that tried to distinguish "left released"
  from "right released" would be reading a constant.
- **Which mouse events end a run is `ClickRun`'s policy, not the screen's.**
  It lived in `EditorScreen::track_click` first, where testing it would have
  meant constructing a whole screen — so it was not tested, and the release bug
  survived a green suite. The screen now answers only the one question the run
  cannot answer for itself ("did this land in the editor column"), and the
  policy is tested against real event sequences.
- **400 ms**, against `TypingRun::IDLE`'s 750 ms. That threshold measures a
  *pause* (how long before a human stops feeling they are still typing); this
  one measures a *deliberate burst*. macOS and Windows default to 500 ms, GNOME
  to 400 ms.
- Because click 1 places the cursor and click 2 must land on the same cell, the
  executor's `link_at_cursor()` reads the clicked cell without click 2 ever
  reaching the editor. **The same-cell rule and the single follow path are
  load-bearing for each other** — relaxing either breaks the other.

## Considered Options

- **Ctrl+Click.** Rejected: arrives as a right-click on macOS, where kimün
  already shows a context menu. A gesture that follows a link on one platform
  and opens a menu on another is a worse bug than the one being fixed.
- **Cmd+Click.** Rejected: not representable in the mouse protocol at all.
- **Alt+Click.** Rejected: works on Linux and Windows, fails silently on macOS
  unless the user has changed a terminal preference.
- **Keyboard only — drop mouse follow entirely.** Rejected: the complaint was
  that clicking does the *wrong* thing, not that the mouse should stop working.
- **Untimed click-again, as `search_list` does.** `search_list` activates a row
  on a second click with no time window at all, guarded only by "the row was
  selected by a click, not by keys". Rejected here: in a list a row has one
  meaning and activation is the natural second step, whereas in the editor a
  link cell has two meanings and gets clicked repeatedly during editing. Without
  a window, any two clicks on the same cell — minutes apart — would navigate.
  The rule adopted here *is* the list idiom plus a clock, and the clock is
  exactly what separates a deliberate burst from two unrelated cursor
  placements.
- **A config toggle to restore single-click follow.** Rejected: see below.

## Consequences

- **No config toggle, unlike ADR 0015.** That decision needed one because mouse
  capture takes away a terminal-native capability the app cannot replace. Here
  nothing is lost: `FollowLink` is bound to Ctrl-N by default plus Ctrl+Enter,
  the footer already advertises it whenever the cursor sits on a link or label,
  and the mouse can still follow. The gesture moved; the capability did not.
- **Mouse-origin `FollowLink` must be swallowed under an editor claim**, where
  key-origin `FollowLink` is delivered to the holder — the find bar is a text
  field, so Ctrl+Enter belongs to it but a click does not. The claim filter's
  `FollowLink` arm therefore branches on the event kind, as the `Mouse` and
  `LeaderStart` arms already do.
- **The classifier cannot hit-test panels**, so a double-click follows only when
  the editor is focused and the press landed on the note buffer. That second
  condition is `PanelSet::is_note_buffer_cell`, and it is *not* merely
  geometric — it also requires that the editor area is showing the note and
  that the mouse drives the cursor at all. The first implementation asked only
  "is this cell in the editor column", and each missing condition was a defect:

  | Missing condition | What went wrong |
  | --- | --- |
  | Editor area shows the note | Any double-click in an attachment preview spawned an external viewer; one in the Ask workspace was swallowed, losing the press and skipping the Sources sync |
  | Mouse drives the cursor | Under **nvim** a press never moves the cursor, so a double-click anywhere followed the link at the *keyboard* cursor |
  | Off the divider | A divider press never changes focus, so it would pair against stale focus |

  The deleted `result == EventState::Consumed` guard in the old click-follow
  block had quietly covered the first two by asking the editor whether it had
  handled the press. Replacing it with a geometric test dropped that meaning;
  the named predicate restores it explicitly.
- **An open overlay ends the run**, rather than merely failing to extend it. The
  classifier already gives an overlay precedence, so no follow can fire while
  one is open — but a modal is drawn over the editor column and a `SearchList`
  activates rows on its own click-click, so presses left in the run would pair
  with the first one landing after the overlay closed.
- **A follow that finds nothing falls back to the press.** `FollowLink` reports
  whether it followed anything, and a mouse-origin one that did not is re-run as
  `EditorIntent::Mouse` — the same fallback-on-runtime-outcome shape
  `ImageProbe` uses. Otherwise the second click of a double is a silent no-op
  anywhere but on a link, and the gesture is claimed buffer-wide for something
  that did not happen.
- **A mouse-origin follow is filtered as a press under any editor claim**, not
  just the find bar: swallowed by the bar, delivered under the autocomplete
  popup so it can dismiss itself. Only the key-origin follow keeps the
  deliver-to-the-holder treatment Ctrl+Enter needs.
- A future contributor should not add Ctrl+Click "for parity with IDEs". It is
  broken on macOS by construction, not by oversight — the same wall ADR 0015
  ran into from the other side.

## Amendment (2026-11-19): a modifier-click as a second gesture

The double-click stays the gesture that works on every platform, and nothing
above about why it is the default has changed. A modifier-click was added next
to it because it works where the terminal delivers it, and users expect it:

- **TUI: Ctrl+click or Alt+click** follows in one press (`ClickRun::observe`
  returns true, and the executor places the cursor first, since there is no
  earlier press to have done it). The classifier skips its editor-focus test for
  these, because the press that would have focused the editor is the press
  itself. On macOS, Ctrl+click is still a right-click and Alt+click still needs
  "Use Option as Meta key", so double-click is what macOS users rely on.
  "A future contributor should not add Ctrl+Click" above is superseded: it is
  added, knowingly, as an extra gesture and not as the only one.
- **GUI: the primary modifier** (`Platform::primary`: Cmd on macOS, Ctrl
  elsewhere) follows in one press. The GUI gets real modifier flags from the OS,
  so Cmd+click works there. The press is a normal press that is also followed,
  and with the find bar open it is an ordinary press, as in the TUI.

## Amendment, 2026-12-10: the GUI double-click selects a word

In the GUI editor, a double-click no longer follows. It selects a **word**, and
a triple-click selects the whole line with its line break, as in other desktop
editors and in the GUI's own text fields. The primary-modifier click (Cmd+click
on macOS, Ctrl+click elsewhere, added by the 2026-11-19 amendment) is now the
only mouse gesture that follows in the GUI editor. This covers links, labels,
footnote markers, inline images and remote images.

- **Why the GUI can drop the double-click.** This ADR chose the double-click
  because a terminal cannot deliver Cmd+click and delivers Ctrl+click as a
  right-click on macOS. The GUI receives real modifier flags from the OS, so
  the reason does not apply there. The GUI also had no users at this date, so
  the change breaks no habit.
- **The hand cursor shows only while the modifier is held.** Over a follow
  target, the GUI editor shows the I-beam, and the hand only while the primary
  modifier is down. The hand tells the user what a click does. With the find
  bar open, Cmd+click is an ordinary press, so no hand shows. The read-only
  views keep the hand without a modifier, because a plain click follows there.
- **The GUI uses the platform's click count, not `ClickRun`.** The same-cell,
  400 ms rule above protected a follow from two nearby clicks. Word selection
  needs no such guard, and the platform count uses the user's own
  double-click time and movement tolerance, as the text fields do.
- **The TUI is unchanged.** Its double-click still follows, for the reasons
  in the Context section, and it has no word or line selection by click.

Rejected: keep the double-click as follow on a target and select a word
elsewhere. The user could then not select link text by a double-click, and a
triple-click on a link line would need a special case, because a fired double
starts over.

The read-only follow guard also uses only the platform's count: the 400 ms
same-cell rule is gone from the GUI.
