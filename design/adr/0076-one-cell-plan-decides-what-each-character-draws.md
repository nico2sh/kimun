# 0076. One cell plan decides what each character draws

Date: 2026-12-07

## Status

Accepted on 2026-12-07. The plan is `design/plans/2026-12-07-cell-plan-plan.md`.

## Context

The markdown editor hides syntax. A row draws each logical character as hidden, as itself, or as a substitute glyph. A bullet for `-` and a superscript digit on a footnote marker are substitute glyphs. Four functions in `tui/src/logic/editor/markdown/` walk each row and decide this for themselves:

- `render_runs` makes the styled runs that both apps paint.
- `visible_positions_with` makes the wrap mask, which decides how many cells a row takes.
- `rendered_col_with_reveal` maps a logical column to a screen cell, for the caret and the overlays.
- `rendered_col_to_logical_with` maps a screen cell back to a logical column, for clicks.

Each walk computes the same flags again: content, the heading, list and blockquote sigils, the element under the caret, the whole-row reveal and the image placeholder. If two walks disagree, the caret, the wrap and the drawn text drift apart. Nothing makes them agree. Every concealment so far, from the bullets to the footnote numbers, needed the same patch in all four walks.

## Decision

1. One module, `cell_plan`, holds the rule. For a row and its caret, it says what each logical character draws as. It also gives the cell, the look, and the column that a click on the character lands on.
2. The four walks read the plan and keep no flags of their own. Their signatures stay, so their callers in both apps do not change.
3. The plan is computed per call, not cached. If the caret is off the row, the plan needs no allocation and no extra walk. With the caret on the row, it walks the row once to decide the whole-row reveal. The walks do the same today.
4. A new concealment changes the plan, and only the plan.

## Considered options

- Keep the four walks and add a test that they agree. Rejected. The test finds a drift after it happens, and each new concealment still needs four patches.
- Cache one plan per row and caret in the display. Rejected for now. It adds an invalidation rule for each edit and caret move. The build measures the editor benches before and after. A slower bench brings the cache back as an option.
- Make the runs the only source, and derive the mask and the mappings from the runs. Rejected. The runs exist only for the visible slice of a row, and the mask needs the whole row.

## Consequences

- A fix to what a character draws as is made once. The caret, the wrap and the paint follow it.
- Where the walks disagree today, the plan follows what is drawn: `render_runs` and the mask. The build stops and reports each such case before it changes any behavior.
- The engine still knows nothing of markdown (ADR 0041). The wrap mask that it reads comes from the plan.

## Amendment, 2026-12-07: two behavior changes

The build compared the plan with a copy of today's walks. It found two cases where today's walks give a wrong result. On 2026-12-07 the user decided that the plan fixes both. These are the only behavior changes of this decision.

- A wrapped blockquote row with the caret on it. The caret on the row reveals the `>` markers. The blockquote marker region can run past the first visual line, as in `> <div>…`, whose region is the whole row. `render_runs` and the wrap mask draw the markers on every visual line, but both column mappings counted them only on the first line. So on a later line of the row, the caret drew in the wrong cell and a click landed on the wrong column. The plan measures what is drawn, on every line.
- An image inside a revealed outer element. With the caret in a heading or a quote that holds an image, the image source draws, but its placeholder drew too, so the row showed both `[u]` and `![a](u)`. The placeholder hid only when the element under the caret had the image's exact range. The plan hides the placeholder whenever any char of the image source draws.

## Amendment, 2026-12-08: the fence rule and the frame cost

On 2026-12-08 the user made two more decisions.

- A rule line inside a code fence. A `---`, `***` or `___` line inside a fenced code block drew as a horizontal rule on its first visual line. The wrap mask and both column mappings treated the same row as code text. The plan fixes this as a third behavior change: the row kind decides, so a fenced rule line draws its raw text on every visual line.
- The cost of the renderer. With `render_runs` on the plan, the `frame_mixed_markdown_80x40` bench is 26.6% slower than commit 4044eea5: 60.6 µs against 48.0 µs per frame. The user accepts this cost, because all four walks now share one rule and the `clicks_mixed_markdown_80x40` bench is 30.9% faster. The 5% limit still holds for every other bench, and for later changes to this one. The `wrap_5000_lines` bench reads 6.6% slower under the release profile, but it does not call the changed code, and it reads 2.3% faster at `opt-level = 3`.

## Amendment, 2026-12-09: the plan reads row facts

The user decided this on 2026-12-09, as candidate 4 of the render architecture review of 2026-12-09. ADR 0078 has a matching amendment.

The input of the plan grows. Before, `RowPlan::new` and `RowPlan::flat` read a bare `&ParsedLine`. That line also carried two view stamps, which the display writes and the parser does not: the table grid of the row and the drawn footnote numbers. Now the plan reads a bundle, `RowFacts { parsed, stamps }`. It holds the parsed line and the view stamps of the row. The five functions in `reveal.rs` and `render_runs` in `runs.rs` take the same bundle.

- Decisions 1 to 4 still hold. The walks of the plan do not change, and only their input grows. A new concealment still changes the plan, and only the plan.
- The stamp readers `shows_content`, `glyph_at` and `stamp_start_at_slot` move from `ParsedLine` to the stamp type.
- The parse cache no longer holds view stamps. So a re-parse no longer drops the stamps of the rows that it re-parses. The stamps of rows outside the edit keep their values through the renumbering. A re-parsed row whose markers or table cells changed still gets its stamp computed again, and only the rows whose stamp really changes are reported.
- The desktop app paints only the runs from `EditorDisplay::frame`, so its code does not change.
