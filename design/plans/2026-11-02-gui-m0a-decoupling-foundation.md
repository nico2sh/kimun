# GUI M0a — Decoupling Foundation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Create the enforced **Logic layer** tree, give the editing input engines a terminal-neutral key type, move every already-terminal-free editor module under that tree, and open an empty themed egui window from a new `gui` crate.

**Architecture:** `tui/src/logic/` is a module tree of `kimun-notes` that may never name `ratatui`, `crossterm` or `egui` (CI grep, same mechanism as ADR-0042). The vim engine and plain key table take `logic::input::KeyInput` (a *text-carrying* key: `Key::Char('$')`, not a physical `KeyStrike`); the TUI converts crossterm→`KeyInput` at its edge. `gui` is a `publish = false` workspace member depending on `kimun-notes` by path.

**Tech Stack:** Rust 2024, ratatui/crossterm (TUI, untouched), eframe/egui (GUI), `egui_kittest` (later milestones).

**Spec:** `design/adr/0049-the-gui-is-a-sibling-frontend-over-shared-modules.md` (and `CONTEXT.md` § GUI).

## Scope of this plan (and what is deliberately not here)

ADR-0049 §9 put the whole decoupling foundation in "M0". Sizing it showed three separable pieces:

| Plan | Contents | Status |
|---|---|---|
| **M0a (this plan)** | Guard + `KeyInput` + vim/plain_keys + ratatui-free module moves + `markdown` pure/style split + `gui` skeleton | specified below |
| **M0b** | `AppEvent` → `AppMessage` split (601 `AppEvent::` sites in 56 files; payload types such as `DrawerView`, `HeadingTarget`, `SortTarget` must move to `logic` first) | own plan, written after a payload-type inventory |
| **M0c** | Editor component/view split: `TextEditorComponent` (mod.rs, ~2300 production lines) into a logic `Editor` + TUI renderer, `view.rs` (4121 lines) into row-run production vs ratatui painting, `find_bar.rs` state vs paint, semantic `Role` runs replacing `Span<Style>` in `markdown/spanner.rs` | own plan, written after a read-only inventory of those files |

M1 (plain editor in the GUI) needs M0a + M0b + M0c. Nothing in M0a changes visible TUI behaviour; the TUI test suite is the guard for every task.

## Global Constraints

- All filesystem mutation and path manipulation stays in `core`; the GUI/TUI call `kimun_core` (CLAUDE.md). Nothing in this plan adds a filesystem operation.
- Never hardcode `.md` or `/`; use existing core path functions (CLAUDE.md).
- `logic/` must contain no occurrence of `ratatui`, `crossterm` or `egui` outside comment lines.
- Workspace crates that published `kimun-notes` depends on must be published (ADR-0042). `gui` is **not** depended on by anything and is `publish = false`.
- Verify after **each** task, not per batch, and report per task what was run (user preference). The user commits himself: **no commit steps** — report green and stop.
- Cold-lint rule: before the final gate run, `find core server tui gui -name '*.rs' -exec touch {} +` (clippy/rustdoc cache lies otherwise).
- Full gate set (run at the end, in this order, fmt last again after any fix):
  ```bash
  cargo fmt --all -- --check
  bash .github/scripts/check-logic-layer.sh
  grep -rn --include='*.rs' -E '\bcrate::' tui/src/ropetext tui/src/server_client | grep -vE '^[^:]+:[0-9]+: *//' | grep -vE '\bcrate::(ropetext|server_client)::'
  python3 .github/scripts/check-host-fs.py
  cargo clippy --workspace --all-targets -- -D warnings
  cargo check --profile bench --workspace --all-targets
  RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
  cargo nextest run --workspace --no-fail-fast   # or: cargo test --workspace
  ```
- `cargo test -p kimun-notes --lib` is the complete unit suite (the bin has no tests).

## Review Focus

1. **Shifted symbols and non-ASCII typing in vim** (`$`, `:`, `é`, `理`): the old `key_event_to_combo` returned `None` for these; the new adapter must preserve them. Pinned in Task 2.
2. **`BackTab`**: crossterm reports Shift+Tab as `BackTab`; plain keys and vim must keep treating it as before. Pinned in Task 2.
3. **Control characters delivered as raw bytes** (terminals that send `\x11` for Ctrl-Q): behaviour must be unchanged for vim/plain; the adapter does *not* normalise (vim/plain never did). Pinned in Task 2.
4. **The grep guard must fail when it should**: a `use ratatui` injected into `logic/` turns the check red. Pinned in Task 1.
5. **ANSI/`Reset` theme colours in the GUI**: `Reset` must not render as transparent black on a dark theme. Pinned in Task 7.

---

### Task 1: The Logic layer tree and its CI guard

**Files:**
- Create: `tui/src/logic/mod.rs`
- Create: `.github/scripts/check-logic-layer.sh`
- Modify: `tui/src/lib.rs` (add `pub mod logic;`)
- Modify: `.github/workflows/check.yml` (new step after "Module boundary")

