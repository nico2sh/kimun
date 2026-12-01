# 0035. The replace preview is a synthetic snapshot, not a buffer edit

Date: 2026-07-29

## Status

Accepted

Extends ADR-0033 (the find bar's replace field).

## Context

Typing a replacement should show what the note will look like afterwards. The
naive implementation applies the replacement to the buffer and undoes it on every
keystroke. That is wrong here for three separate reasons: it churns the
`TextArea` history that ADR-0033's undo grouping depends on, it advances the
content revision (invalidating the parse cache and marking the note dirty), and
it means a crash or a missed undo leaves a half-previewed note on disk via
autosave.

The render path offers a better seam. `snapshot_from_backend` is the single
producer of the frame's `EditorSnapshot`, and `view.update(&snap, …)` derives
markdown parse, word wrap, and paint from it. The snapshot's lines are already a
`Cow` with an owned arm — the nvim backend builds an owned snapshot every frame.

## Decision

The preview is produced by substituting matches into the **frame snapshot**, not
into the buffer. The `TextArea` is never touched, so autosave, revisions, dirty
tracking, and undo all continue to read the real note and are structurally
incapable of seeing the preview.

Two constraints hold this together:

- **One snapshot producer.** The substitution happens inside the existing
  producer. A second snapshot source would reintroduce exactly the divergence the
  single-producer comment in `render` exists to prevent.
- **Preview identity, not buffer identity.** `view.update` gates parse-cache
  rebuilds on `content_revision`. The preview carries a synthetic revision keyed
  on `(pattern, replacement)` so the cache keys on what is actually being drawn,
  instead of thrashing every frame or — worse — reusing a stale parse.

The preview renders **every** match, not just the one under the cursor. `Enter`
(replace one) and `Ctrl+A` (replace all) are live at the same time, so a
single-scope preview would necessarily misrepresent the other key. The current
match is styled distinctly, so one view answers both. This matters more under
ADR-0034: a pattern with captures expands to *different* text at every match, so
previewing only one is actively misleading.

Previewed spans get their own theme colour (`color_replace_preview`) rather than
reusing the search-match and selection styles. The preview deliberately makes the
note morph as the user types; that is only safe if "this is not your note yet" is
unmistakable, and reusing committed-text styling would make the lying mode look
identical to the honest one.

The **current match** is distinguished by taking the theme's `cursor` colour as
its foreground. This is load-bearing, not decoration: the find bar owns the
terminal caret while it is open (`editor_focused` is false, so the view draws no
caret at all), which makes the flagged span the only thing on screen saying where
in the note the user is. A zero-width previewed span — what an empty replacement
produces — is widened to one cell by the renderer so the marker cannot disappear
in the destructive case.

Previewed matches show the **new** text only, not a struck-through-old-plus-new
diff, which would roughly double the width of every match.

## Considered Options

- **Apply to the buffer and undo per keystroke.** Rejected: corrupts undo
  grouping, dirties the note, and puts the preview one missed undo away from
  being saved.
- **Overlay replacement text onto the rendered cell buffer** (the way
  `paint_viewport_extras` restyles). Rejected: that pass can only *restyle* cells,
  never reflow them. A replacement of a different length than its match needs
  the line re-wrapped, which only the real render path can do.
- **Preview only the current match.** Rejected: see above — it cannot describe
  `Ctrl+A`, and captures make each match's replacement genuinely different.
- **Preview in the bar only** (`todo → done` in the status row). Rejected as the
  primary form: no context, and it degenerates to useless with captures.

## Consequences

- The transform emits lines **plus** the replaced spans in *preview* coordinates,
  flagged current-or-not. It is not a string substitution: `self.selection` holds
  the current match in real-buffer coordinates, and previewed lines have
  different lengths, so the highlight must be remapped or it lands on the wrong
  characters.
- Remapping is columns-only. Because the find pattern cannot span a newline and
  the replace field is single-line (ADR-0033), the preview never changes the line
  count — so scroll position and every row index stay valid.
- Logical→rendered column mapping had to grow a **reveal** parameter.
  `rendered_cursor_col_with` revealed the markdown element containing the column
  it was measuring, which is right only when that column *is* the caret — the
  one thing `render_with` actually draws raw. Mapping a preview span boundary
  through it revealed whatever element the boundary touched, counted that
  element's hidden sigils (`[[`, `]]`, `(url)`) as drawn, and displaced the
  highlight. `rendered_col_with_reveal` takes the caret separately; the old
  entry point delegates to it with `Some(cursor_col)`, unchanged. Selection
  highlighting carried the same latent bug and is fixed by the same split.
  Note the contrast with the find-match highlight, which is *not* affected: it
  matches against row text reconstructed from already-drawn cells, so its
  offsets are natively in rendered space and it never maps at all.
- Large notes degrade through machinery that already exists: `view.update`
  cap-trips and installs a placeholder parse, and the async `full_parse` task
  fills in the rich result. The preview inherits this rather than needing its own
  throttle.
- An empty replace field previews the note with every match **deleted**. That is
  correct and useful — it is a live picture of the destructive case that
  ADR-0033 arms rather than commits.
- The current-match marker was first specified as the preview colour plus
  `BOLD`. That was wrong and shipped briefly: `add_modifier(BOLD)` is a no-op on
  text that is already bold (a heading, a `**word**`), so on exactly that
  content the current match was pixel-identical to every other previewed match
  and nothing on screen showed the cursor position. A foreground override cannot
  be swallowed the same way. Modifiers are not a safe emphasis channel over
  arbitrary markdown.
