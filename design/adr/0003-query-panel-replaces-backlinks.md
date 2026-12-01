# Right sidebar becomes a query panel; backlinks are the default query

## Status

accepted — amended 2026-06-05: the FIND panel now opens with an **empty
query** (showing a query-syntax primer) instead of pre-filling `<{note}`.
The revamp's LINKS drawer reinstated a dedicated backlinks surface
(backlinks / outgoing / unlinked sub-tabs), so pre-filling backlinks in FIND
duplicated it. The rest of this ADR stands: backlinks-in-FIND remains a
plain query (`<` / `lk:{note}`), recognized and titled "Backlinks" when
typed, with no special code path.

## Context

The right sidebar was a dedicated backlinks panel: it called `get_backlinks(current_note)` and rendered an expandable list with a context preview that highlighted the paragraph linking back to the open note. Meanwhile the query language (ADR 0001) and the Ctrl+K note browser already had everything needed to run arbitrary note queries — including `>target` for "notes that link to target". The backlinks panel was effectively a hard-coded special case of a query (`>` aimed at the current note) with its own separate code path.

## Decision

Reframe the right sidebar as a generic **query panel**: it shows the notes matching an active query, sourced from `search_notes`, with the same expandable list/preview affordances as before. **Backlinks are no longer a distinct feature** — they are the default query `>{note}`.

`{note}` is a **query variable**: a `{name}` placeholder that the **TUI** resolves to a runtime value (the clean name of the open note) before handing a plain query string to core. Core's query language stays ignorant of "the current note" — substitution happens entirely in the presentation layer. A bare `>` typed in the panel is sugar that expands to `>{note}`.

The panel re-resolves and re-runs its query on note navigation **only when the active query contains a variable** (i.e. `{note}`); static queries like `#todo` stay put so scroll/expand state survives navigation.

## Considered Options

- **Keep backlinks as a peer mode alongside an optional query box.** Rejected: two code paths and two mental models for what is fundamentally "a list of notes matching a query".
- **Bake a `self`/current-note token into core's query language.** Rejected: "the open note" is a TUI/editor concept; core cannot resolve it without leaking presentation state. Template substitution in the TUI keeps core's query language pure.
- **Use a bare `>` as the stored/canonical current-note form.** Rejected: a bare `>` is brittle to detect inside a free-form query and opaque in a saved-search list. The explicit `{note}` variable composes (`>{note} #todo`), reads clearly, and extends to future variables (`{folder}`, `{today}`); bare `>` remains only as typed sugar.

## Consequences

- The context preview generalises from "the paragraph linking to the current note" to "the paragraph containing the first matched needle" — the resolved link target(s) plus the query's free-text terms. Label/filename/path-only matches have no body location and fall back to the first paragraph.
- The panel title reflects the active query: it reads "Backlinks" when the query is `>{note}` and the saved-search name when a saved search is active.
- Note-name autocomplete gains a `>`/`->` trigger (reusing `suggest_notes_by_prefix`) that also offers `{note}`; the same trigger is enabled in the Ctrl+K browser, where `{note}` is offered only when a current note exists.
- A built-in, virtual "Backlinks (current note)" = `>{note}` entry is pinned in the Saved Searches modal for discoverability. It is **not** stored as a user saved search (avoids the delete/respawn problem and keeps user data clean); it exists only to teach the `{note}` variable.
- The `ToggleBacklinks` key action is renamed `ToggleQueryPanel` (with a config-migration alias).