**Interfaces:**
- Produces: module path `crate::logic`; script exits 1 and prints offending lines when `logic/` names `ratatui`, `crossterm` or `egui` outside comments.

- [ ] **Step 1: Write the guard script**

```bash
#!/usr/bin/env bash
# The Logic layer (CONTEXT.md § GUI) must not name a UI crate. Comment lines are
# dropped first: module docs state the rule, and stating it means writing the
# crate names. Only real code is checked.
set -euo pipefail
cd "$(dirname "$0")/../.."
leaks=$(grep -rn --include='*.rs' -E '\b(ratatui|crossterm|egui|eframe)\b' tui/src/logic \
          | grep -vE '^[^:]+:[0-9]+: *//' || true)
if [ -n "$leaks" ]; then
  echo "::error::tui/src/logic must not name a UI crate:"
  echo "$leaks"
  exit 1
fi
```

- [ ] **Step 2: Create the empty module**

`tui/src/logic/mod.rs`:
```rust
//! The **Logic layer**: feature state, rules and intents with no UI crate in
//! sight. `.github/scripts/check-logic-layer.sh` fails CI if anything under this
//! tree names `ratatui`, `crossterm`, `egui` or `eframe`. See ADR-0049.

pub mod input;
```
(`input` is created in Task 2; until then create an empty `tui/src/logic/input.rs` containing only a `//!` doc line so this compiles.)

- [ ] **Step 3: Register the module**

In `tui/src/lib.rs` add `pub mod logic;` next to the other `pub mod` lines.

- [ ] **Step 4: Prove the guard can fail**

Run:
```bash
chmod +x .github/scripts/check-logic-layer.sh
bash .github/scripts/check-logic-layer.sh && echo GREEN
echo 'use ratatui::style::Style;' >> tui/src/logic/input.rs
bash .github/scripts/check-logic-layer.sh; echo "exit=$?"
```
Expected: first run prints `GREEN`; second prints the offending line and `exit=1`.

- [ ] **Step 5: Remove the injected line and wire CI**

Delete the `use ratatui…` line from `input.rs`. Add to `.github/workflows/check.yml` directly after the "Module boundary" step:
```yaml
      # The Logic layer (ADR-0049) is the code both frontends share. What keeps
      # it shareable is that it never names a UI crate; the compiler cannot say
      # so inside one crate, so this step does.
      - name: Logic layer names no UI crate
        if: matrix.lint
        run: bash .github/scripts/check-logic-layer.sh
```

- [ ] **Step 6: Verify**

Run: `bash .github/scripts/check-logic-layer.sh && cargo check -p kimun-notes`
Expected: exits 0, build succeeds.

---

### Task 2: `KeyInput` and the crossterm adapter

**Files:**
- Create: `tui/src/logic/input.rs`
- Create: `tui/src/keys/crossterm_input.rs`
- Modify: `tui/src/keys/mod.rs` (add `pub mod crossterm_input;`)

**Interfaces:**
- Produces (in `crate::logic::input`):
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
  pub enum Key {
      Char(char), Enter, Esc, Tab, BackTab, Backspace, Delete, Insert,
      Left, Right, Up, Down, Home, End, PageUp, PageDown, F(u8),
  }
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
  pub struct Mods { pub ctrl: bool, pub alt: bool, pub shift: bool, pub sup: bool }
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
  pub struct KeyInput { pub key: Key, pub mods: Mods }
  impl Mods {
      pub const NONE: Mods; pub const CTRL: Mods; pub const ALT: Mods;
      pub const SHIFT: Mods; pub const SUPER: Mods;
  }
  impl KeyInput {
      pub const fn new(key: Key, mods: Mods) -> Self;
      pub const fn plain(key: Key) -> Self;      // no modifiers
      pub const fn ctrl(c: char) -> Self;        // Ctrl + Char(c)
  }
  ```
- Produces (in `crate::keys::crossterm_input`): `pub fn key_input(event: &ratatui::crossterm::event::KeyEvent) -> Option<KeyInput>`; `None` for key codes with no `Key` (media keys, `Null`, `CapsLock`, bare modifier presses).
- Consumes: nothing from earlier tasks except the module from Task 1.

- [ ] **Step 1: Write the failing adapter tests**

`tui/src/keys/crossterm_input.rs`:
```rust
//! The crossterm edge of the terminal-neutral [`KeyInput`].
//!
//! Distinct from [`super::key_event_to_combo`]: a `KeyCombo` names the physical
//! key (and lowercases it, and has no entry for `$`, `:` or `é`), which is right
//! for shortcut lookup and wrong for editing, where the typed character *is* the
//! input. This adapter keeps it.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::logic::input::{Key, KeyInput, Mods};

