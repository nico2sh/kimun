# 0049. The GUI is a sibling frontend over shared modules, with its own native widgets

Date: 2026-11-02

## Status

Accepted

## Context

We want a native desktop UI (GPUI, via the `gpui-kit` crate) with the TUI's layout and functionality,
including the command palette, differing only in a regrouped Preferences
screen. The TUI is ~108k lines in `kimun-notes`; `components/` and
`app_screen/` mix state, input and ratatui drawing in the same files, while
the editing engine, `RopeBuffer`, the vim engine, `ask`, `rag`, `update` and
`server_client` are largely terminal-free. ADR-0042 forbids new workspace
crates that the published `kimun-notes` would depend on (published forever, or
not a crate).

## Decision

1. **Native widgets, not a terminal in a window.** The GUI draws with GPUI
   (the `gpui-kit` crate: GPUI plus a component library). Hosting the ratatui
   cell grid in a window was rejected: it would be exact by construction but is
   not a native UI. egui was the first candidate and is dropped (decided
   2026-11-02); the Logic layer never depended on it.
2. **`gui` is a `publish = false` workspace member depending on `kimun-notes`
   (the existing lib) by path.** Nothing published depends on it, so ADR-0042's
   constraint never applies. Shared code stays as modules of `kimun-notes`.
3. **Decouple per area, ahead of each GUI milestone.** Every feature is split
   into a **Logic layer** (state, rules and intents, free of any UI crate) and a
   per-frontend **Renderer** (draws it, turns raw input into intents). Each
   milestone opens with a "decouple X" step done in the TUI alone, suite green,
   before the GUI renderer for X is written. M0 declares the rule, adds the CI
   check and decouples the editor stack. Decoupling everything up front was
   rejected: ~90 files with a single consumer, so the abstractions would be
   unproven until the GUI arrived.
4. **Neutral seams.** The vim engine and plain key table take
   `logic::input::KeyInput`, a *text-carrying* key (`Key::Char('$')`), not
   `KeyCombo`: a combo names the physical key, lowercases letters and has no
   representation for `$`, `:` or non-ASCII text, so it cannot drive editing
   (crossterm is converted at the TUI edge, GPUI key/mouse events at the GUI edge);
   markdown spans carry semantic `Role`s in owned `Run`s, each frontend mapping them to its theme; the editor's per-frame output is an `EditorFrame`, and the TUI painter maps `Role` to `Style`;
   `AppMessage` and `AppTx` live in `logic::message`, terminal-free, and the
   message vocabulary and channel are shared; moving the background tasks
   themselves is later GUI-milestone work (the index pass is spawned by the
   screens through `logic::startup::index_vault`, and its result is one message,
   `AppMessage::VaultIndexed(IndexOutcome)`; autosave starts in
   `NoteSession::spawn_autosave`; RAG, update and Ask are already terminal-free);
   `app::events::AppEvent { Input, Message }` is the loop-level wrapper only,
   and narrowing the app channel to `AppMessage` is invisible to ADR-0045's
   separation of the app channel from the input stream. A CI grep keeps the whole logic-layer tree from
   naming `ratatui`, `crossterm`, `egui`, `eframe` or `gpui`, as ADR-0042 does for the engine.
   Pointer input is a neutral `PointerInput` in cell coordinates relative to the widget area; the direct-edit path takes `KeyInput`; the editor reports things it does not own as `EditorRequest`s; and the OS clipboard is a terminal-free synchronous module.
   The logic `Editor` owns the plain and vim editors and an `EditorSession`; the TUI keeps nvim, the find bar, autocomplete and the painter around it.
5. **The editor keeps the edit buffer.** The GUI's **Edit surface** is a custom
   GPUI `Element` over ropetext/`RopeBuffer`, painting `EditorFrame` cells in a
   monospace font, wrapped by the buffer's own cell-grid layout, so vim,
   find/replace, undo grouping and markdown reveal/sigil hiding behave as in
   the TUI. gpui-kit's own text `Input`/`Editor` components are not used. The
   nvim backend is out of scope; the GUI offers plain and vim.
6. **One config.** The GUI reads and writes the same `config.toml` through the
   same `AppSettings`; terminal-only fields are preserved and hidden; GUI-only
   knobs live in a new `[gui]` table. Themes are the same `Theme` files with a
   `gui::theme` mapping to GPUI colours (fixed palette for `Ansi`, per-token defaults for
   `Reset`). Icons are the existing `Icons` table with a bundled Symbols Nerd
   Font fallback.
7. **Shortcuts are literal.** *(Amended by ADR-0050: the GUI has its own keymap with a `primary` modifier; the text below describes the first milestones.)* `ctrl&…` means the Control key on every OS;
   GPUI clipboard actions map onto the copy/cut/paste actions. A GUI-only
   binding override layer is deferred.
8. **Preferences** is regrouped (Vaults, Appearance, Editor, Notes, Keyboard,
   Server) with instant-apply for light settings and explicit confirmed actions
   for workspace switch, reindex and server URL.
