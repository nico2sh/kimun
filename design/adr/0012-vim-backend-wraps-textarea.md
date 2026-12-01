# 0012. The `vim` backend wraps a `TextArea`; it does not mirror a separate buffer like `nvim`

Date: 2026-06-09

## Status

Accepted; renamed by ADR-0039.

The decision stands in full: the **vim** backend shares one buffer with the
non-vim backend rather than mirroring a separate one like **nvim**. Only the
names change — that buffer is kimün's own **edit buffer** rather than a
`TextArea` (ADR-0039), and the backend it shares with is called **plain** rather
than **textarea**. Read `TextArea` below as "the shared buffer".

## Context

kimün gains a third editor backend: `vim`, a built-in vim emulation, alongside
`textarea` (in-process `TextArea`) and `nvim` (external Neovim mirrored through a
`Mutex<NvimSnapshot>`). See ADR-0011 for the emulation's command model.

The two existing backends have opposite shapes. `textarea` *owns* its buffer
directly. `nvim` *mirrors* a buffer that lives in another process, reconstructed
from RPC into a snapshot — and because the real buffer is remote, every
textarea-only feature (autocomplete, auto-surround, smart-Enter, mouse selection,
the WYSIWYG markdown render path) is switched off under `nvim`.

ADR-0009 explicitly named "a third backend (e.g. helix, kakoune)" as the trigger
to revisit `BackendState` being an enum and to introduce a `trait EditorBackend`.
This is that third backend — so the trigger has to be confronted, not ignored.

## Decision

The `vim` backend is the **same `TextArea` storage with a different input
interpreter** — not a separate mirrored buffer, and not a new top-level
`BackendState` variant. This realizes the structure worked out in
`plan/2026-06-04-editor-backend-extensibility.md`:

```rust
pub enum BackendState {
    Textarea(TextareaBackend),
    Nvim(NvimBackend),
}
pub struct TextareaBackend { pub ta: TextArea<'static>, pub input: InputInterpreter }
pub enum InputInterpreter { Direct, Vim(VimEngine) }
```

- The two axes `BackendState` used to conflate are split: a **storage axis**
  (`TextArea` vs embedded nvim) and an **input-interpretation axis** (`Direct` vs
  `Vim`), the latter local to the `Textarea` variant.
- `textarea()` / `textarea_mut()` accessors return the inner `TextArea` for **both**
  interpreters, so the snapshot/render path, the `EditorSnapshot` Cow-borrow, and
  every insert-mode feature work **unchanged** in `vim` mode.
- **Insert mode delegates to the existing `handle_textarea_key` path** — vim mode
  gets auto-surround, smart-Enter, autocomplete and mouse selection for free.
- Normal/Visual mode run the `VimEngine`; visual selection feeds the same
  `self.selection` render path the textarea already uses.

**ADR-0009's trait trigger does not fire.** That trigger assumed a third
*independent adapter* (helix/kakoune) — a third way of owning a buffer, which is
where exhaustive two-arm matches stop paying off. `vim` is not that: it is the
`textarea` arm plus a modal layer, reusing the existing accessors rather than
adding a third structural shape. The enum + inherent methods from ADR-0009 still
hold; `vim` mostly routes through `as_textarea*()`, not through new `match self.backend`
arms.

## Considered Options

- **Mirror the `nvim` snapshot architecture** (separate buffer, reconstructed
  state). Rejected: it buys nothing here (the buffer is already in-process) and
  would forfeit every textarea feature — the opposite of the goal, which is
  "textarea + modal keys with full insert-mode power."
- **Introduce `trait EditorBackend` now**, per ADR-0009's trigger. Rejected: the
  trigger's premise (a genuinely independent third adapter) isn't met; adding the
  trait would infect every consumer with a generic for what is really textarea
  reuse.
- **A sibling `BackendState::Vim { textarea, vim }` variant** (this ADR's original
  form). Rejected per the prior design doc: it duplicates the storage axis — every
  exhaustive match (`snapshot_from_backend`, `set_text`, `get_text`, `is_dirty`,
  `lines`, `link_at_cursor`, `paste_text`, render, `hint_shortcuts`) would need a
  third arm identical to the `Textarea` arm, and the ~50 `let Textarea(ta) = …`
  destructures would silently skip `Vim`. The `InputInterpreter` encoding keeps
  those sites two-armed and lets the accessor cover both interpreters.

## Consequences

- `vim` and `nvim` are deliberately asymmetric: `nvim` mirrors, `vim` wraps. A
  reader comparing them should expect this, not "fix" `vim` to match `nvim`.
- The ADR-0009 trait trigger is now spent on a backend that didn't need it; it
  stays armed for a *future* independent adapter (a real helix/kakoune-style
  external or alternative buffer owner).
- `EditorMode` (generalised from the old nvim-only `NvimMode`) is shared by both
  modal backends; the `vim` backend never enters `EditorMode::Command` (its `/`
  uses the existing find bar and `:` opens the command palette), so that variant
  stays effectively nvim-only.
