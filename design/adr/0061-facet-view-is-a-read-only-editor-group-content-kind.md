# 0061. The facet view is a read-only editor group content kind

Date: 2026-11-19

## Status

Accepted

## Context

Users keep large notes, such as a journal with many dated entries, full of tags and links. They need to see only the parts tied to one tag, link or heading. They also need the same narrowing over the notes that a query returns. The GUI can draw this, and the TUI cannot, so the feature is GUI first.

## Decision

1. **A facet is a heading, a tag or a note link.**
   Picking facets narrows a note to the **facet scope** of each pick.
   The same applies to a collection of query results. A tag or note link owns the nearest enclosing block and its children, never its parents. A heading owns its section. A table row carries its header row. A blockquote owns the inner paragraph. Code and frontmatter hold no facets.
2. **Facets combine by kind.** Facets of the same kind combine with OR. Facets of different kinds combine with AND. A later test of the feel decides the kind of tags and note links. The rule can change without a data change. Equal facets merge by text across notes, and case and heading level do not count. The source note is not a facet, because the query already selects notes.
3. **The facet view is an editor group content kind.**
   It is not a drawer view. It needs wide reading space, and a slot does not give it. It works with tabs and splits at no cost. A group now holds a note or a facet view. This widens the **Editor group** definition.
4. **The facet view is read-only.** Editing in place needs one editor over hidden ranges of one buffer. For a collection, it needs many buffers behind one screen. Each chunk offers a jump to source instead. In place editing for a single note is a later addition, and this design does not block it.
5. **A follow or a jump to source opens a new tab.**
   This applies to actions that start in a facet view. A tag follow is the exception: it opens a search for the tag instead. It is a narrow exception to the rule that a new tab is always an explicit choice. A plain open replaces the view and loses the picked facets. A collection also cannot be rebuilt from a note path.
6. **The content is live and the list is frozen.** Note content re-derives on the save event. When the view opens, the list of notes in a collection is fixed. A manual refresh runs the query again. A saved tab stores the source (a note path or a query string) and the picked facets. A restore runs the query again.
7. **Hidden blocks are revealed one block at a time** (or all at once when a gap hides three or fewer), never across a note boundary, like the context lines in a diff.
8. **Core owns the logic.** The block model, facet extraction, facet scope and the combine rule are pure functions over note text in core. The GUI only draws the result.

## Consequences

Core needs a new nested block model, because today it has only heading chunks and section ranges. The build order is core first, then the single-note view, then collections. The **Preview pane** is the base for drawing chunks. The new-tab exception must stay limited to facet views, or the plain-open rule loses its meaning.

## Addendum: a plain click follows in a read-only piece

In a read-only piece, a plain click on a tag or link follows it at the release. A Ctrl or Cmd click follows too. The editor keeps ADR-0043: a single press places the caret, and a double click or a Ctrl or Cmd click follows. The rules differ because a read-only piece has no editing. A press there never has to place a caret for typing. People read a piece like a web page, where a click on a link follows it. A drag that moves more than a few pixels, or that leaves the target, selects text and does not follow. This holds for a drag that stays inside the target too, so copying part of a long link title still works. A double click on a target no longer selects the word, because the first click already followed. A double click on plain text still selects the word. We first tried to wait 400 ms for a possible double click before the follow. That wait felt broken, so the follow now comes at the release.
