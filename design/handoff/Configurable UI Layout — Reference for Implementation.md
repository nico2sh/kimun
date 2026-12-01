# Configurable UI Layout — Reference for Implementation

Nov 7, 2026 · @Nico Hormazábal

## Context and goal

Goal: a text editor (kimun-notes, Rust, with two frontends: a ratatui TUI and a GPUI desktop GUI) whose interactive components — search bars, search results, browsers/file trees, previews — can be placed anywhere the user's config says, without the components knowing where they live.

How to use this doc (for Claude Code): treat the patterns in the next section as design constraints, the architecture sketch as a starting point to refine against the existing codebase, and the checklist as acceptance criteria. Read the existing kimun-notes code before proposing changes; keep the current default layout working as the built-in fallback config.

Scope of the first iteration:

1. A frontend-agnostic core (component state, layout resolution, registry, messages, search) with no ratatui or GPUI dependency.
2. A layout engine that builds the screen from one declarative config, shared by both frontends.
3. A component registry and a single core trait every placeable component implements, plus a thin view adapter per frontend.
4. Search decomposed into source, matcher and presenter so new search types are composition, not new components.
5. Focus and keybinding routing that follows components, not screen positions.

## Core patterns

Use patterns 1–3 together for placement and 4–5 for the components themselves.

