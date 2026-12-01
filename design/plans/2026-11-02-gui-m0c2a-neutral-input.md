# GUI M0c-2a — Neutral editor input and side-effect seams Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make everything that goes *into* and *out of* `TextEditorComponent` terminal-free — pointer input, key input through the direct-edit path, the OS clipboard, host requests, and the redraw hook — so that M0c-2b can carve a logic `Editor` out of it without any crossterm type, `arboard` call or `AppTx` plumbing left inside.

**Architecture:** `logic::input` gains `PointerInput`; `handle_textarea_key` and `handle_mouse` take `KeyInput`/`PointerInput` (crossterm is converted once at the top of `handle_input`); `with_clipboard`/`yank` move to `logic::clipboard`; the pub `wants_context_menu` flag becomes `EditorRequest` + `take_requests()`; the lazily-bound `redraw_tx` becomes a `Notifier` callback. Nothing is carved yet: the component keeps owning the find bar, the autocomplete controller and the nvim arm.

**Tech Stack:** Rust 2024, crossterm/ratatui (TUI side only), arboard (clipboard, terminal-free).

**Spec:** `design/adr/0049-the-gui-is-a-sibling-frontend-over-shared-modules.md`, `design/plans/2026-11-02-gui-m0c-inventory-editor.md` (§3 input precedence, §4 effects, §8 proposal). Prior plans for method: M0a, M0b, M0c-1 in `plans/`. Line numbers in the inventory predate M0c-1: **locate code by name.**

