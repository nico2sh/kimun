# 0033. Find and replace is one bar shared by both backends, not an ex-command line

Date: 2026-07-29

## Status

Accepted

Extended by ADR-0034 (capture expansion) and ADR-0035 (the replace preview).

## Context

The built-in editor already had a find bar: one reserved bottom row holding a
`SingleLineInput`, opened from two places that converge on the same call —
`/` in the vim emulation (`VimHostAction::OpenSearch` → `open_or_advance_search`)
and the configurable `FindInBuffer` shortcut. Adding replace raised the obvious
question of whether it should arrive as vim's `:%s/term/replacement/`.

It cannot, cheaply. There is no ex-command line in the vim emulation: `:` is
bound to `VimHostAction::OpenPalette` and opens the **command palette**. Adding
`%s` means a new mode, a new parser (ranges, flags, delimiter escaping), and
rebinding `:` — and it would serve only vim-mode users, leaving `FindInBuffer`
users needing a second surface anyway.

Two further facts shaped the decision. The find pattern has **always** been Rust
regex (`Regex::new(query)`), never vim regex — `\v`, `\zs`, `\%V` have never
worked in this bar. And `Enter` already meant two different things depending on
the backend: next-match in textarea mode, confirm-and-close in vim mode.

## Decision

Replace lives in the **find bar**, as a second input revealed on demand — by the
`ReplaceInBuffer` action or by `Tab` from an open bar. A find-only bar is
unchanged and never widens.

Where vim fidelity and cross-backend consistency conflict, **consistency wins**.
Concretely, with the replace field revealed the key map is the same on both
backends:

| key | find-only | replace revealed |
|---|---|---|
| `Enter` | next match | replace current match, advance |
| `Shift+Enter` | previous match | skip — advance without writing |
| `Ctrl+A` | — | replace all |
| `Esc` | close, **keep** pattern | close, keep pattern |

`Enter` in find-only mode is now next-match on **both** backends; the vim
special case that closed the bar is gone. `Esc` no longer wipes the pattern, so
vim's `n`/`N` survive closing the bar — previously only the `Enter` path
preserved them, and `Esc` silently killed them.

Scope is the whole buffer, always (`%s` semantics). Case handling is vim's
**smartcase**: an all-lowercase pattern compiles with `(?i)`, any uppercase makes
it case-sensitive, and the bar shows which is in effect.

`Ctrl+A` shares its chord with the editor's select-all, resolved by focus — the
same pattern ADR-0032 established for `Ctrl+Y`. `ReplaceInBuffer` ships with no
default chord (the Ctrl-letter namespace is full); it is reachable via `Tab`, the
leader, and the palette, as `ToggleQueryPanel` already is.

The bar grows to **two rows** while replacing: row one is the pattern and what it
matches (case indicator, live match count, regex errors), row two is the
replacement and what will happen to it.

## Considered Options

- **A real ex-command line.** Rejected: new mode + new parser + rebinding `:`
  away from the palette, to serve one backend, in a bar whose pattern language
  was never vim's to begin with.

- **Per-backend behaviour (vim keys for the vim backend, editor keys for the
  textarea backend).** Rejected deliberately: two key maps over one widget is
  the thing that already made `Enter` ambiguous. The users of this editor pick a
  backend for how they *type text*, not for how a search box behaves.

- **Replace scoped to the selection.** Rejected for now: `self.selection` is a
  single field serving both the visual-mode/mouse selection and the current-match
  highlight, and opening the bar overwrites it on the first keystroke. Adding it
  later means capturing a range at bar-open time, before that happens — additive,
  and deliberately not designed around today.

## Consequences

- Vim users lose `/foo<CR>` landing on the first match: incremental search
  already parks the cursor there, so `Enter` advances to the second. Accepted —
  `Shift+Enter` steps back, and the alternative was dropping the live preview.
