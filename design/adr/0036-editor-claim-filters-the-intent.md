# 0036. An editor claim filters the Intent; ownership is not re-asserted below the classifier

Date: 2026-07-29

## Status

Accepted

Extends the input-precedence design recorded in `app_screen/editor_input.rs`'s
module doc; interacts with ADR-0033 (the find bar).

## Context

`classify` is a pure function over an `InputCtx` snapshot, so the screen's input
precedence is table-tested rather than living as statement order in a handler.
That seam is sound. Its *snapshot* is not: `InputCtx` carries five fields, and
none of them says an editor-internal surface is currently holding input.

The consequence is that ownership gets decided again, further down, once per
event kind. The **find bar** made this visible within a single change:

- Bare `Space` on the vim backend was stolen by the leader tier, making
  multi-word patterns untypeable. Fixed by making `space_leads()` return false
  while the bar is open — i.e. by smuggling the bar's state into the snapshot
  through the nearest differently-named field.
- A bracketed paste landed in the buffer behind the open bar. Fixed inside
  `paste_text`.
- A mouse drag moved the cursor off the **current match** and overwrote the
  selection marking it — reachable as a panic. Fixed inside `handle_mouse`.

Three fixes, three places, one missing fact. A fourth instance was still live
when this ADR was written and was found by probing the classifier directly:
with the editor focused — which is exactly the state when the bar is open —
`Ctrl+B` classifies as `Op(ApplyText(Bold))`. **Typing a find pattern and
pressing Ctrl+B emboldens the note.** The bar never sees the key, because the
screen executes the intent and never reaches the editor.

## Decision

`InputCtx` gains an **editor claim**: `EditorClaim { None, FindBar, Autocomplete }`.

**The claim is a filter over the produced `Intent`, not a new tier.** `classify`
runs exactly as before; a final step consults the claim and rewrites intents the
holder does not allow into `EditorIntent::Panel { fallback: None }` — the
existing default, which routes to the focused panel, which is the editor, which
already routes to its holder.

That draws the line deliberately: **a claim decides ownership; the holder decides
behaviour.** Delivery logic stays with the holder (`paste_text` still routes a
paste into the focused field); ownership logic leaves the holder entirely.

One exception to the rewrite target: a blocked **mouse** event becomes
`EditorIntent::Consume`, not the panel default. The other blocked intents have a
holder that wants them — a paste belongs in the focused field, a character
belongs in the pattern. A click does not: the bar has nothing to do with it, and
delivering it would put the cursor back where the guard was removed from.
Scrolling stays allowed, because it moves the viewport rather than the cursor.

**The rule is an allow-list, exhaustive over `EditorIntent`.** A new variant
defaults to *blocked*, so a mistake shows up as a key that appears to do nothing.
Under a block-list a new variant would default to allowed and silently edit the
note — which is precisely how `Ctrl+B` got here.

The holder is named rather than counted, because the two holders block different
things:

| intent | FindBar | Autocomplete |
| --- | --- | --- |
| `LeaderKey`, `Panel`, `Overlay`, `ToggleOverlay`, `OpenOverlay`, `Consume` | allow | allow |
| `Op(nav)` — drawer, focus, journal, file ops, Ask | allow | allow |
| `Op(ApplyText)` | block | block |
| `EditorPaste`, `ImageProbe`, `FollowLink`, `LeaderStart`, `Mouse` | block | allow |

A pending leader sequence still outranks a claim (spec §8a), as does the global
Quit tier in `main.rs`.

## Considered Options

- **A claim tier inserted after the leader.** Rejected: it reorders a precedence
  whose order is the thing the existing tests pin, to express a rule that is not
  really about order — every tier below the leader is affected, not a contiguous
  run of them.
- **A method on `EditorOp` only, checked inside the shortcut tier.** Rejected:
  `EditorPaste`, `ImageProbe` and `FollowLink` are `EditorIntent` variants at
  tiers 2–4, so this leaves three tiers to be patched separately — the exact
  pattern that produced the three defects above.
- **A bool, `editor_holds_input`.** Rejected: this is the shape that produced
  `space_leads`. A bool answers one tier's question, and then becomes the
  smuggling route for a fact it was not named for.
- **A new `EditorIntent::Claimed` variant** dispatched to the holder explicitly.
  Rejected: more legible at the seam, but it builds a second delivery path
  alongside the panel default that already works.

## Consequences

- Two of the three below-seam patches are deleted: `space_leads()` returns to
  being a pure vim-mode fact, and `handle_mouse`'s bar guard goes. `paste_text`'s
  branch stays, reclassified as the holder's behaviour rather than a guard.
- `handle_textarea_key`'s find-bar check is deleted as already-dead code: its one
  production caller is `handle_input`, which checks the bar earlier, before the
  vim engine. Fifteen test call sites drove `handle_textarea_key` directly and so
  kept it alive — tests reaching past the interface hid the redundancy. They now
  go through `handle_input`, and ten of them failed the moment the dead branch
  was removed, which is what "reaching past the interface" costs.
- Two tests moved rather than changed. `space_leads` suppression and the mouse
  guard were asserted against the editor; both behaviours now live in the
  classifier, so their tests live there too — alongside five more covering the
  rest of the table. Behaviour that moves takes its test with it.
- Every future `EditorIntent` variant must answer "is this allowed under a
  claim?". That is a new obligation at a seam that had none, and it is the point:
  the question was always being answered, just implicitly and in the wrong place.
- **Known gap, deliberately out of scope.** `Ctrl+V` does nothing in the find bar
  and still will not: it classifies as `ImageProbe`, finds no image, reclassifies,
  reaches the bar, and dies as an unhandled Ctrl-chord in `SingleLineInput`. Only
  a terminal bracketed paste reaches the field. The claim makes fixing this
  possible; it does not fix it.
