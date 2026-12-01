# 0032. The row declares its yank target; `SearchList` owns the yank key

Date: 2026-07-29

## Status

Accepted

Follows ADR-0031 (clipboard routing and the "always report" policy).

## Context

Copying the selected row's path was implemented twice, by hand, in the two
surfaces that happened to need it: `QueryPanel` (`query_panel.rs:477-487`,
yielding `"path copied"`) and the Ask **Sources view** (`ask_sources.rs:628`).
Both pre-check `Ctrl+Y` before their list sees the key, and both return silently
when nothing is selected.

Every other list surface has nothing. The **note browser** — the one most users
reach first, on `Ctrl+K` — does not implement it, so `Ctrl+Y` there falls through
to the shortcut tier, which flashes the raw chord (`editor_input.rs:285`, fired
for every letter chord whether bound or not) and does nothing else. Three
distinct states — *unsupported here*, *nothing selected*, *the clipboard failed* —
are indistinguishable from the footer.

All of these surfaces are the same widget. `SearchList<R>` backs the note
browser, the file finder, link results, semantic search, the **Query panel**, the
**Saved Searches modal**, the directory sidebar, and the list-shaped drawer views
via `QueryListPanel`. The variation between them is the row type, expressed
through the `SearchRow` trait: `FileListEntry`, `BacklinkEntry`, `SourceRow`,
`TagEntry`, `LinkEntry`, `OutlineEntry`, `SearchItem`, `CommandEntry`.

`Ctrl+Y` is also not a real binding. It is absent from `ActionShortcuts`, so it
cannot be rebound, does not appear in the help dialog or the hint bar, and is
undocumented in `docs/content`. It additionally collides with the editor, where
`Ctrl+Y` is **redo** (`text_editor/mod.rs:1665`).

## Decision

**1. The row declares what it yields.**

`SearchRow` gains `fn yank_target(&self) -> Option<YankTarget>`, defaulting to
`None`. `YankTarget` carries the text and the noun naming it:

```rust
struct YankTarget { text: String, noun: &'static str }
```

`SearchList` claims the chord once and answers with
`KeyReaction::Yank(Option<YankTarget>)`. It does **not** touch the clipboard: it
holds no `AppTx` and "emits nothing on its own" (CONTEXT.md, **SearchList**), so
the caller passes the target straight to `components::yank_row`, which performs
the copy and flashes.

That split is the point of the variant rather than a compromise around it: the
*key* belongs to the widget (so no surface can forget it), the *content* belongs
to the row, and the *I/O* belongs to the layer that owns the event channel. Every
surface built on `SearchList` inherits the behaviour; a new list type gets it by
implementing one method rather than by someone remembering to wire a key.

Because `KeyReaction` is matched exhaustively, all seven existing consumers had
to acknowledge the new variant — the compiler, not review, is what guarantees no
surface silently drops it.

Row assignments: path for `FileListEntry`, `BacklinkEntry`, `SourceRow` and
`LinkEntry`; the tag name for `TagEntry`; the heading text for `OutlineEntry`;
the stored query for `SearchItem`; `None` for `CommandEntry`.

**2. The noun exists so the confirmation is true.**

The flash reads "path copied", "tag copied", "heading copied". A row declaring
`None` reports "nothing to copy" rather than doing nothing — the same rule
ADR-0031 applies to the editor's clipboard keys: *every clipboard attempt reports
its outcome*. A generic "copied" was rejected because it would be a lie in the
command palette, and once the `None` branch has to exist anyway, the noun is
nearly free.

**3. `Ctrl+Y` becomes `ActionShortcuts::YankRow`, which resolves to *no intent*.**

The shortcut tier matches the action and deliberately yields `None`, so the chord
is never consumed there and always reaches whatever holds focus: a list surface
claims it inside `SearchList`, and the editor claims it as redo.

This is simpler than the focus gate this ADR first specified (`!ctx.editor_active()`,
mirroring `OpenSortDialog` at `editor_input.rs:344-353`). That gate turned out to
be unnecessary — since the tier consumes nothing, the existing focus routing
already sends the key to the right place, and the overlay case (the note browser
is an overlay, not a panel) needs no special handling either.

The binding still earns its place: it makes the chord rebindable and puts it in
the help dialog and hint bar, which a hand-rolled pre-check never could — and the
discoverability problem would otherwise have been multiplied across eight row
types instead of one panel.

The chord literal lives once, in `keys::default_yank_combo()`, consumed both by
the default binding table and by `SearchList`'s default, so the two cannot drift.

## Considered Options

- **Copy the per-panel pre-check into each surface.** Rejected: it scales the
  existing defect. Each copy grows its own flash text and its own silent return,
  and the next list surface added forgets it entirely — which is exactly how the
  note browser ended up without one.
- **Paths only (`Option<VaultPath>`), non-path rows silent.** Rejected: it
  reintroduces the ambiguity this and ADR-0031 exist to remove. `Ctrl+Y` in the
  Tags drawer would be indistinguishable from a clipboard failure.
- **`Option<String>` with one generic "copied" flash.** Rejected: it still needs
  the `None` → "nothing to copy" branch to avoid claiming a copy that did not
  happen, so it saves only the noun while making every confirmation vaguer.
- **Free `Ctrl+Y` globally by moving redo to `Ctrl+Shift+Z` only.** Rejected: it
  trades a working editor convention for a tidier key table. The focus gate costs
  one predicate and keeps both.
- **Leave `Ctrl+Y` hardcoded, unbound.** Rejected: see decision 3.

## Consequences

- `SearchRow` grows a method with a default, so existing implementors compile
  unchanged and opt in one at a time.
- Surfaces stop owning clipboard logic. `QueryPanel` and the Sources view lose
  their hand-rolled pre-checks and their private `selected_path` accessors become
  callers' business only.
- A rebinding reaches the lists. Each surface resolves the user's combos with
  `KeyBindings::combos_for(&YankRow)` and hands them to
  `SearchListBuilder::yank_combos`; `AppSettings::yank_combos()` exists so the
  call sites read like the neighbouring `settings.icons()`. Unbinding the action
  yields an empty list, which disables the chord rather than silently falling
  back to the default — the builder default applies only where no bindings are in
  scope (the command palette, whose rows yank nothing anyway, and tests).
- Surfaces that do not route every key into the engine need the chord forwarded
  on purpose. The LINKS drawer (`ListPanelSpec::HAS_FILTER = false`) passes only
  keys it recognises, because plain letters are its sub-view keys — so
  `SearchList::is_yank_chord` lets it forward the chord without opening the
  floodgates. Without that, `LinkEntry` would declare a yank target the panel
  could never deliver.
- The Ask **Sources view** loses its hardcoded `Ctrl+Y` intercept. That intercept
  predated the action and ignored rebinding entirely; with it gone, an
  interception in that panel is unambiguously "open".
- `TestRow::yank_target` returns `None` for a row named `"quiet"`, so both halves
  of the contract (a target, and nothing to copy) are exercised without a second
  row type.
- Rows now carry a presentation-adjacent concern (what they offer the clipboard).
  This is deliberate: the alternative put the same knowledge in N surfaces, where
  it drifted. If a row ever needs to offer *several* yank targets, that is the
  trigger to revisit — the single-target shape is the current requirement, not a
  ceiling assumed to hold forever.
- `docs/content` documents neither `Ctrl+Y` nor the yank chord at all. Promoting
  it to a real action makes that a documentation gap worth closing rather than an
  undiscoverable accident.
