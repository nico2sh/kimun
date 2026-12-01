# GUI M0c-2b — Carve the logic `Editor` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Move everything the plain and vim editors *do* out of `TextEditorComponent` into a terminal-free `logic::editor::Editor` (plus a shared `EditorSession` for the per-frame machinery), so the GUI's editor widget can be built on `Editor` + `EditorSession` without any ratatui, crossterm or TUI component code. The TUI keeps the nvim engine, the find bar, the autocomplete layer, the painter and the screen glue, and behaves exactly as before.

**Architecture:**
- `logic::editor::session::EditorSession` — what any editor engine needs per frame: the open note's identity, the revision clock, search needles, the `EditorDisplay` (layout, viewport, parse cache), background parse/layout jobs, the `Notifier`; and `prepare_frame(..)`, today's logic half of `render`.
- `logic::editor::textarea::TextareaBackend` — the rope buffer + typing run + `InputInterpreter` (plain | vim), with the vim-state queries that `BackendState` delegated.
- `logic::editor::Editor` — `TextareaBackend` + an `EditorSession` + the textarea-only state (`drag_origin`, painted `selection`, `last_insert_session`, queued `EditorRequest`s), and every textarea-only operation: lifecycle, dirty/revision, edits, clipboard, text actions, vim key stage + direct key path, pointer input. Returns a neutral `Handled` instead of the TUI's `EventState`.
- TUI: `BackendState::Textarea(Box<Editor>) | Nvim(NvimBackend)` (ADR-0009 stays: an enum with inherent methods, no trait). The nvim arm uses a component-owned `nvim_session: EditorSession`. `TextEditorComponent` keeps the find bar, the autocomplete controller, the nvim host, `rect`, `key_bindings`, the painter state, `render`, `covers`, `hint_shortcuts`, and the thin wrapper around key/mouse input that runs the popup and find-bar stages *before* `Editor` and the autocomplete diff *after* it.

**Tech Stack:** Rust 2024, ratatui/crossterm (TUI only), tokio (background jobs).

**Spec:** `design/adr/0049-the-gui-is-a-sibling-frontend-over-shared-modules.md`; `design/plans/2026-11-02-gui-m0c-inventory-editor.md` (§1 fields, §2 methods, §6 carve, §7 tests — line numbers are stale: **locate code by name**); M0c-1 and M0c-2a plans for method. ADR-0009 (editor backend enum methods) and ADR-0036/0037 for the undo-group/edit-buffer vocabulary.