9. **Delivery is iterative with manual test gates.** M0 decoupling foundation,
   found too large for one plan and split: M0a (rule, CI check, `KeyInput`,
   ratatui-free module moves, empty themed `gui` window), M0b (`AppMessage`
   split), M0c (editor component/view split, semantic span roles);
   M1 plain editor; M2 vim; M3 markdown rendering and sigil hiding;
   M4 find/replace; M5 editor shell (decouple file browser, rail, drawer,
   footer first); M6 palette, leader, dialogs (decouple first);
   M7 remaining drawer views, query/Ask and overlays (decouple first);
   M8 Start/Browse/Onboarding; M9 Preferences; M10 update flow and polish.
10. **Testing:** GPUI-free logic in unit tests, `#[gpui_kit::test]` UI integration tests
    headless in CI, visuals manual; no pixel snapshots yet.

## Considered options

- **Cell-grid ratatui backend inside a GUI window** — cheapest and exact, rejected as
  not native (still reusable as a stopgap).
- **New published shared crate** — rejected by ADR-0042.
- **GUI feature and second bin in `kimun-notes`** — rejected: feature flags and
  CI matrix leak into the published crate.
- **Toolkit text-edit widgets (plain only, or with a rewritten vim)** — rejected: loses
  vim, find/replace preview, undo grouping and markdown rendering, or forks
  120k+ lines of tested code.
- **Proportional-font editor with toolkit text wrapping** — deferred: the GUI
  and TUI would break lines differently and vim visual-line motion and click
  mapping would need reworking.
- **Reimplement screen logic natively** — rejected: drift, against "exactly what
  the TUI does".

## Consequences

- `gui` links the whole `kimun-notes` lib (ratatui, crossterm, nvim-rs);
  dead-code elimination limits binary growth, compile time pays. Feature-gating
  the terminal parts is a mechanical follow-up if it hurts.
- Early milestones touch `vim.rs`, `plain_keys.rs`, the markdown span output and
  `AppEvent`; vim's 119k of tests need a mechanical update.
- `ApplyTheme` carries `Theme` into the Logic layer as plain data; splitting
  its ratatui helpers off is deferred. `LeaderAction` stays in `keys::leader`, and `settings::{SortFieldSetting, SortOrderSetting}` (imported by `logic::sort` for its From impls) is accepted as-is in the Logic layer.
- A theme written with `ansi:` colours looks slightly different in the GUI.
- Running the TUI and GUI against one `config.toml` is last-writer-wins.
- Per-frame allocations are one `String` per run (owned text, accepted).
- `EditorDisplay` is where the future GUI's Edit surface gets layout, caret cell and hit-testing.
- The find bar and autocomplete core are decoupled later, just before the milestones that need them.
- `click_to_logical_u16`'s gutter-inset fallback to `cursor_vrow` is a known separate bug.
- The find bar and the autocomplete controller remain TUI-owned layers around the logic editor until M4 and the autocomplete milestone; the editor emits requests for vim's find actions (`OpenSearch`, `SearchNext`, `SearchPrev`).
- Unmapped keys, including META/HYPER chords, are ignored on the direct-edit path, consistent with M0a. Meta+Tab and Meta+BackTab used to indent/dedent and no longer do. META/HYPER mouse events keep working because the pointer adapter drops those bits.
- M0c is complete: the logic `Editor` + `EditorSession` carry the plain and vim editors; the TUI's `BackendState::Textarea` boxes an `Editor`, and nvim keeps a component-owned session.
- GUI milestones M1-M3 build on `Editor` + `EditorSession` + `EditorFrame`.
- The find bar and autocomplete are decoupled just before M4 and in their own milestone; `Editor::buffer_mut` + `finish_external_edit` + `EditorRequest` are their seam.
- nvim death recovery hands its session to a fresh `Editor`.
- GPUI's executor is not tokio, and `SingleSlotTask` is `tokio::spawn`. Decided (M0d): the GUI owns a multi-thread tokio runtime and keeps it entered (`Runtime::enter`) on the main thread; the redraw `Notifier` is wired to GPUI. A neutral injected spawner was rejected for now: it touches every `SingleSlotTask` user (autosave, autocomplete, jobs) for no GUI benefit.
- gpui-kit pulls GPUI as the official `gpui` 0.3.0 crate on crates.io. The workspace `Cargo.lock` at the repository root pins its version. See the amendment of 2026-12-15.

## Amendment, 2026-12-14: core owns the Workspace entries

Decision 6 stays: the TUI and the GUI read and write one `config.toml`. But core now owns the Workspace entries in that file, and core opens a Workspace. The TUI keeps the list of workspaces, the current-workspace pointer, the cache directory, the theme and every frontend table. See `design/adr/0089-core-opens-a-workspace.md`.

## Amendment, 2026-12-14: workspace changes are not lost

The TUI and the GUI no longer lose each other's workspace changes. Core owns the Workspace registry as a plain value, and kimün writes each registry change at once: one helper reads `config.toml` again, applies the change and writes the file. A save of the whole configuration takes the registry from the file on disk, as it keeps the `[gui]` table. Last-writer-wins now applies only to the other keys. See `design/adr/0090-the-workspace-registry-is-a-core-value.md`.

## Amendment, 2026-12-15: gpui-kit 1.0 uses the official gpui crate

Before gpui-kit 1.0, the kit pulled GPUI as the `gpui-pre` crates.io package. Since gpui-kit 1.0, the kit uses the official `gpui` 0.3.0 crate. The GUI has no `Cargo.lock` of its own: the workspace `Cargo.lock` at the repository root pins the version. The decision does not change.