| # | Pattern | What to take from it | Reference |
| --- | --- | --- | --- |
| 1 | Regions and views, decoupled | Layout defines named regions; components are views registered by ID; config maps views to regions. Every view declares how it renders in any slot it can land in (icon/compact form, wide form) and must reflow on resize. | [VS Code UX Guidelines](https://code.visualstudio.com/api/ux-guidelines/overview), [Views](https://code.visualstudio.com/api/ux-guidelines/views), [Panel](https://code.visualstudio.com/api/ux-guidelines/panel) |
| 2 | Rule-based placement | Users write rules (component → side + slot) instead of drawing a full layout. Slots on a side are ordered by number; two components with the same side + slot share one window, the last shown wins. Side windows hold complementary info (search results, file lists), the main area holds editing. | [Emacs: Frame Layouts with Side Windows](https://www.gnu.org/software/emacs/manual/html_node/elisp/Frame-Layouts-with-Side-Windows.html), [Displaying Buffers in Side Windows](https://www.gnu.org/software/emacs/manual/html_node/elisp/Displaying-Buffers-in-Side-Windows.html) |
| 3 | Declarative layout tree | A nested split tree in a config file, mapping to GPUI flex containers and to ratatui `Layout` constraints. Support swapping/overriding the layout at runtime without restart. | [Zellij Layouts](https://zellij.dev/documentation/layouts), [Zellij layouts tutorial](https://zellij.dev/tutorials/layouts) |
| 4 | Search = source + matcher + presenter | Never build one component per search type. Compose a source (titles, full text, tags, backlinks), a matcher (fuzzy, exact, ranked) and a presenter (inline dropdown, side list, floating picker, optional preview). | Neovim Telescope (finder / sorter / previewer) and Helix picker source on GitHub |
| 5 | Component contract + app architecture | One trait for all placeable components; components talk through messages, never direct calls. | ratatui.rs → Concepts → Application Patterns (Component Architecture, Elm Architecture) |

Recommended combination: a tree (pattern 3) defines regions and sizes; rules (pattern 2) decide which component fills which region. Simple tweaks edit one rule; a new layout edits the tree.

## Architecture sketch (shared core, ratatui + GPUI)

Split the UI into a frontend-agnostic crate, kimun-ui-core, and two thin renderer adapters. It sits on top of the existing kimun core (file operations), which stays unchanged. The core resolves config into an abstract layout tree and owns all component state; each frontend only maps that tree to its own primitives and draws.

| Concern | kimun-ui-core (shared crate) | ratatui TUI | GPUI GUI |
| --- | --- | --- | --- |
| Layout | Abstract tree of regions with relative sizes (percent, fill, ratio) and min sizes | `Layout` constraints → `Rect`s | Flex `div`s; min sizes in cells × font metrics |
| Component | State + logic, emits messages | `TuiView` impl renders into a `Rect` | `GpuiView` impl wraps the model in an `Entity` implementing `Render` |
| Input | Abstract `Action`s and component-scoped keymap | crossterm keys → `Action` | GPUI actions + key contexts → `Action` |
| Focus | Owns focus order (source of truth) | Own focus ring | Sync to `FocusHandle`s |
| Floating | `Placement::Floating` | Render last, on top | Overlay/modal layer |

1. **Core component trait** — no rendering code, so both frontends share it:

```rust
// kimun-ui-core (no ratatui / gpui deps; uses the existing kimun core for file operations)
pub trait ComponentModel {
    fn id(&self) -> &str;
    fn min_size(&self) -> Size;                  // abstract units (cells)
    fn handle_action(&mut self, a: &Action, ctx: &mut Ctx) -> Option<Msg>;
    fn on_msg(&mut self, msg: &Msg) {}
    fn focusable(&self) -> bool { true }
    fn commands(&self) -> &[CommandSpec] { &[] }
}

pub enum Placement { Docked { region: String, slot: u8 }, Floating { anchor: Anchor, w: Size, h: Size }, Hidden }

// kimun-tui
pub trait TuiView { fn render(&mut self, f: &mut Frame, area: Rect, ctx: &RenderCtx); }

// kimun-gui: each view is a gpui Entity implementing Render, backed by a ComponentModel
```

2. **Registry** — maps config names to a core constructor plus one view constructor per frontend. A component without a view for the running frontend is skipped with a warning, not a panic.
3. **Layout engine (core)** — walks the region tree, assigns components to regions by rule (side + slot; same slot = shared, last activated wins), and outputs the resolved tree. Frontends never decide placement.
4. **Message bus (core)** — components emit `Msg` (e.g. `OpenNote(id)`, `QueryChanged(text)`, `FocusComponent(id)`); the app loop dispatches. No component holds a reference to another.
5. **Search composition (core)** — `SearchComponent { source: Box<dyn SearchSource>, matcher: Box<dyn Matcher>, presenter: PresenterKind }`; sources run async and stream results. Presenters have a view per frontend.

**Frontend capabilities.** The two frontends do not share the same feature set, so the core models placements as a superset and each frontend declares what it supports. TUI: docked regions, one floating overlay at a time, keyboard-first. GUI adds tabs inside regions, drag-to-dock, resizable splits, multiple windows and mouse/hover interactions. Each frontend's layout file is validated against its own capability set, so GUI-only features never leak into TUI code. Start with the TUI-compatible subset in both, then add GUI-only placements incrementally.

GPUI reference: Zed's own dock system is the closest prior art. Its `Panel` trait (Focusable + events + Render) and `DockPosition` (left, bottom, right) in `crates/workspace/src/dock.rs` show how Zed lets panels move between docks; settings map directly onto dock positions. Read it before designing the GPUI adapter.

Example user config (format is open — TOML shown; KDL like Zellij is an alternative):

```toml
[layout]
tree = { split = "horizontal", children = [
  { region = "left",   size = "25%" },
  { region = "main",   size = "fill" },
  { region = "right",  size = "30%", hidden_when_empty = true },
]}

[[component]]
id = "note_browser"
kind = "browser"
place = { region = "left", slot = 0 }

[[component]]
id = "title_search"
kind = "search"
source = "titles"
matcher = "fuzzy"
place = { floating = "center", width = "60%", height = "50%" }
key = "ctrl-p"

[[component]]
id = "fulltext_search"
kind = "search"
source = "fulltext"
presenter = "list"
preview = true
place = { region = "right", slot = 0 }
key = "ctrl-shift-f"
```

## Keeping two frontends maintainable

The rule: the TUI is the baseline, the GUI is a superset, and parity is not a goal. Shared behaviour lives once in kimun-ui-core; frontend-specific features (image previews, embedded PDFs, drag-to-dock) live only in the frontend that can do them.

**Crate layout** — heavy GUI dependencies must never reach a `cargo install` of the TUI:

```text
kimun-core          file operations (existing, unchanged)
└─ kimun-ui-core    layout, registry, messages, search, view models (no UI deps)
   ├─ kimun-tui     ratatui views for shared components
   └─ kimun-gui     GPUI views for shared components
      └─ kimun-gui-previews   image / PDF viewers (optional feature, GUI only)
```

Practices:

1. **Thin frontends.** Frontends render view models and translate input into core `Action`s; no business logic, filtering or state transitions in kimun-tui or kimun-gui. If a bug fix has to be written twice, the logic is in the wrong crate.
2. **View models in the core.** Each shared component exposes a plain data view model (e.g. `SearchResultsVm { items, selected, query, loading }`). Both views read the same struct, so behaviour stays identical even when visuals differ.
3. **Components declare required capabilities.** e.g. `requires: [Images]`. The registry only offers a component on frontends that provide those capabilities; GUI-only components are registered only in kimun-gui, so the TUI never compiles or tests them.
4. **Previews dispatch by content type.** A `Previewer` registry keyed by MIME type; each frontend registers what it can render (GUI: image, PDF, rendered markdown; TUI: text, markdown, metadata). The core picks the best available previewer and falls back to a metadata card plus "open externally". TUI image support via terminal graphics protocols (kitty, sixel) can be added later as just another previewer.
5. **One command registry.** Commands are defined once in the core; the TUI exposes them through keybindings, the GUI additionally through menus, a command palette and mouse actions.
6. **Test the core headlessly.** Most tests target kimun-ui-core (layout resolution, focus order, search, view models). Frontends get thin snapshot tests: ratatui `TestBackend` buffers, GPUI's `#[gpui::test]` with `TestAppContext`.
7. **Feature matrix in the repo.** A small table (component × TUI × GUI) plus a CI check that every shared component has a view in both frontends, or is explicitly marked GUI-only or TUI-only.

## Configurability per frontend

Both frontends use the same layout engine; they differ only in how much of it they expose. Never hardcode the TUI layout — that creates a second code path. Restrict the TUI's configuration surface instead.

|  | TUI | GUI |
| --- | --- | --- |
| Layout | Choose a preset, override slot rules | Full layout tree; drag/resize persisted to config |
| Components | Shared set | Shared set + GUI-only (image preview, PDF viewer) |
| Keymaps | Fully configurable | Fully configurable + menus and command palette |
| Floating | One overlay at a time | Multiple overlays + separate windows |
| Source of config | Hand-edited file | Mostly persisted from interaction, file editable |

Why: terminal space is the hard constraint, so free-form TUI layouts become untestable small-screen edge cases. A few presets (e.g. `sidebar-left`, `results-bottom`, `zen`) plus slot rules cover real needs and can be tested exhaustively at small sizes such as 80×24.

Example TUI layout file:

```toml
# layout.tui.toml
preset = "sidebar-left"

[[rule]]
component = "fulltext_search"
place = { region = "bottom", slot = 0 }
```

Extensibility (plugins) is deferred for both frontends. When added, extension points go in kimun-ui-core first — search sources, matchers, commands, previewers — so they work in both frontends automatically. Extensions that add new visual components are GUI-first.

## Design decision: Ask is a regular view with zoom

Decision: the rail never changes what the main area shows. Ask becomes a regular placeable component, docked in the right sidebar by default, and taking over the editor area becomes an explicit zoom action available to any component.

Problem it solves: today every rail icon toggles a sidebar view except Ask, which replaces the editor. That is a mode switch disguised as a toggle, and it hides the note the user is asking about.

Behaviour:

1. The rail icon toggles Ask like any other view.
2. Docked beside the editor, Ask can use the current note as context.
3. Zoom (shortcut or a button in the view header) expands the focused component over the editor area; the same shortcut or Esc restores it. Zoom works for every component, not only Ask.
4. Zoom is a layout state, not a placement — the component keeps its region and slot and returns there.
5. GUI follow-up: "Open as tab" opens an Ask session in the editor area next to notes (GUI-only capability), started from a command, never from the rail.
6. Optional later: a floating quick-ask overlay for one-off questions about the current note.

Core model change in kimun-ui-core:

```rust
pub struct LayoutState {
    pub placements: HashMap<ComponentId, Placement>, // Docked | Floating | Hidden
    pub zoomed: Option<ComponentId>,                 // overlays the editor area
    pub focus: ComponentId,
}

pub enum Action { /* … */ ToggleView(ComponentId), ToggleZoom, OpenAsTab(ComponentId) }
```

Rendering per frontend: the TUI fills the screen with the zoomed component (like a tmux/Zellij fullscreen pane, plus a status-line hint to exit); the GUI covers the editor area, ideally with a short transition, and keeps the rail visible.

Prior art: Zed panels emit ZoomIn and ZoomOut events in `crates/workspace/src/dock.rs`.

## Requirements checklist

Use these as acceptance criteria for the first iteration.

- [ ] Keybindings are scoped to the focused component, not to screen positions; global bindings live in one place.
- [ ] Focus ring follows layout order and skips hidden or non-focusable components.
- [ ] Any component can be docked in a region or shown floating, with no code change in the component.
- [ ] Each component renders correctly in narrow and wide areas and declares a minimum size; below minimum it shows a placeholder instead of breaking.
- [ ] Config is validated on load: unknown component names, unknown regions and slot conflicts produce a clear error message.
- [ ] Invalid config falls back to the built-in default layout instead of crashing.
- [ ] Components communicate only through messages (e.g. selecting a result emits `OpenNote`).
- [ ] Adding a new search type = new source or matcher, no new UI component.
- [ ] Search sources run off the UI thread and stream results; typing never blocks rendering.
- [ ] Layout config can be reloaded at runtime (stretch goal).

Dual-frontend criteria:

- [ ] The kimun-ui-core crate compiles with no ratatui or GPUI dependency.
- [ ] A shared base config (components, search sources, keymaps) drives both frontends, plus one layout file per frontend (layout.tui.toml, layout.gui.toml), so the GUI can use placements and interactions the TUI cannot.
- [ ] Layout sizes are relative (percent, fill, ratio) with minimums in cells, so the same config works in a terminal and a window.
- [ ] Keymaps resolve to the same core `Action`s in both frontends.
- [ ] A component missing a view for the running frontend is skipped with a warning.

Maintainability criteria:

- [ ] `cargo install` of the TUI pulls no GPUI, image or PDF dependencies.
- [ ] No filtering, ranking or state-transition logic exists in kimun-tui or kimun-gui.
- [ ] Every shared component has a view model tested in kimun-ui-core.
- [ ] GUI-only components (image preview, PDF viewer) are registered only in kimun-gui and declare their required capabilities.
- [ ] Previews fall back to a metadata card when no previewer exists for a content type.
- [ ] CI fails if a shared component lacks a view in either frontend without an explicit GUI-only or TUI-only marker.

* [ ] Every TUI preset renders correctly at 80×24 with each shared component in each slot it allows.

Ask and zoom criteria:

- [ ] Every rail icon only toggles a view; no rail action replaces the editor area.
- [ ] Ask is a regular component, placeable via config like any other, defaulting to the right sidebar.
- [ ] Zoom works on any focused component, restores its previous region and slot, and is exited with the same shortcut or Esc.
- [ ] While zoomed, the UI shows a visible way to exit (status-line hint in the TUI, restore button in the GUI).
- [ ] Ask docked beside the editor receives the current note as context.

## Sources

- [VS Code UX Guidelines – Overview](https://code.visualstudio.com/api/ux-guidelines/overview)
- [VS Code UX Guidelines – Views](https://code.visualstudio.com/api/ux-guidelines/views)
- [VS Code UX Guidelines – Panel](https://code.visualstudio.com/api/ux-guidelines/panel)
- [VS Code UX Guidelines – Sidebars](https://code.visualstudio.com/api/ux-guidelines/sidebars)
- [Emacs Lisp manual – Frame Layouts with Side Windows](https://www.gnu.org/software/emacs/manual/html_node/elisp/Frame-Layouts-with-Side-Windows.html)
- [Emacs Lisp manual – Displaying Buffers in Side Windows](https://www.gnu.org/software/emacs/manual/html_node/elisp/Displaying-Buffers-in-Side-Windows.html)
- [Zellij – Layouts](https://zellij.dev/documentation/layouts)
- [Zellij – Using Layouts for Personal Automation](https://zellij.dev/tutorials/layouts)
- Not verified by link, look up directly: ratatui.rs Application Patterns pages; Telescope.nvim and Helix picker source on GitHub.

GPUI:

- [GPUI crate README (Zed's GPU-accelerated UI framework)](https://docs.rs/crate/gpui-pre/0.3.3) — entities, views implementing `Render`, elements, actions and key contexts; pre-1.0 with frequent breaking changes
- [gpui.rs](https://www.gpui.rs/) — official site with examples
- [Zed source: crates/workspace/src/dock.rs](https://git.secluded.site/zed/blob/main/crates/workspace/src/dock.rs) (mirror; canonical repo is zed-industries/zed on GitHub) — `Panel` trait and `DockPosition`