pub fn key_input(event: &KeyEvent) -> Option<KeyInput> {
    let key = match event.code {
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => Key::BackTab,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::Insert => Key::Insert,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::F(n) => Key::F(n),
        _ => return None,
    };
    let m = event.modifiers;
    Some(KeyInput::new(
        key,
        Mods {
            ctrl: m.contains(KeyModifiers::CONTROL),
            alt: m.contains(KeyModifiers::ALT),
            shift: m.contains(KeyModifiers::SHIFT),
            sup: m.contains(KeyModifiers::SUPER),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    #[test]
    fn shifted_symbols_keep_their_character() {
        assert_eq!(
            key_input(&ev(KeyCode::Char('$'), KeyModifiers::SHIFT)),
            Some(KeyInput::new(Key::Char('$'), Mods { shift: true, ..Mods::NONE }))
        );
        assert_eq!(
            key_input(&ev(KeyCode::Char(':'), KeyModifiers::NONE)),
            Some(KeyInput::plain(Key::Char(':')))
        );
    }

    #[test]
    fn non_ascii_characters_survive() {
        for c in ['é', '理', 'ß'] {
            assert_eq!(
                key_input(&ev(KeyCode::Char(c), KeyModifiers::NONE)),
                Some(KeyInput::plain(Key::Char(c)))
            );
        }
    }

    #[test]
    fn back_tab_stays_back_tab() {
        assert_eq!(
            key_input(&ev(KeyCode::BackTab, KeyModifiers::SHIFT)),
            Some(KeyInput::new(Key::BackTab, Mods { shift: true, ..Mods::NONE }))
        );
    }

    #[test]
    fn raw_control_bytes_are_not_normalised() {
        // `key_event_to_combo` rewrites '\x11' to Ctrl-Q for shortcut lookup. The
        // editing engines never saw that rewrite and must not start now.
        assert_eq!(
            key_input(&ev(KeyCode::Char('\x11'), KeyModifiers::NONE)),
            Some(KeyInput::plain(Key::Char('\x11')))
        );
    }

    #[test]
    fn ctrl_letter_carries_the_modifier() {
        assert_eq!(
            key_input(&ev(KeyCode::Char('r'), KeyModifiers::CONTROL)),
            Some(KeyInput::ctrl('r'))
        );
    }

    #[test]
    fn keys_without_an_editing_meaning_are_none() {
        assert_eq!(key_input(&ev(KeyCode::Null, KeyModifiers::NONE)), None);
        assert_eq!(key_input(&ev(KeyCode::CapsLock, KeyModifiers::NONE)), None);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p kimun-notes --lib keys::crossterm_input`
Expected: FAIL to compile — `KeyInput`, `Key`, `Mods` not defined.

- [ ] **Step 3: Implement the types**

`tui/src/logic/input.rs` (replace the placeholder):
```rust
//! Terminal-neutral key input for the editing engines.
//!
//! A key here is what the user *typed* — `Key::Char('$')`, `Key::Char('é')` —
//! not which physical key produced it. That is the difference from
//! [`crate::keys::key_combo::KeyCombo`], which names keys for shortcut lookup and
//! cannot represent most punctuation or any non-ASCII text.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Insert,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub sup: bool,
}

impl Mods {
    pub const NONE: Mods = Mods { ctrl: false, alt: false, shift: false, sup: false };
    pub const CTRL: Mods = Mods { ctrl: true, ..Mods::NONE };
    pub const ALT: Mods = Mods { alt: true, ..Mods::NONE };
    pub const SHIFT: Mods = Mods { shift: true, ..Mods::NONE };
    pub const SUPER: Mods = Mods { sup: true, ..Mods::NONE };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyInput {
    pub key: Key,
    pub mods: Mods,
}

impl KeyInput {
    pub const fn new(key: Key, mods: Mods) -> Self {
        Self { key, mods }
    }
    pub const fn plain(key: Key) -> Self {
        Self::new(key, Mods::NONE)
    }
    pub const fn ctrl(c: char) -> Self {
        Self::new(Key::Char(c), Mods::CTRL)
    }
}
```
Add `pub mod crossterm_input;` to `tui/src/keys/mod.rs`.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p kimun-notes --lib keys::crossterm_input && bash .github/scripts/check-logic-layer.sh`
Expected: 6 passed; guard green.

---

### Task 3: `plain_keys` moves into the Logic layer and takes `KeyInput`

**Files:**
- Create dir: `tui/src/logic/editor/` with `mod.rs`
- Move: `tui/src/components/text_editor/plain_keys.rs` → `tui/src/logic/editor/plain_keys.rs`
- Modify: `tui/src/logic/mod.rs` (`pub mod editor;`), `tui/src/components/text_editor/mod.rs` (call site + `mod` declaration), `tui/src/components/text_editor/backend.rs` if it references it

**Interfaces:**
- Consumes: `KeyInput`, `Key`, `Mods`, `key_input` from Task 2; `CursorMove`, `Operation` as already defined in this file / `rope_buffer`.
- Produces: `crate::logic::editor::plain_keys::operation(key: KeyInput) -> Option<Operation>` (same return as before).

`plain_keys.rs` still imports `super::rope_buffer::…` for `CursorMove`; `rope_buffer.rs` moves in Task 6. To keep every task independently green, **Task 3 moves `plain_keys.rs` but leaves a path import to the old location** (`use crate::components::text_editor::rope_buffer::…`). Task 6 rewrites that import. A logic file importing a *component* path is allowed (the guard only forbids UI crates) and is temporary.

- [ ] **Step 1: Write the failing test (new key type)**

Append to the existing `#[cfg(test)] mod tests` in `plain_keys.rs` (before moving), replacing its `KeyEvent` constructors:
```rust
#[test]
fn ctrl_a_selects_all_via_key_input() {
    assert!(matches!(
        operation(KeyInput::ctrl('a')),
        Some(Operation::SelectAll)
    ));
}
```

- [ ] **Step 2: Move the file**

```bash
mkdir -p tui/src/logic/editor
git mv tui/src/components/text_editor/plain_keys.rs tui/src/logic/editor/plain_keys.rs
```
Create `tui/src/logic/editor/mod.rs`:
```rust
//! The editing engines' Logic layer: key tables, vim emulation, and (as they
//! move in) the buffer and its policy. See ADR-0049.

pub mod plain_keys;
```
Add `pub mod editor;` to `tui/src/logic/mod.rs`. In `components/text_editor/mod.rs` delete the `mod plain_keys;` line and change references `plain_keys::` to `crate::logic::editor::plain_keys::`.

- [ ] **Step 3: Change the signature**

In `plain_keys.rs`: replace `use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};` with `use crate::logic::input::{Key, KeyInput, Mods};`, change `pub fn operation(key: KeyEvent)` to `pub fn operation(key: KeyInput)`, and rewrite the match scrutinee and every arm mechanically:

| was | becomes |
|---|---|
| `(KeyModifiers::NONE, KeyCode::Left)` | `(Mods::NONE, Key::Left)` |
| `(KeyModifiers::CONTROL, KeyCode::Char('a'))` | `(Mods::CTRL, Key::Char('a'))` |
| `(KeyModifiers::ALT, …)` / `SUPER` | `(Mods::ALT, …)` / `(Mods::SUPER, …)` |
| scrutinee `(key.modifiers, key.code)` | `(key.mods, key.key)` |

`KeyModifiers` is a bitflags value and the old arms matched exact sets (e.g. `SHIFT | CONTROL`); with `Mods` build combined constants as struct literals (`Mods { ctrl: true, shift: true, ..Mods::NONE }`). Keep a one-line comment where an arm combined flags.

- [ ] **Step 4: Update the call site**

At the `plain_keys::operation(...)` call in `components/text_editor/mod.rs`'s `handle_textarea_key`, convert first:
```rust
let Some(input) = crate::keys::crossterm_input::key_input(key) else {
    return /* the same "unhandled" value this function returns for an unmapped key */;
};
… crate::logic::editor::plain_keys::operation(input) …
```
(Use the function's existing "not handled" return; do not invent a new one.)

- [ ] **Step 5: Migrate the module's own tests**

Replace every `KeyEvent::new(KeyCode::X, KeyModifiers::Y)` in the moved tests with `KeyInput::new(Key::X, Mods::Y)` using the table above.

- [ ] **Step 6: Verify**

Run: `cargo test -p kimun-notes --lib plain_keys && cargo test -p kimun-notes --lib text_editor && bash .github/scripts/check-logic-layer.sh`
Expected: all pass (editor behaviour tests in `text_editor::tests` prove the call site), guard green.

---

### Task 4: The vim engine takes `KeyInput`

**Files:**
- Move: `components/text_editor/vim.rs`, `vim_objects.rs`, `vim_tests.rs` → `tui/src/logic/editor/`
- Modify: `tui/src/logic/editor/mod.rs`, `components/text_editor/backend.rs:353-362` (`vim_handle_key`), `components/text_editor/mod.rs` (call sites)

**Interfaces:**
- Consumes: Task 2 types; Task 3's `logic::editor` module.
- Produces: `VimEngine::handle_key(&mut self, key: &KeyInput, ta: &mut RopeBuffer) -> VimKeyOutcome` (was `&KeyEvent`).

- [ ] **Step 1: Migrate the test helpers first (they are the red step)**

In `vim_tests.rs` replace the four helpers at lines 12–55 with:
```rust
use crate::logic::input::{Key, KeyInput, Mods};

fn key(c: char) -> KeyInput { KeyInput::plain(Key::Char(c)) }
fn esc() -> KeyInput { KeyInput::plain(Key::Esc) }
fn ctrl(c: char) -> KeyInput { KeyInput::ctrl(c) }
```
and delete the `use ratatui::crossterm…` line. Any other `KeyEvent::new(KeyCode::…, KeyModifiers::…)` in the file (16 `KeyEvent` mentions in total) converts with the Task 3 table.

- [ ] **Step 2: Move the three files**

```bash
git mv tui/src/components/text_editor/vim.rs        tui/src/logic/editor/vim.rs
git mv tui/src/components/text_editor/vim_objects.rs tui/src/logic/editor/vim_objects.rs
git mv tui/src/components/text_editor/vim_tests.rs  tui/src/logic/editor/vim_tests.rs
```
In `logic/editor/mod.rs` add `pub mod vim; pub mod vim_objects;` and `#[cfg(test)] mod vim_tests;`. Remove the corresponding `mod` lines from `components/text_editor/mod.rs`; repoint `use super::vim::…` in `backend.rs` and `mod.rs` to `crate::logic::editor::vim::…`. As in Task 3, `vim.rs`/`vim_objects.rs` still import `RopeBuffer` through the old path until Task 6.

- [ ] **Step 3: Run to see the red**

Run: `cargo check -p kimun-notes --tests`
Expected: errors only in `vim.rs` (`key: &KeyEvent` vs `KeyInput`) and in `backend.rs`/`mod.rs` call sites.

- [ ] **Step 4: Implement**

In `vim.rs`: replace line 8's import with `use crate::logic::input::{Key, KeyInput, Mods};`; `handle_key(&mut self, key: &KeyInput, …)`, `handle_visual(…key: &KeyInput…)`; `key.code`→`key.key`, `key.modifiers`→`key.mods`, `KeyCode::Char(c)`→`Key::Char(c)`, `KeyCode::Esc`→`Key::Esc`, `KeyCode::Left/Right/Up/Down`→`Key::Left/…`, and modifier tests `key.modifiers.contains(KeyModifiers::CONTROL)` → `key.mods.ctrl`. There is one `crossterm` mention in `vim.rs` (`use` line) plus one `ratatui` mention that is the same import — both disappear.

In `backend.rs` change `vim_handle_key`'s parameter to `key: &KeyInput`; at its caller in `components/text_editor/mod.rs` convert once:
```rust
let Some(input) = crate::keys::crossterm_input::key_input(key) else { /* same unhandled return */ };
backend.vim_handle_key(&input, ta)
```

- [ ] **Step 5: Verify (vim is 119k of tests — run them first)**

Run:
```bash
cargo test -p kimun-notes --lib logic::editor::vim_tests
cargo test -p kimun-notes --lib text_editor
bash .github/scripts/check-logic-layer.sh
```
Expected: pass counts equal to before the task (record the number from a pre-task run: `cargo test -p kimun-notes --lib vim 2>&1 | tail -3`), guard green.

---

### Task 5: Split `markdown/mod.rs` into pure helpers and terminal styling

**Files:**
- Create: `tui/src/logic/editor/markdown/` ← moves of `block_opener.rs`, `detect.rs`, `parsed_buffer.rs` and a new `mod.rs` holding the pure part of `components/text_editor/markdown/mod.rs`
- Create: `tui/src/components/text_editor/markdown_style.rs` holding `mask_to_modifier` and `span_style`
- Modify: `components/text_editor/markdown/mod.rs` (becomes a thin façade over the spanner only), `spanner.rs` imports

**Interfaces:**
- Consumes: Task 3/4 `logic::editor` module.
- Produces: `crate::logic::editor::markdown::{ParsedBuffer, ParsedLine, ElementKind, TAB_STOP, tab_width_at, string_display_width, blockquote_gutter, blockquote_gutter_width, raw_display_width, cluster_display_width, cluster_width_at, MOD_BOLD, MOD_ITALIC, MOD_STRIKE, kind_to_mod_bit?}` — exactly the items in current `markdown/mod.rs` that do not mention `ratatui`/`Theme`; and `crate::components::text_editor::markdown_style::{mask_to_modifier, span_style}` (still ratatui; replaced by semantic roles in M0c).

The two pure/styled halves are separable cleanly: in the current `markdown/mod.rs` only lines 3–5 (`use ratatui…`), `mask_to_modifier` (≈388) and `span_style` (≈403) plus their tests touch ratatui/`Theme`.

- [ ] **Step 1: Write the failing test**

In the new pure module, a test that pins the derivation the doc comment promises (copy the existing `tab_stop_matches_layout` test body from the current `markdown/mod.rs` tests so it moves with the code); run it **before** moving to confirm it exists:
`cargo test -p kimun-notes --lib markdown -- --list | grep -i tab`
Expected: lists the test; record names of all tests in this module (`… -- --list > /tmp/md_tests_before.txt`).

- [ ] **Step 2: Move the pure files**

```bash
mkdir -p tui/src/logic/editor/markdown
git mv tui/src/components/text_editor/markdown/block_opener.rs  tui/src/logic/editor/markdown/
git mv tui/src/components/text_editor/markdown/detect.rs        tui/src/logic/editor/markdown/
git mv tui/src/components/text_editor/markdown/parsed_buffer.rs tui/src/logic/editor/markdown/
```
Create `tui/src/logic/editor/markdown/mod.rs` from the current `markdown/mod.rs` **minus** lines 3–5 (`use ratatui…`), `mask_to_modifier`, `span_style` and the tests that call them. `pulldown_cmark` and `unicode_segmentation` stay. `use crate::settings::themes::Theme;` also goes (only `span_style` used it).

- [ ] **Step 3: Create the styling half**

`tui/src/components/text_editor/markdown_style.rs` holds `mask_to_modifier` and `span_style` verbatim (they `use crate::logic::editor::markdown::{ElementKind, MOD_BOLD, MOD_ITALIC, MOD_STRIKE}`) plus the tests that exercised them. Declare `mod markdown_style;` in `components/text_editor/mod.rs`. In `spanner.rs` change `use super::{… mask_to_modifier, span_style, tab_width_at, …}` so that the pure names come from `crate::logic::editor::markdown` and the two style functions from `super::super::markdown_style`.

- [ ] **Step 4: Fix paths (compiler-guided)**

Run: `cargo check -p kimun-notes --tests 2>&1 | grep -E '^error' | sort | uniq -c`
Rewrite each unresolved `super::markdown::X` / `self::markdown::X` / `crate::components::text_editor::markdown::X` to `crate::logic::editor::markdown::X` (`view.rs`, `mod.rs`, `parse_incremental.rs`, `markdown_edits.rs`). `spanner.rs` and `MarkdownSpanner` stay under `components/text_editor/markdown/` and are re-exported there (`pub use spanner::MarkdownSpanner;`).

- [ ] **Step 5: Verify**

Run:
```bash
cargo test -p kimun-notes --lib markdown -- --list > /tmp/md_tests_after.txt
diff <(sed 's/.*:://' /tmp/md_tests_before.txt | sort) <(sed 's/.*:://' /tmp/md_tests_after.txt | sort) && echo SAME_TESTS
cargo test -p kimun-notes --lib && cargo test -p kimun-notes --test editor_render_snapshots --test incremental_property
bash .github/scripts/check-logic-layer.sh
```
Expected: `SAME_TESTS` (names unchanged), full lib suite and the cell-by-cell snapshot test pass, guard green.

---

### Task 6: Move the remaining ratatui-free editor modules under `logic`

**Files:**
- Move to `tui/src/logic/editor/`: `rope_buffer.rs`, `find_replace.rs`, `markdown_edits.rs`, `parse_incremental.rs`, `snapshot.rs`, `text_coords.rs`, `typing_run.rs`, `revisions.rs`
- Modify: `logic/editor/mod.rs`; every importer (compiler-guided)

**Interfaces:**
- Consumes: Tasks 3–5.
- Produces: `crate::logic::editor::{rope_buffer, find_replace, markdown_edits, parse_incremental, snapshot, text_coords, typing_run, revisions}` with unchanged items.

These eight files have zero `ratatui`/`crossterm` mentions (verified: grep counts 0), so the guard is the proof they are clean. Order matters only for `markdown_edits.rs`, which uses `super::markdown` and `super::rope_buffer` — both now siblings under `logic::editor`, so its imports stay valid after the move.

- [ ] **Step 1: Pre-flight, proves the files are clean**

```bash
for f in rope_buffer find_replace markdown_edits parse_incremental snapshot text_coords typing_run revisions; do
  grep -cE '\b(ratatui|crossterm)\b' tui/src/components/text_editor/$f.rs | sed "s/^/$f: /"
done
```
Expected: every line ends `: 0`. If any is non-zero, stop and leave that file for M0c.

- [ ] **Step 2: Move**

```bash
for f in rope_buffer find_replace markdown_edits parse_incremental snapshot text_coords typing_run revisions; do
  git mv tui/src/components/text_editor/$f.rs tui/src/logic/editor/$f.rs
done
```
Add `pub mod rope_buffer; pub mod find_replace; pub mod markdown_edits; pub mod parse_incremental; pub mod snapshot; pub mod text_coords; pub mod typing_run; pub mod revisions;` to `logic/editor/mod.rs`; delete the matching `mod` lines from `components/text_editor/mod.rs`.

- [ ] **Step 3: Rewrite imports until it compiles**

Run `cargo check -p kimun-notes --tests 2>&1 | grep -E '^error\[E0(432|433|412)\]'` and rewrite each of `super::rope_buffer::`, `super::snapshot::`, `super::revisions::`, … in `components/text_editor/{mod,view,backend,find_bar,autocomplete_glue}.rs` to `crate::logic::editor::<module>::`. Also repoint the temporary old-path imports left by Tasks 3 and 4 (`plain_keys.rs`, `vim.rs`, `vim_objects.rs` → `super::rope_buffer::…`).

- [ ] **Step 4: Verify**

Run:
```bash
cargo test -p kimun-notes --lib
cargo test -p kimun-notes --test incremental_property --test rope_buffer_differential 2>&1 | tail -5
bash .github/scripts/check-logic-layer.sh
```
Expected: full lib suite passes with the same total as at the start of the plan, proptest suites pass, guard green. `ls tui/src/components/text_editor` now lists only `mod.rs view.rs backend.rs find_bar.rs autocomplete_glue.rs nvim_*.rs markdown/ markdown_style.rs widener_metrics.rs …` — the files M0c still has to split.

---

### Task 7: `gui` crate skeleton — empty window in the user's theme

**Files:**
- Modify: `Cargo.toml` (workspace `members` += `"gui"`)
- Create: `gui/Cargo.toml`, `gui/src/main.rs`, `gui/src/theme.rs`

**Interfaces:**
- Consumes: `kimun_notes::settings::{AppSettings, themes::{Theme, ThemeColor}}` (load/theme API as used by `app/bootstrap.rs`).
- Produces: `gui::theme::to_egui(color: &ThemeColor, token: Token) -> egui::Color32` and `gui::theme::visuals(theme: &Theme) -> egui::Visuals`, where
  ```rust
  pub enum Token { Background, Foreground }   // what a ThemeColor::Reset resolves against
  ```

- [ ] **Step 1: Cargo manifest**

`gui/Cargo.toml`:
```toml
[package]
name = "kimun-gui"
version = "0.0.0"
edition = "2024"
publish = false
description = "Native egui frontend for kimün (ADR-0049)"

[[bin]]
name = "kimun-gui"
path = "src/main.rs"

[dependencies]
kimun-notes = { path = "../tui" }
kimun_core = { path = "../core", version = "=0.6.0" }
eframe = { version = "0.31", default-features = false, features = ["default_fonts", "glow", "wayland", "x11"] }
```
(Pin `eframe` to the newest 0.3x release whose version is at least two weeks old at execution time; `0.31` is the floor, check `cargo search eframe` and keep the three egui crates on one version.) Add `"gui"` to the workspace `members`.

- [ ] **Step 2: Failing colour tests (Review Focus 5)**

`gui/src/theme.rs`:
```rust
//! `ThemeColor` → egui. `Rgb` maps directly; `Ansi` and `Reset` are
//! terminal-relative and have no terminal here, so they get a fixed meaning:
//! the xterm 16-colour palette, the standard 6×6×6 cube and 24-step grey ramp
//! for 16–255, and, for `Reset`, the colour the *token* implies.

use eframe::egui::{self, Color32};
use kimun_notes::settings::themes::{Theme, ThemeColor};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Background,
    Foreground,
}

const ANSI16: [(u8, u8, u8); 16] = [
    (0, 0, 0), (205, 0, 0), (0, 205, 0), (205, 205, 0),
    (0, 0, 238), (205, 0, 205), (0, 205, 205), (229, 229, 229),
    (127, 127, 127), (255, 0, 0), (0, 255, 0), (255, 255, 0),
    (92, 92, 255), (255, 0, 255), (0, 255, 255), (255, 255, 255),
];

fn ansi(n: u8) -> Color32 {
    match n {
        0..=15 => {
            let (r, g, b) = ANSI16[n as usize];
            Color32::from_rgb(r, g, b)
        }
        16..=231 => {
            let i = n - 16;
            let step = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            Color32::from_rgb(step(i / 36), step((i / 6) % 6), step(i % 6))
        }
        232..=255 => {
            let v = 8 + 10 * (n - 232);
            Color32::from_rgb(v, v, v)
        }
    }
}

pub fn to_egui(color: &ThemeColor, token: Token, theme: &Theme) -> Color32 {
    match color {
        ThemeColor::Rgb(r, g, b) => Color32::from_rgb(*r, *g, *b),
        ThemeColor::Ansi(n) => ansi(*n),
        // `Reset` means "the terminal's default". The nearest honest equivalent
        // is the theme's own plain background / text colour — never transparent.
        ThemeColor::Reset => match token {
            Token::Background => resolve_non_reset(&theme.bg, Color32::from_rgb(30, 30, 30)),
            Token::Foreground => resolve_non_reset(&theme.fg, Color32::from_rgb(220, 220, 220)),
        },
    }
}

fn resolve_non_reset(c: &ThemeColor, fallback: Color32) -> Color32 {
    match c {
        ThemeColor::Rgb(r, g, b) => Color32::from_rgb(*r, *g, *b),
        ThemeColor::Ansi(n) => ansi(*n),
        ThemeColor::Reset => fallback,
    }
}

pub fn visuals(theme: &Theme) -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    let bg = to_egui(&theme.bg, Token::Background, theme);
    let fg = to_egui(&theme.fg, Token::Foreground, theme);
    v.panel_fill = bg;
    v.window_fill = to_egui(&theme.bg_hard, Token::Background, theme);
    v.extreme_bg_color = to_egui(&theme.bg_hard, Token::Background, theme);
    v.override_text_color = Some(fg);
    v.selection.bg_fill = to_egui(&theme.selection_bg, Token::Background, theme);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_passes_through() {
        let t = Theme::default();
        assert_eq!(
            to_egui(&ThemeColor::Rgb(1, 2, 3), Token::Foreground, &t),
            Color32::from_rgb(1, 2, 3)
        );
    }

    #[test]
    fn ansi_cube_and_ramp_match_xterm() {
        assert_eq!(ansi(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(ansi(21), Color32::from_rgb(0, 0, 255));
        assert_eq!(ansi(196), Color32::from_rgb(255, 0, 0));
        assert_eq!(ansi(232), Color32::from_rgb(8, 8, 8));
        assert_eq!(ansi(255), Color32::from_rgb(238, 238, 238));
    }

    #[test]
    fn reset_is_never_transparent() {
        let t = Theme::default();
        for tok in [Token::Background, Token::Foreground] {
            assert_ne!(to_egui(&ThemeColor::Reset, tok, &t).a(), 0);
        }
    }

    #[test]
    fn reset_background_follows_the_theme_not_a_constant() {
        let mut t = Theme::default();
        t.bg = ThemeColor::Rgb(10, 20, 30);
        assert_eq!(
            to_egui(&ThemeColor::Reset, Token::Background, &t),
            Color32::from_rgb(10, 20, 30)
        );
    }
}
```
Run (fails to build until Step 3): `cargo test -p kimun-gui`
Expected: FAIL — missing `main.rs`.

- [ ] **Step 3: The window**

`gui/src/main.rs`:
```rust
mod theme;

use eframe::egui;
use kimun_notes::settings::AppSettings;

struct App {
    visuals: egui::Visuals,
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.set_visuals(self.visuals.clone());
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("kimün");
        });
    }
}

fn main() -> eframe::Result {
    // Same file, same loader, same theme lookup as the TUI (ADR-0049 §6).
    let settings = AppSettings::load_from_disk().unwrap_or_default();
    let theme = settings
        .theme_list()
        .into_iter()
        .find(|t| t.name == settings.theme)
        .unwrap_or_default();
    eframe::run_native(
        "kimün",
        eframe::NativeOptions::default(),
        Box::new(move |_cc| Ok(Box::new(App { visuals: theme::visuals(&theme) }))),
    )
}
```
If `AppSettings::default()`/`Theme::default()` are not available under those names, use whatever `tui/src/app/bootstrap.rs` uses for the same fallback — read it and mirror it; do not invent a loader.

- [ ] **Step 4: Verify**

Run:
```bash
cargo test -p kimun-gui
cargo clippy -p kimun-gui --all-targets -- -D warnings
cargo run -p kimun-gui
```
Expected: 4 tests pass; clippy clean; a window titled "kimün" opens with the heading, in the colours of the theme named in your `config.toml`. **Manual gate:** switch `theme` in `config.toml`, relaunch, confirm the colours follow.

---

### Task 8: Record the amendments and run every gate

**Files:**
- Modify: `design/adr/0049-the-gui-is-a-sibling-frontend-over-shared-modules.md`
- Modify: `CONTEXT.md` (terms already added in § GUI; add **Key input**)

- [ ] **Step 1: Amend ADR-0049**

Replace the `KeyCombo` wording in Decision §4 with: the vim engine and plain key table take `logic::input::KeyInput` — a *text-carrying* key — because `KeyCombo` names physical keys, lowercases letters and has no representation for `$`, `:` or non-ASCII text. Replace Decision §9 and the plan table's "M0" row with the M0a/M0b/M0c split from this plan, and add under Consequences: "M0 was found too large for one plan; M0b (AppMessage) and M0c (editor component/view split) follow M0a."

- [ ] **Step 2: Add the CONTEXT.md term**

```md
**Key input**:
What the user typed, terminal-neutrally: a character (`$`, `é`) or a named key (Enter, Esc, arrows, F-keys) plus modifiers — the unit the editing engines consume. Distinct from a **key combo**, which names a physical key for shortcut lookup.
_Avoid_: key event (crossterm's type), keystroke.
```
(If a **key combo** entry does not exist in CONTEXT.md, say "…for the shortcut table" instead of cross-referencing it.)

- [ ] **Step 3: Run the full gate set**

```bash
find core server tui gui -name '*.rs' -exec touch {} +
```
then every command from *Global Constraints → Full gate set*, in order, re-running `cargo fmt --all -- --check` last.
Expected: all green. Report per task what was verified; do not commit.

---

## Self-review

- **Spec coverage:** ADR-0049 §3 (decouple per area, rule enforced) → Tasks 1, 3–6; §4 key seam → Tasks 2–4; §4 semantic spans and `AppMessage` → explicitly deferred to M0c / M0b with reasons; §2 `gui` member → Task 7; §6 theme + `config.toml` → Task 7. Gap noted, not hidden: spans and `AppMessage` are *not* in M0a.
- **Placeholders:** the two "same unhandled return" instructions in Tasks 3 and 4 point at an existing return value I did not read from `handle_textarea_key`; the executor must read lines 1411–1614 and use it. Task 7's `AppSettings`/`Theme` default constructors are likewise to be confirmed against `app/bootstrap.rs`. Both are stated as verification steps, not left blank.
- **Type consistency:** `Key`/`Mods`/`KeyInput`/`key_input` identical in Tasks 2–4; `Token`/`to_egui`/`visuals` identical within Task 7.
- **Review Focus coverage:** 1,2,3 → Task 2 tests; 4 → Task 1 Step 4; 5 → Task 7 tests.