**Decisions taken for this plan (flagged to the user at hand-off; reopen only with them):**
1. **The find bar and the autocomplete controller stay TUI-owned layers around the editor** until M4 (find) and the autocomplete milestone — they are *not* moved here, matching ADR-0049 §3 (decouple just before the milestone that needs it). Consequence for M0c-2b: the logic `Editor` reports vim's find actions as `EditorRequest`s and the TUI component acts on them.
2. **`KeyInput` goes only as deep as the direct-edit path.** The popup, the find bar and the nvim arm keep receiving the raw crossterm key; they are TUI layers.
3. **The clipboard stays synchronous** (vim's `ClipboardPaste` relies on read-then-paste with the selection live), as a plain function module — no port trait.
4. Out of scope: carving `Editor`/`EditorEngine`, `BackgroundJobs`, `LineInput`, the find-bar split, the autocomplete move, and the `click_to_logical_u16` bug.

## Global Constraints

- **No user-visible change.** Baselines to capture at the start of Task 1 and re-check after every task: `cargo test -p kimun-notes --lib` (expected 2480 passed, 9 ignored), `cargo nextest run --workspace --no-fail-fast` (expected 3789 passed, 22 skipped — record the real number first), 51 insta snapshots and 4 overlay-cell tests untouched. Run snapshot-touching tests with `INSTA_UPDATE=no`; `find tui -name '*.snap.new'` must print nothing. Test-name list identical before/after except additions you list (capture command below).
- `tui/src/logic/` must not name `ratatui`, `crossterm`, `egui`, `eframe`, nor import `crate::components`, `crate::app::`, `crate::app_screen` (`bash .github/scripts/check-logic-layer.sh`). `arboard` is allowed there.
- No re-export shims: repoint importers. Plain `mv`; **no git write commands** (the user commits himself). IDE diagnostics go stale after moves; `cargo` is authoritative.
- After **each** task also run: `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace` (moved docs with intra-doc links into components become plain code spans), `cargo check --profile bench --workspace --all-targets`, `cargo clippy -p kimun-notes --all-targets -- -D warnings`, `python3 .github/scripts/check-host-fs.py`, `rustfmt --edition 2024` on touched files, `cargo fmt --all -- --check`.
- Moves are verbatim (docs, bodies) except the edits a task lists. Never hardcode `.md` or `/`. The editor performs no filesystem operation and none is added.
- Test-name capture used by every task:
  ```bash
  cargo test -p kimun-notes --lib -- --list 2>/dev/null | grep ': test' | sed 's/: test//' | sed 's/.*:://' | sort > "$OUT"
  ```
- Cold lint before the gates in Task 6: `find core server tui gui -name '*.rs' -print0 | xargs -0 touch`.

## Review Focus

1. **Unmapped keys.** A key with no `KeyInput` (`Null`, media keys, bare modifiers, META/HYPER chords) must behave exactly as today at *every* stage: the autocomplete popup and the find bar still see the raw key (the bar consumes everything while open); vim skips it; nvim sees the raw key; on the direct path it ends the typing run, runs `sync_insert_session`, and is `Consumed` with no edit. Pinned by a new test (Task 2).
2. **Modifier exactness on the direct path.** Clipboard chords need *exactly* Ctrl; undo/redo accept Ctrl or Ctrl+Shift (`z` only without Shift; `y` or `Z`); Tab indents unless Ctrl or Alt is held (Shift dedents; BackTab always dedents); Enter needs no modifiers; auto-surround ignores Shift but not Ctrl/Alt/Super. Each gets a table-driven test (Task 2).
3. **Mouse coordinates.** `covers()` still gates by absolute screen position before conversion; the converted position is relative to the text area; `Down/Drag/Up(any button)`, wheel up/down, and "everything else is somebody else's" (`Moved`, horizontal scroll) keep their behaviour; right-click with a selection copies, without one requests the context menu (Task 1, Task 4).
4. **Clipboard handle lifetime.** The process-wide `arboard::Clipboard` must survive across calls (X11 ownership) and drop only on connection errors, exactly as before (Task 3 moves the static verbatim).
5. **Redraw still wakes the loop.** Background parse/layout completion and the autocomplete query task still post a redraw; no editor needs an `AppTx` for that any more (Task 5).
6. **Logic stays terminal-free** (guard + greps in each task).

---

### Task 1: `PointerInput`, and `handle_mouse` on it

**Files:**
- Modify: `tui/src/logic/input.rs`, `tui/src/keys/crossterm_input.rs`, `tui/src/components/text_editor/mod.rs`

**Interfaces:**
- Produces (in `logic::input`):
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
  pub enum Button { Left, Right, Middle }
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
  pub enum PointerKind { Down(Button), Drag(Button), Up(Button), ScrollUp, ScrollDown, Moved }
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
  pub struct PointerInput {
      pub kind: PointerKind,
      /// Cell column / row relative to the top-left of the area the widget draws in.
      pub col: u16,
      pub row: u16,
      pub mods: Mods,
  }
  ```
- Produces (in `keys::crossterm_input`): `pub fn pointer_input(event: &MouseEvent, origin: (u16, u16)) -> Option<PointerInput>` — `origin` is `(x, y)` of the area; `col`/`row` are `event.column/row` minus origin, **saturating**; `None` for `ScrollLeft`/`ScrollRight`. `Mods` as in `key_input` (including its META/HYPER rule: an event carrying META or HYPER returns `None`, as `key_input` does).
- Changes: `TextEditorComponent::handle_mouse(&mut self, pointer: &PointerInput, tx: &AppTx) -> EventState`. The `covers(column,row)` gate stays in `handle_input`, which converts only after it.

- [ ] **Step 1: Capture baselines** (`OUT=.superpowers/m0c2a-t1-before.txt`, lib and nextest counts, `INSTA_UPDATE=no cargo test -p kimun-notes --tests 2>&1 | grep '^test result' > .superpowers/m0c2a-int-before.txt`).
- [ ] **Step 2: Failing adapter tests** in `keys/crossterm_input.rs`:
  ```rust
  #[test] fn pointer_position_is_relative_to_the_origin() { /* Down(Left) at (12,7), origin (10,5) => col 2, row 2 */ }
  #[test] fn pointer_position_saturates_instead_of_underflowing() { /* event (3,3), origin (10,5) => col 0,row 0 */ }
  #[test] fn pointer_kinds_map_one_to_one() { /* Down/Up/Drag(Left|Right|Middle), ScrollUp/Down, Moved */ }
  #[test] fn horizontal_scroll_has_no_pointer_input() { /* ScrollLeft, ScrollRight => None */ }
  #[test] fn pointer_chord_with_meta_or_hyper_is_none() { /* KeyModifiers::META on a Down(Left) => None */ }
  #[test] fn pointer_carries_ctrl_alt_shift_super() { /* modifiers copied into Mods */ }
  ```
  Run `cargo test -p kimun-notes --lib pointer_` → FAIL (types missing).
- [ ] **Step 3: Add the types and the adapter** (`Button`/`PointerKind`/`PointerInput` in `logic/input.rs` above; `pointer_input` in `keys/crossterm_input.rs`, same file/idioms as `key_input`). Tests pass.
- [ ] **Step 4: Convert `handle_mouse`.** In `handle_input`'s `InputEvent::Mouse(mouse)` arm: the popup stage still takes the raw `mouse`; then `let pointer = if self.covers(mouse.column, mouse.row) { pointer_input(mouse, (self.rect.x, self.rect.y)) } else { None };` — when the event is outside `covers`, behave exactly like today's `handle_mouse` (`NotConsumed`; the post-processing that follows today's call — autocomplete sync/refresh diff, the Left-down `sync_mouse_selection(false)`, `sync_highlight` — must run in the same cases it runs today: read the arm and keep the order; outside-`covers` events still run it). When `pointer_input` returns `None` for an inside event (horizontal scroll, META/HYPER mouse), reproduce today's `_ => {}` path: `interrupt_typing()`, right-click rules do not apply, nvim returns `NotConsumed`, textarea falls to the final `match`'s ignore arm and returns `Consumed` — write that as a small `ignored_pointer` branch and **pin it with a test**. `handle_mouse` body: replace `mouse.kind`/`MouseEventKind::*` by `pointer.kind`/`PointerKind::*`, and `(mouse.row - r.y) as usize, (mouse.column - r.x) as usize` by `pointer.row as usize, pointer.col as usize`; `Drag(_)`, `Up(_)`, `Down(_)` keep matching any button; right-click is `PointerKind::Down(Button::Right)`. `self.rect` is no longer read inside `handle_mouse`.
- [ ] **Step 5: Verify** — capture names (`NAMES_SAME` plus the six new adapter tests and the `ignored_pointer` test); `cargo test -p kimun-notes --lib` (2480 + new); integration `N passed` equals the pre-change capture; no `.snap.new`; guard; doc; bench check; clippy; fmt. The 10 existing mouse tests in `text_editor/mod.rs` and `test_support::mouse_down_at` drive `handle_input` with crossterm events and must pass unchanged.

---

### Task 2: `KeyInput` through the direct-edit path

**Files:**
- Modify: `tui/src/components/text_editor/mod.rs`

**Interfaces:**
- Consumes (M0a): `crate::logic::input::{Key, KeyInput, Mods}`, `crate::keys::crossterm_input::key_input`.
- Changes: `fn handle_textarea_key(&mut self, key: KeyInput, tx: &AppTx) -> EventState`; new private `fn ignore_unmapped_key(&mut self) -> EventState`.

- [ ] **Step 1: Failing tests first.**
  ```rust
  #[test] fn a_key_with_no_key_input_ends_the_typing_run_and_is_consumed() {
      // type "ab" (one open typing run), send KeyEvent::new(KeyCode::Null, NONE) via handle_input,
      // then type "c": undo once must remove ONLY "c" (the Null key ended the run). Result == Consumed, text "abc" intact.
  }
  #[test] fn meta_chord_on_the_direct_path_does_nothing() { /* Meta+Tab, Meta+x: Consumed, text unchanged, no indent */ }
  #[test] fn clipboard_chords_need_exactly_ctrl() { /* Ctrl+Alt+c / Ctrl+Shift+c do NOT copy: no Flash on rx; Ctrl+c does */ }
  #[test] fn undo_redo_modifier_matrix() { /* Ctrl+z undoes; Ctrl+Shift+z (Char 'Z') redoes; Ctrl+y redoes; plain z types; Alt+z does nothing special */ }
  #[test] fn tab_matrix() { /* Tab indents; Shift+Tab (BackTab) dedents; Ctrl+Tab and Alt+Tab do not indent; Shift+Tab-as-Tab+SHIFT dedents */ }
  #[test] fn enter_needs_no_modifiers_for_smart_enter() { /* list line + Enter continues the list; Shift+Enter does not (ADR/memory: Shift+Enter = plain newline) */ }
  #[test] fn auto_surround_ignores_shift_but_not_ctrl_alt() { /* selection + '(' wraps; Ctrl+'(' / Alt+'(' do not */ }
  ```
  Write them against `handle_input` with crossterm events (the public path), using the existing `make_editor`/`press`/`key` helpers. They must PASS on the *current* code first (they pin today's behaviour): run `cargo test -p kimun-notes --lib -- a_key_with_no_key_input meta_chord_on clipboard_chords_need undo_redo_modifier tab_matrix enter_needs auto_surround_ignores` and record green **before** changing production code. If any is red on current code, fix the *test* (it mis-described today's behaviour) and say what you learned.
- [ ] **Step 2: Convert once at the top of the key arm.** In `handle_input`'s `InputEvent::Key(key)` arm add `let input = crate::keys::crossterm_input::key_input(key);` and leave the popup, find-bar, vim (already `key_input`-based) and nvim stages exactly as they are. Replace the final `self.handle_textarea_key(key, tx)` call with
  ```rust
  let result = match input {
      Some(i) => self.handle_textarea_key(i, tx),
      None => self.ignore_unmapped_key(),
  };
  ```
  `ignore_unmapped_key` reproduces what today's function does for a key matching no stage: `if let Some((_, run)) = self.backend.as_textarea_parts_mut() { run.end() }`, then `self.sync_insert_session()`, then `EventState::Consumed`. **Read the current `handle_textarea_key` top to bottom** to confirm that is the full effect for such a key; if there is anything else (e.g. view/autocomplete bookkeeping), include it and say so.
- [ ] **Step 3: Rewrite `handle_textarea_key` on `KeyInput`.** Table (old → new):

  | stage | old condition | new condition |
  |---|---|---|
  | typing stroke | `key_input(key).and_then(plain_keys::operation)…` | `plain_keys::operation(key)…` |
  | clipboard chords | `key.modifiers == KeyModifiers::CONTROL` + `Char('c'/'v'/'x')` | `key.mods == Mods::CTRL` + `Key::Char('c'/'v'/'x')` |
  | undo/redo | `key.modifiers & !SHIFT == CONTROL`; `Char('z') if !SHIFT` → undo; `Char('y') \| Char('Z')` → redo | `Mods { shift: false, ..key.mods } == Mods::CTRL`; `Key::Char('z') if !key.mods.shift` → undo; `Key::Char('y') \| Key::Char('Z')` → redo |
  | Tab | `(m, Tab) if !m.contains(CONTROL) && !m.contains(ALT)` → `indent_lines(m.contains(SHIFT))` | `Key::Tab if !key.mods.ctrl && !key.mods.alt` → `indent_lines(key.mods.shift)` |
  | BackTab | `(_, BackTab)` → `indent_lines(true)` | `Key::BackTab` → `indent_lines(true)` |
  | smart Enter | `Enter && modifiers.is_empty() && smart_enter()` | `key.key == Key::Enter && key.mods == Mods::NONE && self.smart_enter()` |
  | auto-surround | `Char(c) && (modifiers & !SHIFT).is_empty() && surround_pair(c) && wrap_selection(..)` | `Key::Char(c) = key.key && Mods { shift: false, ..key.mods } == Mods::NONE && …` |
  | plain-keys tail | `key_input(key)` → `operation` | `plain_keys::operation(key)` directly |

  Everything else in the function body (undo-group bookkeeping, `apply_edit_outcome`, `view.move_cursor_visually`, `sync_insert_session`, the ↑/↓ run goal logic, the final `Consumed`) is unchanged. `handle_textarea_key` loses its `KeyEvent`, `KeyCode`, `KeyModifiers` mentions; `copy_selection_to_clipboard`, `paste_from_clipboard` etc. are unchanged.
- [ ] **Step 4: Fix the direct callers.** The 4 unit tests that call `handle_textarea_key` directly: add a tiny test helper `fn ki(code: KeyCode, mods: KeyModifiers) -> KeyInput { key_input(&KeyEvent::new(code, mods)).expect("mapped key") }` and use it.
- [ ] **Step 5: Verify** — the Step 1 tests green again, name list = before + the seven new tests (no removals), `cargo test -p kimun-notes --lib` (2480 + Task 1's + 7), integration counts unchanged, no `.snap.new`, then the per-task gates. `grep -n 'KeyCode\|KeyModifiers\|KeyEvent' tui/src/components/text_editor/mod.rs | grep -v 'mod tests' ` — list what remains in *production* code (should be only the popup/find-bar/nvim stage code and the `ki`-free conversion at the top of the key arm); put it in the report.

---

### Task 3: `logic::clipboard`

**Files:**
- Create: `tui/src/logic/clipboard.rs`
- Modify: `tui/src/logic/mod.rs`, `tui/src/components/mod.rs`, `tui/src/components/text_editor/mod.rs`, `tui/src/app_screen/editor.rs`, `tui/src/components/ask_sources.rs`, `tui/src/components/ask_thread.rs`

**Interfaces:**
- Produces: `crate::logic::clipboard::{with_clipboard, yank}` with unchanged signatures: `pub fn with_clipboard<T>(f: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>) -> Result<T, arboard::Error>` and `pub fn yank(text: String, done_msg: impl Into<String>, tx: &AppTx)` (`AppTx` from `logic::message`). `yank_row` **stays** in `components/mod.rs` (it needs `search_list::YankTarget`) and calls `logic::clipboard::yank`.

- [ ] **Step 1: Baseline names** (`OUT=.superpowers/m0c2a-t3-before.txt`).
- [ ] **Step 2: Move verbatim** the `CLIPBOARD` static, `with_clipboard` (currently `pub(crate)`, becomes `pub`), and `yank` — with their full doc comments — from `components/mod.rs` to `logic/clipboard.rs`; add `pub mod clipboard;` to `logic/mod.rs`. Intra-doc links in the moved docs that point into `components` (the `KeyReaction::Yank` link belongs to `yank_row`, which stays) become plain code spans.
- [ ] **Step 3: Repoint** every user (no shim): `crate::components::yank(` → `crate::logic::clipboard::yank(`; `crate::components::with_clipboard(` → `crate::logic::clipboard::with_clipboard(` — in `text_editor/mod.rs` (lines using `copy_selection_to_clipboard`, `paste_from_clipboard`, `take_clipboard_image`, the vim `ClipboardCopy/Cut` arms), `app_screen/editor.rs` (wikilink / note path copy), `ask_sources.rs`, `ask_thread.rs`, and `yank_row` itself. Doc comments that link to ``[`crate::components::yank`]`` are updated or turned into code spans (the docs gate decides). `grep -rn 'components::yank\b\|components::with_clipboard' tui --include=*.rs` must print nothing afterwards (`yank_row` is a different name and stays).
- [ ] **Step 4: Verify** — names identical; lib total unchanged; the clipboard-touching editor tests (they tolerate a headless machine and assert a Flash arrives either way) pass; `grep -n 'ratatui\|crossterm\|Theme' tui/src/logic/clipboard.rs` empty; per-task gates.

---

### Task 4: `EditorRequest` replaces `pub wants_context_menu`

**Files:**
- Create: `tui/src/logic/editor/request.rs`
- Modify: `tui/src/logic/editor/mod.rs`, `tui/src/components/text_editor/mod.rs`, `tui/src/app_screen/editor.rs`

**Interfaces:**
- Produces:
  ```rust
  // logic::editor::request
  /// Something the editor wants its host to do, because the editor does not own the
  /// surface that does it (a menu, the find bar). Drained with `take_requests`.
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum EditorRequest { ContextMenu }
  ```
  `TextEditorComponent::take_requests(&mut self) -> Vec<EditorRequest>` (drains a private `requests: Vec<EditorRequest>`); the `pub wants_context_menu: bool` field is deleted.

- [ ] **Step 1: Failing test** in `text_editor/mod.rs` tests: `right_click_without_a_selection_requests_the_context_menu` — right-down inside the editor with no selection: `take_requests()` returns `[ContextMenu]` once, a second call returns `[]`; with a selection nothing is requested (the selection is copied instead). Convert the existing tests that read `wants_context_menu` (about 3) to the new API **keeping their names**. RED first (`take_requests` missing), then implement.
- [ ] **Step 2: Implement.** In `handle_mouse`: `self.wants_context_menu = true;` → `self.requests.push(EditorRequest::ContextMenu);`. In `app_screen/editor.rs` (around lines 967–969, find by `wants_context_menu`): `if editor.wants_context_menu { editor.wants_context_menu = false; … }` → `if editor.take_requests().contains(&EditorRequest::ContextMenu) { … }` (read the original to keep the exact surrounding behaviour and ordering).
- [ ] **Step 3: Verify** — names = before + the one new test; `grep -rn wants_context_menu tui --include=*.rs` prints nothing; the per-task gates; `app_loop_test` and the editor-screen tests green.

---

### Task 5: `Notifier` replaces the lazily bound `redraw_tx`

**Files:**
- Modify: `tui/src/logic/message.rs`, `tui/src/components/text_editor/mod.rs`, `tui/src/components/autocomplete/*` (type alias only), `tui/src/app_screen/editor.rs`

**Interfaces:**
- Produces: `pub type Notifier = std::sync::Arc<dyn Fn() + Send + Sync + 'static>;` in `logic::message` next to `redraw_callback`, whose return type becomes `Notifier`. `autocomplete::RedrawCallback` becomes `pub type RedrawCallback = crate::logic::message::Notifier;` (same type, no behaviour change). `TextEditorComponent::set_notifier(&mut self, notifier: Notifier)` replaces `set_redraw_tx(&AppTx)`, `bind_autocomplete_redraw(&AppTx)`, the `redraw_tx: Option<AppTx>` field and the `autocomplete_redraw_bound: bool` flag; the field becomes `notifier: Option<Notifier>`.

- [ ] **Step 1: Failing test first.** `a_finished_background_parse_wakes_the_host`: build a large-buffer editor whose update takes the placeholder-parse path (see how the existing tests force `take_pending_full_parse`; reuse that fixture), call `set_notifier` with a closure that increments an `AtomicUsize`, render once on a `TestBackend` (this spawns the background parse), await its completion (poll `render`/yield on the tokio test runtime until the counter is non-zero or a short timeout), assert the counter ≥ 1. Do the same for the layout job if a fixture exists. RED against the current API (no `set_notifier`).
- [ ] **Step 2: Implement.** `render`'s two spawn sites (`full_parse_task`, `layout_task`) call the stored notifier instead of `redraw_tx.send(AppMessage::Redraw)`. `set_notifier` stores it and binds the autocomplete controller's redraw callback exactly where `bind_autocomplete_redraw` did (same laziness semantics: if the controller does not exist yet, bind when `set_vault` creates it — read `set_vault` / `ensure_autocomplete_for_textarea` and keep their behaviour). Because the component is still driven by `handle_input(event, tx)` and tests never call `set_notifier`, `handle_input` keeps one line at the top: `if self.notifier.is_none() { self.set_notifier(crate::logic::message::redraw_callback(tx.clone())); }` — a TUI-only convenience that preserves today's lazy binding; mark it with a comment saying so (it disappears with the `Editor` carve). In `app_screen/editor.rs` (find `set_redraw_tx`): `editor.set_notifier(redraw_callback(tx.clone()))`.
- [ ] **Step 3: Verify** — names = before + the new test(s); `grep -rn 'set_redraw_tx\|bind_autocomplete_redraw\|autocomplete_redraw_bound\|redraw_tx' tui --include=*.rs` prints nothing; autocomplete tests (`clicking_an_autocomplete_suggestion_inserts_it` etc.) green; per-task gates.

---

### Task 6: Record the vocabulary and run every gate

**Files:**
- Modify: `CONTEXT.md`, `design/adr/0049-the-gui-is-a-sibling-frontend-over-shared-modules.md`

- [ ] **Step 1: CONTEXT.md** — in `### GUI`, after **Editor frame**:
  ```md
  **Pointer input**:
  A mouse or touch gesture in terminal-free form: a kind (down, drag or up of a button; wheel up or down; move), a cell position relative to the area the widget draws in, and modifiers. The pointer counterpart of **Key input**; a **Renderer** converts its own events into it.
  _Avoid_: mouse event (crossterm's type), click (names only one kind).

  **Editor request**:
  Something the editor asks its host to do because the editor does not own the surface that does it — open the note's context menu, and later open the find bar. Queued by the editor and drained by the host; never a flag the host has to poll and clear.
  _Avoid_: callback, intent (collides with the screen-level editor intents).
  ```
  Check the repo for an existing "intent" entry before using that `_Avoid_`; if CONTEXT.md has none, drop the `_Avoid_` clause for `intent`.
- [ ] **Step 2: ADR-0049** — under Decision §4 add one sentence: pointer input is a neutral `PointerInput` in cell coordinates relative to the widget area; the direct-edit path takes `KeyInput`; the editor reports things it does not own as `EditorRequest`s; the OS clipboard is a terminal-free synchronous module. Under Consequences add: the find bar and the autocomplete controller remain TUI-owned layers around the logic editor until M4 and the autocomplete milestone (the editor emits requests for vim's find actions); unmapped keys (including META/HYPER chords) are ignored on the direct path, consistent with M0a; M0c-2b (carving `Editor`/`EditorEngine`) is next.
- [ ] **Step 3: Gates** — cold-lint `touch`, then in order: `cargo fmt --all -- --check`; `bash .github/scripts/check-logic-layer.sh`; the ropetext/server_client boundary grep from `.github/workflows/check.yml`; `python3 .github/scripts/check-host-fs.py`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo check --profile bench --workspace --all-targets`; `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`; `INSTA_UPDATE=no cargo nextest run --workspace --no-fail-fast`; `find . -name '*.snap.new' -not -path './target/*'`; `cargo fmt --all -- --check` last. Expected: all exit 0; nextest = the Task 1 baseline + net-new tests (6 adapter + 1 ignored_pointer + 7 key + 1 request + ≥1 notifier). Delete `.superpowers/m0c2a-*` scratch files.

---

## What M0c-2b will do (not in this plan; its own plan, written after 2a lands)

Carve `logic::editor::Editor` (textarea plain|vim only) out of `TextEditorComponent`, with `EditorEngine { Logic(Editor), Nvim(NvimSession) }` in the TUI per ADR-0009; move `TextareaBackend`/`InputInterpreter`, `revs`, `note`, `drag_origin`, `selection`, `last_insert_session`, `search_needles`, `EditorDisplay` ownership (the nvim arm owns its own `EditorDisplay`; the painter reaches the active one through the engine), a `BackgroundJobs` (full-parse and layout tasks + `Notifier`) and `prepare_frame`; vim's find actions arrive as `EditorRequest::{OpenSearch, SearchNext, SearchPrev}` for the TUI-owned find bar; `~60–90` tests change mechanically through a `#[cfg(test)]` accessor set. Open design questions to settle before writing it: where `revs`/`note`/needles live for the nvim arm; whether `Editor` returns `EventState`-like results or a neutral `KeyResult`; and how the autocomplete layer reads cursor/line data from `Editor` after each edit.

## Self-review

- **Spec coverage:** inventory §8 steps 1–2 (neutral input; clipboard, host requests, notifier) → Tasks 1–5; decision 1 of the M0c split (find bar and autocomplete deferred) → plan Decision 1 and the Task 6 ADR text; the inventory's step 6 and the Editor carve → explicitly M0c-2b.
- **Placeholders:** test bodies in Tasks 1, 2, 4, 5 are given as one-line intents with the exact observable assertion; the fixtures they need already exist in `text_editor/mod.rs` tests (`make_editor`, `press`, `key`, `dummy_tx`, the large-buffer placeholder-parse tests) and the implementer is told to reuse them. The "preserve today's behaviour" rule is made testable by writing the pinning tests **before** touching production code in Task 2.
- **Type consistency:** `PointerInput`/`PointerKind`/`Button`, `pointer_input(event, origin)`, `EditorRequest`/`take_requests`, `Notifier`/`set_notifier`, `logic::clipboard::{with_clipboard, yank}` are named identically wherever they recur; `handle_textarea_key(KeyInput, &AppTx)` and `handle_mouse(&PointerInput, &AppTx)` signatures match between tasks.
- **Review Focus coverage:** 1 → Task 2 Step 1 test 1 + Task 1 `ignored_pointer`; 2 → Task 2 tests 3–7; 3 → Task 1 Step 4 and Task 4; 4 → Task 3 (verbatim move); 5 → Task 5 Step 1; 6 → guard in every task.