**Decisions taken for this plan (the three open questions from M0c-2a, answered; flagged to the user at hand-off):**
1. **Where `note`/`revs`/needles/display/jobs live.** In `EditorSession`, owned by `Editor` (textarea arm) and by a component-owned `nvim_session` (nvim arm). No duplication of logic, no shared mutable state, and the GUI gets one object.
2. **Result type.** `Editor` returns `logic::editor::Handled { Consumed, NotConsumed }`; the TUI maps it to `EventState`. Things the editor does not own are queued as `EditorRequest`s (extended here: `OpenSearch`, `SearchNext`, `SearchPrev`, `ViewportScrolled`).
3. **How the TUI-owned layers read the buffer.** The autocomplete controller and the find bar get `Editor::buffer() -> &RopeBuffer`, `Editor::buffer_mut() -> &mut RopeBuffer`, `Editor::cursor()`, `Editor::revision()`, and `Editor::finish_external_edit() -> bool` (= today's `apply_edit_outcome`: bumps the revision and signals parse damage; it does not touch the selection), called after the layer edited the buffer.
4. Out of scope: moving the find bar or autocomplete (they keep their TUI types and `SingleLineInput`), `LineInput`, the nvim arm, the `click_to_logical_u16` bug, the GUI itself.

## Global Constraints

- **No user-visible change** other than what a task states. Baselines (capture at the start of Task 1 and re-check after every task): `cargo test -p kimun-notes --lib` (expected 2500 passed, 9 ignored), `cargo nextest run --workspace --no-fail-fast` (expected 3809 passed, 22 skipped — record the real number), 51 insta snapshots and 4 overlay-cell tests untouched (`INSTA_UPDATE=no`; `find tui -name '*.snap.new'` prints nothing). The test-name list is identical before/after every task except additions the task lists (capture command below). Tests keep their names even when they move modules.
- `tui/src/logic/` must not name `ratatui`, `crossterm`, `egui`, `eframe`, `Theme`, `Rect`, nor import `crate::components`, `crate::app::`, `crate::app_screen` (`bash .github/scripts/check-logic-layer.sh`).
- Moves are **verbatim** (docs, bodies) except the edits a task lists (receiver changes such as `self.backend.as_textarea_mut()?` → `self.buf`, removed guards, parameters). No re-export shims: repoint importers. Plain `mv`; **no git write commands** (the user commits himself). IDE diagnostics go stale after moves; `cargo` is authoritative.
- After **each** task: `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace` (moved docs with links into components become plain code spans), `cargo check --profile bench --workspace --all-targets`, `cargo clippy -p kimun-notes --all-targets -- -D warnings`, `python3 .github/scripts/check-host-fs.py`, `cargo test -p kimun-gui` (4), `rustfmt --edition 2024` on touched files, `cargo fmt --all -- --check`.
- The public methods of `TextEditorComponent` used by `app_screen/editor.rs`, `app_screen/editor_input.rs` and `app_screen/panel_set.rs` keep their names and signatures (`new`, `set_vault`, `open_note`, `renamed_to`, `set_text`, `get_text`, `content_revision`, `mark_saved(_at_revision)`, `is_dirty`, `cursor_pos`, `view_snapshot`, `text`, `set_search_needles`, `space_leads`, `mouse_drives_cursor`, `covers`, `claim`, `follow_target_at_cursor`, `paste_text`, `insert_at_cursor`, `take_clipboard_image`, `take_selection_for_external_paste`, `apply_text_action`, `jump_to_row`, `open_or_advance_search`, `open_replace`, `close_autocomplete`, `set_notifier`, `take_requests`, `Component::{handle_input, render, hint_shortcuts}`). Internally they become two-arm delegations (`Textarea(ed) => ed.foo()`, `Nvim(..) => <existing nvim code>`).
- Test-name capture used by every task:
  ```bash
  cargo test -p kimun-notes --lib -- --list 2>/dev/null | grep ': test' | sed 's/: test//' | sed 's/.*:://' | sort > "$OUT"
  ```
- Cold lint before the gates in Task 9: `find core server tui gui -name '*.rs' -print0 | xargs -0 touch`.

## Review Focus

1. **Frame preparation order is part of the contract.** `prepare_frame` must keep today's order: (nvim frame_sync, outside) → drain parse/layout results → snapshot → `revs.adopt` → `display.update_sized` (preview variant when a replace preview is showing) → stale-needle clear → `set_needles` → overlays (selection, preview spans, find matches) → spawn pending parse/layout jobs. Reordering changes what the first frame after an edit shows. Pinned by the 54 snapshot tests, the overlay tests and the background-job tests.
2. **The find bar still outranks the vim engine; the popup still outranks the bar; the bar still consumes every key (including unmapped ones).** The wrapper around `Editor::handle_key` must run exactly the old stage order (Task 6).
3. **Vim's find actions and the popup-closing wheel** now flow through `EditorRequest`s. A request must be drained *in the same `handle_input` call* that produced it (not on the next event), so `/`, `n`, `N` and wheel-scroll behave frame-identically.
4. **Undo grouping** (typing runs, vim sessions, replace-as-one-undo) and the **selection mirror** (`selection`, `sync_highlight`) move as a unit with the edit operations; any external edit by the find bar or autocomplete must go through `finish_external_edit`.
5. **Nvim recovery** (`maybe_recover_from_dead_nvim` / `ensure_autocomplete_for_textarea`) must carry the nvim session (note, revisions, needles, display, notifier) into the new `Editor`, so a fallback does not lose the open note or the dirty state. Cannot be tested without a live nvim — review by reading; the plan requires the implementer to unit-test the session hand-over function.
6. **Logic stays terminal-free**; the TUI keeps compiling every integration test and bench with import-path changes only.

---

### Task 1: `EditorSession`, `BackgroundJobs`, `prepare_frame`; the painter split

**Files:**
- Create: `tui/src/logic/editor/session.rs`, `tui/src/logic/editor/jobs.rs`
- Modify: `tui/src/logic/editor/mod.rs`, `tui/src/components/text_editor/mod.rs`, `tui/src/components/text_editor/view.rs`, `tui/src/app_screen/editor.rs` (only if it names moved fields)

**Interfaces:**
- Produces:
  ```rust
  // logic::editor::jobs
  pub struct BackgroundJobs { /* full_parse_task, layout_task: SingleSlotTask<()>, full_parse_tx/rx, layout_tx/rx */ }
  impl BackgroundJobs {
      pub fn new() -> Self;
      /// Drain completed parse/layout results into the display (today's two `while let Ok(..) = rx.try_recv()` loops in `render`).
      pub fn pump(&mut self, display: &mut EditorDisplay);
      /// Spawn the real parse / layout if the display asked for one (today's two spawn blocks in `render`).
      /// `parse_text` is the text the display is DRAWING (the preview's when a replace preview is showing).
      pub fn spawn_pending(&mut self, display: &mut EditorDisplay, parse_text: crate::ropetext::Text, notifier: Option<Notifier>);
  }
  // logic::editor::session
  pub struct EditorSession {
      pub note: Option<VaultPath>, pub revs: Revisions, pub needles: Vec<String>,
      pub display: EditorDisplay, pub jobs: BackgroundJobs, pub notifier: Option<Notifier>,
  }
  pub struct FrameInput<'a> {
      pub snapshot: EditorSnapshot<'a>,      // the single producer (borrowed for textarea, owned for nvim)
      pub width: u16, pub height: u16,
      pub selection: Option<((usize, usize), (usize, usize))>,   // what is painted as selection (bar's current match, else the editor's selection)
      pub preview: Option<Vec<String>>,       // replace-preview lines, when showing
      pub preview_overlays: Vec<Overlay>,     // preview spans + find matches, already converted to `Overlay`s by the caller
  }
  impl EditorSession {
      pub fn new() -> Self;
      pub fn prepare_frame(&mut self, input: FrameInput<'_>);
  }
  ```
  `prepare_frame` is the body of `TextEditorComponent::render` from "drain completed parse results" through "spawn pending layout job", verbatim, with `self.view`→`self.display`, `editor_rect`→`(width, height)`, and the find-bar-specific values passed in through `FrameInput` (the component computes `overlay`/`preview`/`matches` from its `FindBar` exactly as now and converts `p.row,p.start,p.end,p.is_current` / `matches` to `Overlay`s; selection overlays are built inside `prepare_frame` from `selection`, as in the existing code).
- Painter: in `view.rs` extract the painting half of `MarkdownEditorView::render` (everything after `self.frame(..)`: lines → Paragraph, cursor position + shape, `last_cursor_screen`) into `pub(super) fn paint_frame(f: &mut Frame, rect: Rect, theme: &Theme, frame: &EditorFrame, focused: bool, cursor_shape: Option<CursorShape>, painter: &mut PainterState)` with `pub(super) struct PainterState { pub applied_cursor_style: Option<CursorShape>, pub last_cursor_screen: Option<(u16, u16)> }`. `MarkdownEditorView` (still used by tests/benches) keeps its wrapper shape and calls `paint_frame` with its own `PainterState`. The component owns one `PainterState` (replacing its use of `view.last_cursor_screen`: 8 reads in `mod.rs`).

- [ ] **Step 1: Baselines** — capture names, lib/nextest counts, integration counts (`INSTA_UPDATE=no cargo test -p kimun-notes --tests 2>&1 | grep '^test result'`).
- [ ] **Step 2: Failing tests (logic side).** In `session.rs` tests: `prepare_frame_adopts_the_snapshot_revision`; `prepare_frame_clears_needles_once_the_revision_moves_on` (arm needles via `revs`, advance revision, assert `needles` empty and `revs.needles_stale()` false after); `prepare_frame_turns_a_multirow_selection_into_one_overlay_per_row` (selection (0,2)-(2,1) → three `Selection` overlays: 2.., 0..MAX, 0..1 — read the existing assembly for the exact bounds); `prepare_frame_spawns_the_parse_job_for_a_large_buffer_and_pump_installs_it` (a >1000-line buffer; `#[tokio::test]`; spawn, await the notifier counter, `pump`, assert the display no longer holds a placeholder parse); same for layout if cheap. Fixtures: reuse the display tests' helpers (`make_view_for_lines`, `frame_row_text`). RED (types missing).
- [ ] **Step 3: Implement** `jobs.rs`, `session.rs` by moving the existing code (see Interfaces). `EditorSession::new()` = the field initialisers from `TextEditorComponent::new` (`note: None`, `Revisions::new()`, `Vec::new()`, `EditorDisplay::new()`, `BackgroundJobs::new()`, `notifier: None`).
- [ ] **Step 4: Rewire the component** (still one backend-agnostic `session` field for BOTH backends this task): replace the fields `note, revs, search_needles, view, full_parse_task, layout_task, full_parse_tx/rx, layout_tx/rx, notifier` by `session: EditorSession` and `painter: PainterState`; mechanical renames elsewhere (`self.revs.` → `self.session.revs.`, `self.view.` → `self.session.display.`, `self.view.last_cursor_screen` → `self.painter.last_cursor_screen`, `self.note` → `self.session.note`, `self.search_needles` → `self.session.needles`, `self.notifier` → `self.session.notifier`). `render` becomes: bar-row split and `self.rect` store → selection (bar's current match, else `self.selection`; nvim: `nvim_host.frame_sync`) → bar overlay/preview → build `FrameInput` → `self.session.prepare_frame(input)` → `let frame = self.session.display.frame(editor_rect.width, editor_focused)` → `paint_frame(..)` → empty-note tip → bar render → autocomplete poll + popup render (unchanged). The `snapshot_from_backend` free fn is still called to produce `FrameInput.snapshot`.
- [ ] **Step 5: Verify** — names = before + the new session tests only; counts; no `.snap.new`; per-task gates; `grep -n 'ratatui\|crossterm\|Theme\|Rect' tui/src/logic/editor/session.rs tui/src/logic/editor/jobs.rs | grep -v '^[^:]*:[0-9]*: *//'` empty. The 54 snapshot tests and `a_finished_background_parse_wakes_the_host` are the order guards.

---

### Task 2: `TextareaBackend` and its vim delegations move to `logic`

**Files:**
- Create: `tui/src/logic/editor/textarea.rs`
- Modify: `tui/src/logic/editor/mod.rs`, `tui/src/components/text_editor/backend.rs`, `tui/src/components/text_editor/mod.rs`

**Interfaces:**
- Produces: `logic::editor::textarea::{TextareaBackend, InputInterpreter}` (definitions verbatim from `backend.rs`, `direct`/`vim` constructors included) and, as **inherent methods on `TextareaBackend`**, the textarea-arm bodies of every `BackendState` delegation: `is_vim`, `modal_is_insert`, `mode_label`, `pending_input_hint`, `space_leads`, `is_visual_line`, `reset_input_state`, `sync_mouse_selection`, `visual_range`, `selection_as_shown`, `visual_is_empty`, `copy_visual`, `select_dragged`, `adopt_host_selection`, `conclude_visual`, `vim_handle_key(&KeyInput) -> Option<VimKeyOutcome>`. Signatures: identical to `BackendState`'s, minus the `&self` enum dispatch.
- `BackendState` keeps its name, enum shape (`Textarea(TextareaBackend)`, `Nvim(NvimBackend)`) and every public method; the Textarea arm of each becomes a one-line call to the method above. `from_settings` stays in `backend.rs`.

- [ ] **Step 1: Baselines** (names, counts).
- [ ] **Step 2: Move** `InputInterpreter` + `TextareaBackend` + the Textarea-arm bodies (cut verbatim from the `match` arms of `BackendState`'s methods into methods of `TextareaBackend`). `backend.rs` imports them from `crate::logic::editor::textarea`. Intra-doc links in moved docs that point into components become plain code spans.
- [ ] **Step 3: Verify** — pure move: names identical, counts identical, per-task gates, `grep -n 'ratatui\|crossterm' tui/src/logic/editor/textarea.rs` empty.

---

### Task 3: `Editor` takes the textarea state; `BackendState::Textarea(Box<Editor>)`

**Files:**
- Create: `tui/src/logic/editor/editor.rs` (declared `pub mod editor;` and re-exported as `logic::editor::Editor`), `tui/src/logic/editor/handled.rs`
- Modify: `tui/src/logic/editor/mod.rs`, `tui/src/logic/editor/request.rs`, `tui/src/components/text_editor/backend.rs`, `tui/src/components/text_editor/mod.rs`, tests in `mod.rs`

**Interfaces:**
- Produces:
  ```rust
  // logic::editor::handled
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum Handled { Consumed, NotConsumed }
  // logic::editor::request — extended
  pub enum EditorRequest { ContextMenu, OpenSearch, SearchNext, SearchPrev, ViewportScrolled }
  // logic::editor::editor
  pub struct Editor {
      pub(crate) buf: TextareaBackend,
      pub(crate) session: EditorSession,
      drag_origin: Option<(usize, usize)>,
      selection: Option<((usize, usize), (usize, usize))>,
      last_insert_session: bool,
      requests: Vec<EditorRequest>,
  }
  impl Editor {
      pub fn new(vim: bool) -> Self;
      /// Used by nvim death recovery: textarea editor over `text`, taking over the dead nvim's session.
      pub fn from_session(text: crate::ropetext::Text, vim: bool, session: EditorSession) -> Self;
      pub fn session(&self) -> &EditorSession;  pub fn session_mut(&mut self) -> &mut EditorSession;
      pub fn buffer(&self) -> &RopeBuffer;  pub fn buffer_mut(&mut self) -> &mut RopeBuffer;
      pub fn take_requests(&mut self) -> Vec<EditorRequest>;
  }
  ```
- `BackendState::Textarea(Box<Editor>)`; `BackendState::as_textarea(_mut)` / `as_textarea_parts_mut` return the buffer / `(buffer, typing run)` of the inner `Editor` (so existing call sites keep compiling); new `BackendState::as_editor(&self) -> Option<&Editor>` and `as_editor_mut`.
- The component now has `nvim_session: EditorSession` (used when the backend is nvim) and a helper pair `fn session(&self) -> &EditorSession` / `fn session_mut(&mut self) -> &mut EditorSession` choosing `editor.session` or `nvim_session`. The component's `session` field from Task 1 is removed; `selection`, `drag_origin`, `last_insert_session`, `requests` fields move into `Editor`; `self.selection` reads become `self.selection()` / `selection_mut()` helpers (nvim: always `None`, a local dummy). Where a call site needs the buffer and the session at once, use the `Editor`'s own fields inside `Editor` methods (Task 4+); until then use `if let Some(ed) = self.backend.as_editor_mut() { let (buf, session) = (&mut ed.buf.ta, &mut ed.session); .. }`.
- `Editor::new(vim)` builds `TextareaBackend::vim(empty)`/`direct(empty)` the way `BackendState::from_settings` does for the Plain/Vim settings (read it); `TextEditorComponent::new` still calls `BackendState::from_settings`.

- [ ] **Step 1: Baselines + a failing test** `editor_exposes_buffer_cursor_and_revision_without_a_component`: construct `Editor::new(false)`, `buffer_mut().insert_str(..)`-equivalent via the buffer API used in tests today, assert `buffer().text()` and `cursor()`; and `Editor::new(true)` reports `is_vim` through its backend. RED (types missing).
- [ ] **Step 2: Implement the types and the field move.** Do the field move as one mechanical pass: the compiler lists every `self.selection`/`self.drag_origin`/`self.last_insert_session`/`self.requests`/`self.session` use; convert each to the helpers above. Nvim recovery (`maybe_recover_from_dead_nvim`, `ensure_autocomplete_for_textarea`): the replacement of `BackendState::Nvim` by `BackendState::Textarea(Box<Editor::from_session(text, vim, std::mem::take(&mut self.nvim_session))>)` is the hand-over (`EditorSession` needs `Default` = `new()` for `mem::take`; add it). **Unit-test the hand-over** (`from_session_keeps_note_revisions_and_needles`) on a hand-built session — nvim itself is untestable here.
- [ ] **Step 3: Tests.** Add `#[cfg(test)]` accessors on `TextEditorComponent` so the ~90 field-poking tests change mechanically: `fn ta(&mut self) -> &mut RopeBuffer` (backs `get_ta`), `fn selection_for_test(&self)`, `fn search_for_test(&mut self) -> &mut Option<FindBar>`, `fn rect_for_test`, `fn revs_for_test`. Fix `get_ta` and the `make_editor`/`make_vim_editor` fixtures; replace `editor.selection`, `editor.search`, `editor.rect`, `ed.revs`, `editor.backend` by the accessors **keeping every test name**.
- [ ] **Step 4: Verify** — names = before + the two new tests; counts; per-task gates; the guard.

---

### Task 4: Lifecycle, revisions, queries and edit bookkeeping move into `Editor`

**Files:**
- Modify: `tui/src/logic/editor/editor.rs`, `tui/src/components/text_editor/mod.rs`
- Create: `tui/src/logic/editor/claim.rs` (the types `FollowTarget`, `EditorClaim`, `ClipboardImage`, `linkable_url`, `try_build_markdown_link`, `has_trigger_before_cursor`, `char_col_to_byte`, `LINKABLE_PASTE_SCHEMES`, `WHEEL_SCROLL_ROWS`, `preview_revision`, moved verbatim from the top of `mod.rs` with their tests)

**Method migration table (move verbatim; textarea-only `as_textarea…` guards disappear):**

| Component method (name) | Becomes | Component keeps |
|---|---|---|
| `text`, `view_snapshot`, `cursor_pos`, `get_text`, `content_revision`, `is_dirty` | `Editor::{text, view_snapshot, cursor, get_text, content_revision, is_dirty}` | two-arm delegation (nvim arm = existing code) |
| `set_search_needles`, `open_note`, `renamed_to`, `set_text`, `load`, `mark_saved`, `mark_saved_at_revision` | `Editor::*` (use `self.session.{note,revs,needles}` and `self.session.display.note_bulk_edit()`) | two-arm delegation |
| `bump_content`, `interrupt_typing`, `sync_insert_session`, `after_edit`, `apply_edit_outcome`, `undo_grouped`, `redo_grouped`, `sync_highlight`, `extend_visual_selection_inclusive` | `Editor::*` (the last as private) ; `apply_edit_outcome` is also exposed as `pub fn finish_external_edit(&mut self) -> bool` | wrappers for the nvim-neutral parts the find bar/autocomplete call |
| `space_leads`, `mouse_drives_cursor` (textarea arm), `claim`'s buffer-derived part, `follow_target_at_cursor` | `Editor::*` | `claim` also checks `self.search`/`self.autocomplete` (TUI layers) — stays in the component, calling `Editor` for the rest |
| `build_editor_host_snapshot`, `EditorHostSnapshot` | stay TUI (autocomplete layer) but read `Editor::buffer()`/`revision()` | |

- [ ] **Step 1: Baselines.**
- [ ] **Step 2: Move the code groups above in this order, compiling after each group** (types in `claim.rs` first; then the lifecycle group; then the bookkeeping group). Replace `self.view.X` by `self.session.display.X`. Where the old code read `self.backend` to branch on nvim, the Editor method has no branch; the component's delegation keeps the nvim arm's existing body verbatim.
- [ ] **Step 3: Tests.** Move the ~60 tests that exercise only these functions without the component (`has_trigger_before_cursor` ×6, `linkable_url`/`try_build_markdown_link` ×~10, `char_col_to_byte`, `preview_revision`) next to the moved code (module path changes only). Everything that goes through `make_editor()` stays.
- [ ] **Step 4: Verify** — names identical (moved tests keep names); counts; per-task gates; grep: `grep -n 'ratatui\|crossterm\|crate::components' tui/src/logic/editor/{editor,claim}.rs` empty.

---

### Task 5: Edit operations and the clipboard move into `Editor`

**Files:**
- Modify: `tui/src/logic/editor/editor.rs`, `tui/src/components/text_editor/mod.rs`

**Method migration table:**

| Component method | Becomes |
|---|---|
| `copy_selection_to_clipboard(tx)`, `paste_from_clipboard(tx)`, `paste_text(text, tx)` (textarea arm; the find-bar routing stays in the component's wrapper), `insert_at_cursor(text, tx)` (textarea arm), `take_clipboard_image`, `take_selection_for_external_paste` | `Editor::{copy_selection_to_clipboard, paste_from_clipboard, paste_text, insert_at_cursor, take_clipboard_image, take_selection_for_external_paste}` using `crate::logic::clipboard` |
| `wrap_selection`, `apply_text_action`, `smart_enter`, `jump_to_row`, `indent_lines` | `Editor::*` |
| `close_autocomplete`, `set_notifier`, `install_notifier_on_autocomplete`, `ensure_notifier` | stay on the component; `set_notifier` also calls `editor.session_mut().notifier = Some(..)` (or `nvim_session`) |

`paste_text`/`insert_at_cursor` currently begin with `ensure_notifier(tx)` and may route text into the find bar: keep that prologue in the component wrapper, then call `Editor::paste_text(text, tx)` for the textarea arm.

- [ ] **Step 1: Baselines.**
- [ ] **Step 2: Move the groups, compiling after each.** `tx` stays a parameter (`&AppTx`) for flashes. Nvim-specific branches (`nvim.paste(text, tx)` etc.) remain in the component's delegation, unchanged.
- [ ] **Step 3: Tests** — the clipboard/paste/text-action tests drive the component and keep working through the delegations; add `editor_paste_text_replaces_the_selection` and `editor_apply_text_action_bold_wraps_the_selection` as **logic-level** tests on a bare `Editor` (new tests; they prove the GUI can drive these without a component).
- [ ] **Step 4: Verify** — names = before + the two new tests; counts; per-task gates; the clipboard tests (headless-tolerant) green.

---

### Task 6: Input moves into `Editor`: `handle_key`, `handle_pointer`

**Files:**
- Modify: `tui/src/logic/editor/editor.rs`, `tui/src/logic/editor/request.rs`, `tui/src/components/text_editor/mod.rs`

**Interfaces:**
- Produces:
  ```rust
  impl Editor {
      /// The vim stage and the direct-edit path, for one already-mapped key. `None` input means an unmapped key: use `ignore_unmapped_key`.
      pub fn handle_key(&mut self, key: KeyInput, tx: &AppTx) -> Handled;
      pub fn ignore_unmapped_key(&mut self) -> Handled;      // today's `ignore_unmapped_key`
      pub fn handle_pointer(&mut self, pointer: &PointerInput, tx: &AppTx) -> Handled;   // today's `handle_mouse` body
      pub fn ignored_pointer(&mut self) -> Handled;
  }
  ```
  `handle_key` = the current `handle_input` vim block (`vim_handle_key` → `apply_edit_outcome` → the match on `VimKeyOutcome`, host actions) followed, for `PassThrough` and plain mode, by `handle_textarea_key`. Host actions: `OpenPalette` → `tx.send(LeaderAction::Palette)` as today; `OpenSearch{..}` → `requests.push(EditorRequest::OpenSearch)`; `SearchNext/Prev` → `SearchNext`/`SearchPrev`; `ClipboardCopy/Cut/Paste` unchanged (they call `crate::logic::clipboard`, `paste_from_clipboard`). In `handle_pointer`, the wheel branch becomes `if self.session.display.scroll_by(delta) { self.requests.push(EditorRequest::ViewportScrolled) }` instead of closing the autocomplete popup.
- Component wrapper (TUI) for a key event, in this exact order: `maybe_recover_from_dead_nvim`; `ensure_notifier(tx)`; `session.display.follow_cursor()`; popup stage (raw key); find-bar stage (raw key, consumes everything while open, with `interrupt_typing` via `editor.interrupt_typing_public()` — expose `pub fn end_typing(&mut self)`); **if textarea backend**: `let rev_before = ed.revision(); let cursor_before = ed.cursor(); let handled = match key_input(key) { Some(i) => ed.handle_key(i, tx), None => ed.ignore_unmapped_key() }; then drain `ed.take_requests()` IN THIS CALL`: `OpenSearch` → `self.open_or_advance_search()`, `SearchNext` → `self.search_repeat(false)`, `SearchPrev` → `self.search_repeat(true)`, `ContextMenu` → re-queue for the screen (keep it in `Editor.requests`; do not drain it here — `take_requests` is the screen's poll), `ViewportScrolled` → `self.autocomplete.close()`; then the autocomplete before/after diff (`sync_autocomplete` / `refresh_autocomplete_if_open`) exactly as today; **else (nvim)** `handle_nvim_key` as today. **Important:** the old code ran `apply_edit_outcome` + `refresh_autocomplete_if_open` *inside* the vim `CursorOnly` arm, and returned early for `TextMutated`/`CursorOnly`/`NoOp`/`Host`; the autocomplete diff block applies only on the direct path. Keep that distinction: have `handle_key` return `Handled` plus set a flag readable as `Editor::last_key_was_direct() -> bool` (true only when the key fell through to the direct path), and have the wrapper apply the diff only then; the vim-arm `refresh_autocomplete_if_open` stays in the wrapper keyed off a returned `KeyPath::{VimConsumedCursorOnly, VimOther, Direct}` — implement as `pub fn handle_key(..) -> (Handled, KeyPath)` if a flag is awkward. Choose the smaller diff and document it.
- Mouse wrapper: popup stage (raw), `covers` gate, `pointer_input`, then `ed.handle_pointer(..)` (or `ignored_pointer`), drain requests (`ViewportScrolled` → close popup), the autocomplete diff, Left-down `sync_mouse_selection(false)`, `sync_highlight` — same order as today. `EventState` ← `Handled`.

- [ ] **Step 1: Baselines + pin tests FIRST (green on current code).** Add, driving the component: `vim_search_keys_open_and_repeat_the_find_bar_in_the_same_call` (`/` opens the bar in the same `handle_input`; `n` and `N` move the match), `wheel_scroll_closes_the_autocomplete_popup`, `ctrl_v_in_vim_visual_replaces_the_selection_atomically` (if not already covered — grep first), `vim_normal_motion_refreshes_an_open_popup` (cursor-only vim key refreshes the popup, per the old `CursorOnly` arm). They pin today's behaviour before any code moves.
- [ ] **Step 2: Move** the code; write the wrapper per the Interfaces; keep `handle_nvim_key` and the nvim arms untouched.
- [ ] **Step 3: Logic-level tests** on a bare `Editor`: `editor_handle_key_types_and_undoes_without_a_component` (type "ab", `Ctrl+z`), `editor_vim_slash_queues_open_search`, `editor_wheel_scroll_queues_viewport_scrolled`, `editor_unmapped_key_ends_the_run_and_is_consumed`, `editor_pointer_click_places_the_cursor` (needs `session.display` updated with `update_sized` first — mirror an existing click test).
- [ ] **Step 4: Verify** — pin tests green before and after; the 85 key-driven tests and 10 mouse tests unchanged and green; names = before + pin tests + logic tests; counts; per-task gates.

---

### Task 7: Tidy the component, the nvim hand-over, and the tests

**Files:**
- Modify: `tui/src/components/text_editor/mod.rs`, `tui/src/components/text_editor/backend.rs`

- [ ] **Step 1:** Remove everything now dead (`snapshot_from_backend` textarea arm moved into `Editor::snapshot`; unused helpers; `#[allow(dead_code)]` shims introduced earlier); `grep -n 'allow(dead_code)' tui/src/components/text_editor/*.rs` — each remaining one needs a reason comment.
- [ ] **Step 2:** `ensure_notifier` stays on the component (TUI convenience), `set_notifier` sets both the active session and the autocomplete controller.
- [ ] **Step 3:** The component's production code should now name only: TUI layers (find bar, autocomplete, nvim host, painter), `Editor`/`BackendState`, and crossterm in the popup/find-bar/nvim stage signatures. List remaining `KeyEvent`/`MouseEvent` mentions and `BackendState::` structural matches in the report (the inventory counted 18 structural `BackendState::` mentions before; expect far fewer).
- [ ] **Step 4: Verify** — names/counts unchanged from Task 6; per-task gates.

---

### Task 8: Move the remaining pure tests next to the logic

**Files:** `tui/src/logic/editor/editor.rs` (tests), `tui/src/components/text_editor/mod.rs`

- [ ] Move the tests that need no component (the ~52 "never call handle_input/render" tests — direct API: `set_text`/dirty/revision, `mark_saved*`, `open_note`/`renamed_to`, follow-target, `claim`-less queries) to `Editor` unit tests, rewriting `make_editor()` to `Editor::new(false)` and `dummy_tx()` as needed. Names unchanged. Tests that render, use the find bar, autocomplete or `rect` stay in the component. Report counts moved/stayed.
- [ ] Verify names identical, counts identical, per-task gates.

---

### Task 9: Record the vocabulary and run every gate

**Files:** `CONTEXT.md`, `design/adr/0049-the-gui-is-a-sibling-frontend-over-shared-modules.md`

- [ ] **Step 1: CONTEXT.md** — in `### GUI` after **Editor request**, add (format as the neighbours; check **Editor backend** / **Edit buffer** wording first and cross-link by name):
  ```md
  **Editor**:
  The **Logic layer**'s plain-or-vim text editor (`Editor`): an **Edit buffer** with its typing and undo grouping, the vim engine when selected, and everything a key, a pointer gesture, a paste or a text action does to them. It reports what it does not own as **Editor requests**; the **TUI**'s find bar, autocomplete popup and nvim engine live around it, not inside it.
  _Avoid_: editor component (the TUI wrapper), text area, widget.

  **Editor session**:
  What any editor engine keeps between frames — the open note, the revision clock, search needles, the **Editor display** and its background parse and layout jobs, and the redraw hook — and the one call (`prepare_frame`) that turns a snapshot into a frame's worth of state.
  _Avoid_: editor state (too wide), document, view.
  ```
- [ ] **Step 2: ADR-0049** — Decision §4 one sentence: the logic `Editor` owns the plain and vim editors and an `EditorSession`; the TUI keeps nvim, the find bar, autocomplete and the painter around it. Consequences: M0c is complete; GUI milestones M1–M3 build on `Editor` + `EditorSession` + `EditorFrame`; the find bar and autocomplete are decoupled just before M4 and their own milestone (`Editor::buffer_mut` + `finish_external_edit` + `EditorRequest` are their seam); nvim death recovery hands its session to a fresh `Editor`.
- [ ] **Step 3: Gates** — cold-lint `touch`; in order: `cargo fmt --all -- --check`; `bash .github/scripts/check-logic-layer.sh`; the ropetext/server_client boundary grep; `python3 .github/scripts/check-host-fs.py`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo check --profile bench --workspace --all-targets`; `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`; `INSTA_UPDATE=no cargo nextest run --workspace --no-fail-fast`; `find . -name '*.snap.new' -not -path './target/*'`; `cargo fmt --all -- --check`. Expected: all exit 0; nextest = the Task 1 baseline + the net-new tests of Tasks 1–6. Also report `grep -rn -E 'ratatui|crossterm|egui|eframe|Theme|\bRect\b' tui/src/logic | grep -v '^[^:]*:[0-9]*: *//'` (only the pre-existing `logic/message.rs` `Theme` payload) and the remaining logic→non-logic imports.

---

## What follows (not in this plan)

The framework conversation (the user's decision point), then M1: the GUI plain editor on `Editor` + `EditorSession` + `EditorFrame` (hit-testing, caret, selection, scroll, autosave), M2 vim, M3 markdown rendering. Find bar → logic just before M4 (`LineInput`, `FindBar` split); autocomplete core → logic in its own milestone.

## Self-review

- **Spec coverage:** the three open questions → Decisions 1–3; inventory §8 steps 5–6 → Tasks 1–7; §7 tests → Tasks 3 (accessors), 8 (moves); the Editor/EditorEngine idea from the inventory is realised as `BackendState::Textarea(Box<Editor>)` + `nvim_session` (ADR-0009 kept; no new enum, no duplicated session logic).
- **Placeholders:** moved code is "verbatim with listed receiver edits" because the bodies are thousands of lines; every new type and every behavioural join (frame order, key stage order, request draining, nvim hand-over) is spelled out. Task 6's wrapper note allows the implementer to choose between a returned `KeyPath` and a flag but demands the smaller diff and a documented choice — both preserve the stated semantics.
- **Type consistency:** `EditorSession`, `FrameInput`, `BackgroundJobs`, `Editor`, `Handled`, `EditorRequest` (5 variants after Task 3), `PainterState`, `paint_frame` appear with the same names and signatures in every task that uses them; `finish_external_edit` is the single seam for find bar and autocomplete edits.
- **Review Focus coverage:** 1 → Task 1 tests + snapshots; 2 and 3 → Task 6 pin tests; 4 → Tasks 4–5 (moved as a unit) and the `finish_external_edit` seam; 5 → Task 3 hand-over test; 6 → guard in every task and Task 9 greps.
