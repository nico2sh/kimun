# 0017. The editor area is a sum type — note editor or attachment view, never both

Date: 2026-06-18

## Status

Accepted

## Context

The editor screen's centre panel held exactly one thing: a
`TextEditorComponent`. `PanelSet` owned it as a concrete field and exposed
`editor_mut() -> &mut TextEditorComponent`, called at ~20 sites (set_text,
autosave, mark_saved, paste, search, link-follow, …).

Attachments (any visible non-`.md` vault file — see CONTEXT.md) must now be
*opened* in that same area: a read-only surface showing metadata plus a
scrollable text preview (binary files: metadata only), never editable. The
file's verb is *open externally* (FollowLink, Ctrl+N), not edit.

So the editor area now shows one of two mutually exclusive contents. Two
shapes were considered:

- **`Option<AttachmentView>` overlay-in-rect** on `EditorScreen` — the text
  editor stays the sole resident; when `Some`, the attachment view draws over
  the editor rect and intercepts input first.
- **Sum type** — `PanelSet.editor` becomes an enum of the two contents.

## Decision

The editor area is a sum type — Text xor Attachment — **owned by `PanelSet`**:

```rust
struct PanelSet {
    editor: TextEditorComponent,         // retained, dormant under an attachment
    attachment: Option<AttachmentView>,  // Some => the area shows the attachment
    // …
}
```

`PanelSet` routes render and input to whichever content is active. The typed
accessor becomes `editor_mut() -> Option<&mut TextEditorComponent>` — `Some`
only when no attachment is shown. The ~20 note-editing call sites guard on it
(`let Some(ed) = … else return`); each already fires only with a note open, so
the guard is a no-op in practice and a correctness fence in principle.

The `TextEditorComponent` is **retained** while an attachment shows rather than
moved into an enum variant, because dropping it would kill a live `nvim`
backend process and lose undo history; reconstructing it needs settings/key
bindings `PanelSet` does not hold. So the literal
`enum EditorContent { Text(…), Attachment(…) }` gives way to a retained editor
plus an `Option<AttachmentView>` — but the contract the decision turns on is
identical: `PanelSet` is the single owner of what the area shows, and the
editor is reached through an `Option`.

Not an `Option<AttachmentView>` on **`EditorScreen`** (the rejected shape),
because that spreads an `if attachment.is_some()` branch across `EditorScreen`'s
render, input, and event paths. Keeping the `Option` in `PanelSet` confines the
branch to the one type that already owns the editor slot — `EditorScreen` just
calls `editor_mut()` and handles the `None`.

Also not a read-only `TextEditorComponent` for the preview: that would mean
suppressing autosave, vim/nvim backends, link-follow, and WYSIWYG — a state the
component does not have. A separate `AttachmentView` (its own scroll viewport)
owns nothing it must disable.

## Consequences

- `editor_mut()` returning `Option` is deliberate: a caller that needs the
  text editor unconditionally is reaching across a mode boundary and should
  handle the `None`. A new `unwrap()` on it is a review smell.
- Entering attachment view autosaves the open note first (`try_save`) and
  clears the sidebar open-note marker — there is no open *note* while an
  attachment shows. Leaving is just opening a note again; no dedicated Esc.
- A third+ content kind is the trigger to revisit whether the variants want a
  shared trait; at two, the enum's match arms are the feature, not a cost
  (same line ADR-0009 draws for editor backends).
