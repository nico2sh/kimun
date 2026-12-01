# 0009. Editor backend stays an enum with inherent methods — no trait until a third backend exists

Date: 2026-06-05

## Status

Accepted

Amended by ADR-0049: `BackendState::Textarea` now holds a boxed logic `Editor` (plain and vim), not a `TextareaBackend` directly.

## Context

The text editor runs on one of two backends: the in-process `TextArea`
(ratatui-textarea) or an external Neovim process mirrored through a
`Mutex<NvimSnapshot>`. With two real adapters, the seam between the host
(`TextEditorComponent`) and the backends is real — and at one point the host
matched `BackendState::` structurally at ~57 sites, with `NvimBackend`'s
internals (`snapshot`, `is_dead`, `last_ui_size`) fully `pub`. That altitude
produced real bugs: guards placed before backend-independent concerns (the
nvim right-click context menu died twice this way), and host code locking the
snapshot with its own staleness assumptions.

The obvious "fix" — a `trait EditorBackend` — was considered and rejected.

## Decision

`BackendState` remains an enum. The seam is its **inherent methods**:

- Op methods with both arms inside (`text()`, `cursor()`,
  `recover_from_dead_nvim()`, …) — adding an op forces handling both
  backends via exhaustive match.
- Named accessors instead of structural guards: `is_textarea()`,
  `as_textarea()/_mut()`, `as_nvim()` — call sites read as intent, and the
  remaining ~18 structural matches in the host are genuine two-arm dual
  logic (snapshot building, set_text, paste, dirty, render).
- `NvimBackend` internals are sealed: `snapshot()` (poison-recovering lock),
  `is_dead()`, `mark_clean()` are the only doors.

No trait, because:

- **Dispatch:** a `dyn EditorBackend` breaks the zero-alloc Cow-borrowed
  snapshot path on the textarea hot loop; a generic
  `TextEditorComponent<B>` infects every consumer for exactly two concrete
  types.
- **Exhaustiveness is the feature:** with two backends, the compiler
  forcing both match arms on every new op is stronger than trait-object
  polymorphism, where a forgotten override silently inherits a default.
- Same doctrine as ADR-0008: no interface ahead of something actually
  varying across it. Two variants vary *inside* one enum just fine.

## Consequences

- A third backend (e.g. helix, kakoune) is the trigger to revisit: at three
  adapters the enum's match arms stop being a feature and a trait pays for
  itself. Until then, architecture reviews should not re-suggest the trait.
- New backend-touching host code must go through the methods/accessors, not
  `match self.backend` — a new structural match in `mod.rs` is a review
  smell unless it is genuinely new dual logic.
