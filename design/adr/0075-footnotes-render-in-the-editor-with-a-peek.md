# 0075. Footnotes render in the editor with a peek

Date: 2026-12-07

## Status

Accepted on 2026-12-07. The spec is `design/specs/2026-12-07-footnotes-design.md`.

## Context

A wiki page cites every source with a footnote. So the page is full of raw `[^id]` markers, and the definitions sit at the end of the page. The markers make the text noisy, and the reader must scroll to the end to read what a marker cites.

An earlier design, which is not in the repository, put footnotes in a reading mode: a separate rendered view of the desktop app, drawn with the gpui-kit `TextView`. That design kept the editor parser unaware of footnotes. Reading mode is on hold, because it needs four changes to gpui-kit first. The user wants footnotes now, and in both apps. The user also expects that footnotes in the editor, and later table rendering, can make reading mode less necessary.

## Decision

1. The shared editor parser knows footnotes. Both apps draw a footnote marker as its label in the link color, with `[^` and `]` hidden off the cursor. The marker follows Reveal like every other styled construct.
2. Following a footnote marker opens a footnote peek: a read-only box at the marker that shows the definition. The peek offers a jump to the definition. Following the label of a definition jumps back to a marker.
3. Both apps get the feature. The desktop app also lists the peek in the Link menu of a footnote marker.
4. Reading mode is not part of this decision. If it is built later, its own record says how it shows footnotes, and it can reuse the core footnote model.

## Considered options

- Wait for reading mode. Rejected. Reading mode needs four kit changes and a route for them, and the terminal app gets nothing from it.
- Show the definition inline after the marker, all the time. Rejected. Long definitions make the text noisier, which is the first complaint.
- Jump to the definition with no peek. Rejected as the only way, because the reader loses their place. It stays as the second step from the peek.

## Consequences

- The editor styles footnotes from a core footnote model over the whole note, not from pulldown-cmark footnote events. The editor re-parses only a slice of the note, and in that slice pulldown-cmark cannot tell a broken marker from a good one.
- The editor gets its first anchored read-only box in each app. Later features that show content in place can reuse it.
- The nvim backend draws its own text, so it gets no footnote styling and no peek.
- The desktop peek never takes focus, so the editor keeps the keys. As a result, the reader cannot select or copy text in the peek. To copy a definition, the reader jumps to it.