- Vim users gain a working `Esc` (pattern survives; `n`/`N` still repeat).
- The match highlighter had to be rebuilt on the compiled pattern, and moved
  out of the cell post-pass entirely. It previously used
  `preview_highlight::match_ranges` over a lowercased literal needle, so it
  painted case-insensitive substring hits while stepping walked case-sensitive
  regex matches. Fixing the case axis alone was not enough: that post-pass runs
  over text reconstructed from *drawn cells*, where markdown sigils are already
  concealed, so `[[` or `# ` counted and stepped to matches it could never
  paint and `^`/`$` anchored to the visual row rather than the line. Find
  matches are now painted during line rendering from logical coordinates, the
  same mapping the selection uses, so the count, the stepping and the highlight
  cannot describe different matches. The vault-search **needle** emphasis still
  uses the post-pass — it is a literal-substring feature with no stepping to
  disagree with.

  Two further ways the stepping could disagree with the count were found later,
  when the engine changed hands, and both are closed here rather than in a
  private doc comment — because "wraps around" is a user-visible contract shared
  by the bar, the replace stepper and vim's `n`/`N`. **Search wraps**: the scan
  visits the cursor's row twice and the second visit is the wrap, so a match
  behind the cursor on that row is reachable; pressed on the only match, `n`
  re-offers it and the cursor stays put, which is vim's "search hit BOTTOM,
  continuing at TOP". **A match that starts inside a grapheme cluster is skipped,
  not fatal**: such a start has no addressable position, and abandoning the scan
  there reported "no match" beside a count that said otherwise.
- The **undo group** facility this feature needed also fixed a pre-existing
  wart it did not cause: the vim case operators (`guu`, `gUU`, `g~`) are a cut
  plus an insert, so they always took two `u` presses to revert. The test
  documenting that was literally named `guu_undoes_in_one_step`.
- Multi-line patterns are impossible: `Search::matches` runs `find_iter` per
  line, so `\n` never matches and `^`/`$` anchor per line. Consequently the
  replace field (a `SingleLineInput`) cannot introduce newlines either, so
  **replace-all never changes the buffer's line count** — which is what makes
  cursor restoration after a replace-all trivially correct on the row.
- The nvim backend is untouched. The bar is textarea-only, and nvim's native `/`
  and `:%s` are better than anything here; `ReplaceInBuffer` is a silent no-op
  there, as `FindInBuffer` already is.
- The bar now **mutates the buffer**, which changed the cost of things it had
  always done. It consumes every key, so `Ctrl+Z` / `Ctrl+Y` had to be routed
  explicitly — otherwise undo was unreachable until the user thought to press
  `Esc`, on a note the bar had just rewritten. It suppresses the vim
  Space-leader while open: opening the bar does not change the vim mode, so the
  app-level leader tier, which runs before the editor panel sees the key, would
  otherwise swallow every space typed into a pattern or replacement.
- "The bar intercepts every key" was only ever implemented for key events.
  Mouse events and bracketed paste reached the editor directly — a click moved
  the cursor off the **current match** and overwrote the selection marking it,
  and a paste wrote into the buffer behind the bar, leaving the match count
  describing text that no longer existed. Mouse input is now ignored while the
  bar is open (scrolling excepted — it moves the viewport, not the cursor), and
  paste goes into the focused field, which is what the user meant anyway.
- An **undo group** is 0, 1 or 2 history entries, not always 2. `insert_str`
  skips the delete half on an empty selection (a zero-width match like `\b`) and
  the insert half on an empty replacement, and it returns `false` in the latter
  case *after* having deleted — so neither the entry count nor "did the buffer
  change" can be assumed from it. Both are derived instead.
- A counted vim undo (`3u`) stays entry-wise rather than group-wise: the engine
  has already popped its entries before the host can consult the group, so
  adding the group's remaining pop on top would undo *past* it.
- `set_text` clears the bar and the undo groups. Both described the previous
  buffer, and a surviving `armed_empty` would let one `Ctrl+A` delete every
  match in a note the user never armed — skipping the confirmation it exists to
  force.
