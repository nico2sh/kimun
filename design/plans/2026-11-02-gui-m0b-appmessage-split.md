# GUI M0b — `AppMessage` split Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the app's message vocabulary terminal-free and shared: everything on the app channel becomes `logic::message::AppMessage`; only the loop-level wrapper `AppEvent { Input, Message }` keeps knowing about crossterm.

**Architecture:** `AppMessage` (all current `AppEvent` variants except `Input`) and `AppTx = UnboundedSender<AppMessage>` live under the CI-guarded `tui/src/logic/` tree together with every payload type. Components, screens, dialogs and tokio tasks speak `AppMessage`. `AppEvent` survives only in `app/events.rs` (handler, input adapter, `from_input` seam), `app/mod.rs` (the loop) and the loop tests. ADR-0045's separation of the app channel from the input stream is untouched.

**Tech Stack:** Rust 2024, tokio mpsc, ratatui/crossterm (TUI side only).

**Spec:** `design/adr/0049-the-gui-is-a-sibling-frontend-over-shared-modules.md` §4 and `design/plans/2026-11-02-gui-m0b-inventory.md` (decisions: shape = `AppMessage` + loop-only `AppEvent`; `Theme` stays as-is in `ApplyTheme`; keep all 48 variants; `LeaderAction` stays in `keys::leader`). Prior art for method: `design/plans/2026-11-02-gui-m0a-decoupling-foundation.md`.

## Global Constraints

- Nothing in this plan changes TUI behaviour. The test-name list (`cargo test -p kimun-notes --lib -- --list`, names only) must be identical before and after every task; `cargo test -p kimun-notes --lib` baseline is **2453 passed, 9 ignored**; `cargo test -p kimun-gui` is **4 passed**.
- `tui/src/logic/` must not name `ratatui`, `crossterm`, `egui`, `eframe`, nor import `crate::components`, `crate::app::`, `crate::app_screen` (guard: `bash .github/scripts/check-logic-layer.sh`). Importing `crate::settings::themes::Theme` and `crate::keys::leader::LeaderAction` is accepted for now (decisions 2 and 4).
- No re-export shims: moved items are repointed at their importers (compiler-guided), as in M0a Task 6.
- The user commits himself: **no commit steps and no git write commands** (`git mv` included — use plain `mv`). Report green and stop.
- Verify after **each** task and report per task what was run. IDE diagnostics go stale after moves; `cargo` is authoritative.
- Never hardcode `.md` or `/`; all filesystem mutation stays in core (nothing here touches it).
- Cold-lint before the final gates: `find core server tui gui -name '*.rs' -print0 | xargs -0 touch`.
- Full gate set (run in Task 4, `cargo-nextest` is not installed locally so `cargo test --workspace`; `cargo fmt --all -- --check` runs first **and last**):
  ```bash
  cargo fmt --all -- --check
  bash .github/scripts/check-logic-layer.sh
  grep -rn --include='*.rs' -E '\bcrate::' tui/src/ropetext tui/src/server_client | grep -vE '^[^:]+:[0-9]+: *//' | grep -vE '\bcrate::(ropetext|server_client)::'
  python3 .github/scripts/check-host-fs.py
  cargo clippy --workspace --all-targets -- -D warnings
  cargo check --profile bench --workspace --all-targets
  RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
  cargo test --workspace
  ```
- Test-name capture used by every task:
  ```bash
  cargo test -p kimun-notes --lib -- --list 2>/dev/null | grep ': test' | sed 's/: test//' | sed 's/.*:://' | sort > "$OUT"
  ```

## Review Focus

1. **ADR-0045 loop rules survive**: app messages still drain before input (`biased`); an exhausted input source still ends the loop through `Quit` with `on_exit`; a terminal resize is still a redraw; a screen swap mid-drain still breaks the drain. Existing tests in `app/events.rs` and `tests/app_loop_test.rs` pin these — they must be converted, never deleted (Task 2).
2. **Input never rides the app channel**: `AppEvent::Input` stays reachable only from the input source; a test must show a scripted key still reaches the screen and that coalescing still gives a key its own draw (Task 2, existing `app_loop_test`).
3. **Rewrite-script collateral**: the rename must not alter user-visible strings, serialized names or doc intent (e.g. text in a `format!`, a `Debug` print of a variant name in a snapshot). Task 2 greps snapshots and asserts for the literal `AppEvent` before and after.
4. **Public API drift for tests/benches**: `kimun_notes::components::events::{AppEvent, …}` disappears; every integration test and bench must compile (`cargo check --profile bench --workspace --all-targets`), including those that only import `InputEvent`.
5. **Guard strength**: a `use crate::components::…` in `logic/message.rs` must turn the guard red (it already rejects `crate::components`); Task 2 Step 8 proves the new module is clean rather than assuming.

---

### Task 1: Move the leaf payload types into `logic/`

**Files:**
- Create: `tui/src/logic/nav.rs` (`DrawerView`, `LinksTab`, `HeadingTarget`)
- Create: `tui/src/logic/sort.rs` (`SortField`, `SortOrder`, their `From`/`impl` blocks, `SortState`)
- Create: `tui/src/logic/properties.rs` (`PropertyWriteError`)
- Modify: `tui/src/logic/mod.rs`; `tui/src/components/drawer.rs`, `drawer_views.rs`, `file_list.rs`, `sortable.rs`, `dialogs/properties_dialog.rs`; `tui/src/keys/leader.rs`; every importer (compiler-guided)

**Interfaces:**
- Produces: `crate::logic::nav::{DrawerView, LinksTab, HeadingTarget}`; `crate::logic::sort::{SortField, SortOrder, SortState}`; `crate::logic::properties::PropertyWriteError` — all with unchanged definitions and derives. `LinksTab::cycled` and `LinksTab::label` become `pub` (they were private to `drawer_views.rs`, which still calls them).
- Consumes: M0a's `logic` tree and guard.

- [ ] **Step 1: Record the baseline**

```bash
OUT=.superpowers/m0b-t1-before.txt; mkdir -p .superpowers
cargo test -p kimun-notes --lib -- --list 2>/dev/null | grep ': test' | sed 's/: test//' | sed 's/.*:://' | sort > "$OUT"
wc -l "$OUT"; cargo test -p kimun-notes --lib 2>&1 | grep -E 'passed' | tail -1
```
Expected: ~2462 lines; `2453 passed, 9 ignored`.

- [ ] **Step 2: Create the three files by cutting text verbatim**

Cut each item **with its doc comments and `#[derive]`** from its current file and paste unchanged into the new one. Locate by text, not line number:

| Item | Cut from | Anchor |
|---|---|---|
| `DrawerView` (+ `impl DrawerView { pub fn label … }`) | `components/drawer.rs` | `pub enum DrawerView` |
| `LinksTab` (+ `impl LinksTab`) | `components/drawer_views.rs` | `pub enum LinksTab` |
| `HeadingTarget` | `components/drawer_views.rs` | `pub struct HeadingTarget` |
| `SortField`, `SortOrder`, the four `From` impls, `impl SortField`, `impl SortOrder` | `components/file_list.rs` | block from `pub enum SortField` to the end of `impl SortOrder` (they are contiguous; stop before `/// Each note's value for a property sort`) |
| `SortState` | `components/sortable.rs` | `pub struct SortState` |
| `PropertyWriteError` (+ `impl`, including `from_vault`) | `components/dialogs/properties_dialog.rs` | `pub enum PropertyWriteError` through the end of its `impl` |

Required edits while pasting: in `nav.rs`, change `fn cycled` → `pub fn cycled` and `fn label(self)` → `pub fn label(self)` on `LinksTab`. `sort.rs` needs `use crate::settings::{SortFieldSetting, SortOrderSetting};` (the `From` impls) and nothing from ratatui. `properties.rs` needs `use kimun_core::error::{FSError, VaultError};` only if `from_vault` names them at module level (it uses a local `use` — keep it local). `SortState` keeps `#[derive(Debug, Clone, PartialEq)]` and uses `SortField`/`SortOrder` from the same module.

`tui/src/logic/mod.rs` gains:
```rust
pub mod nav;
pub mod properties;
pub mod sort;
```

- [ ] **Step 3: Repoint importers (compiler-guided)**

```bash
cargo check -p kimun-notes --all-targets 2>&1 | grep -E '^error\[E04(32|12|33)\]' | sort | uniq -c
grep -rn 'DrawerView\|LinksTab\|HeadingTarget\|SortField\b\|SortOrder\b\|SortState\|PropertyWriteError' tui/src tui/tests tui/benches --include=*.rs | grep -E 'use |::(DrawerView|LinksTab|HeadingTarget|SortField|SortOrder|SortState|PropertyWriteError)' | cut -d: -f1 | sort -u
```
For each file, rewrite imports to the new paths (`crate::components::drawer::DrawerView` → `crate::logic::nav::DrawerView`, `crate::components::drawer_views::{LinksTab, HeadingTarget}` → `crate::logic::nav::{…}`, `crate::components::file_list::{SortField, SortOrder}` → `crate::logic::sort::{…}`, `crate::components::sortable::SortState` → `crate::logic::sort::SortState`, `…properties_dialog::PropertyWriteError` → `crate::logic::properties::PropertyWriteError`). `file_list.rs`, `sortable.rs`, `drawer.rs`, `drawer_views.rs` and `properties_dialog.rs` each import what they still use from the new module. `keys/leader.rs` lines 10–11 become `use crate::logic::nav::{DrawerView, LinksTab};`. Integration tests/benches use `kimun_notes::logic::…`.

- [ ] **Step 4: Verify**

```bash
OUT=.superpowers/m0b-t1-after.txt
cargo test -p kimun-notes --lib -- --list 2>/dev/null | grep ': test' | sed 's/: test//' | sed 's/.*:://' | sort > "$OUT"
diff .superpowers/m0b-t1-before.txt "$OUT" && echo NAMES_SAME
cargo test -p kimun-notes --lib 2>&1 | grep -E 'passed' | tail -1
cargo check --profile bench --workspace --all-targets
bash .github/scripts/check-logic-layer.sh && echo GUARD_OK
cargo clippy -p kimun-notes --all-targets -- -D warnings
```
Expected: `NAMES_SAME`, `2453 passed, 9 ignored`, bench check clean, `GUARD_OK`, clippy clean. Run `rustfmt` on the files you touched.

---

### Task 2: `AppMessage`, `AppTx`, and the loop-level `AppEvent`

**Files:**
- Create: `tui/src/logic/message.rs`
- Create: `.superpowers/m0b-rewrite.py` (throwaway helper, not shipped)
- Modify: `tui/src/logic/mod.rs`, `tui/src/components/events.rs` (reduced to `InputEvent`), `tui/src/app/events.rs`, `tui/src/app/mod.rs`, `tui/tests/common/mod.rs`, `tui/tests/app_loop_test.rs`, and every other file that mentions `AppEvent`/`AppTx`/… (58 + files, rewritten by the script)

**Interfaces:**
- Consumes (Task 1): `logic::nav::{DrawerView, HeadingTarget}`, `logic::sort::SortState`, `logic::properties::PropertyWriteError`.
- Produces:
  ```rust
  // crate::logic::message
  pub enum AppMessage { /* every current AppEvent variant except Input */ }
  pub type AppTx = tokio::sync::mpsc::UnboundedSender<AppMessage>;
  pub trait AppTxExt { fn announce_and_open(&self, path: VaultPath, created: bool); }
  pub fn redraw_callback(tx: AppTx) -> Arc<dyn Fn() + Send + Sync + 'static>;
  pub enum SortTarget, SaveSource, FileOp, OverlayData, AskData, UpdateFlow, SavedSearchFlow, ScreenEvent;
  pub struct PinnedRow;
  impl AppMessage { pub fn open(path: VaultPath) -> Self }   // was AppEvent::open
  // crate::app::events
  pub enum AppEvent { Input(InputEvent), Message(AppMessage) }
  impl From<AppMessage> for AppEvent
  // crate::components::events
  pub enum InputEvent { Key(KeyEvent), Mouse(MouseEvent), Paste(String) }   // unchanged
  ```
  `EventHandler::{app_sender() -> AppTx, next() -> AppEvent, try_next() -> Option<AppEvent>, from_input(impl Stream<Item = AppEvent>)}` keep their names; `InputSource = Pin<Box<dyn Stream<Item = AppEvent> + Send>>` is unchanged.
- This task is one compile-green step: the script, the new module and the four hand-edited files land together.

- [ ] **Step 1: Baseline and collateral census**

```bash
cd the repository root
cargo test -p kimun-notes --lib -- --list 2>/dev/null | grep ': test' | sed 's/: test//' | sed 's/.*:://' | sort > .superpowers/m0b-t2-before.txt
cargo test -p kimun-notes --tests 2>&1 | grep -E '^test result' > .superpowers/m0b-t2-int-before.txt; cat .superpowers/m0b-t2-int-before.txt | head -20
# Review Focus 3: the literal word AppEvent inside strings/snapshots
grep -rn '"[^"]*AppEvent[^"]*"' tui/src tui/tests | head; grep -rln 'AppEvent' tui/tests/snapshots 2>/dev/null | head
```
Expected: the string/snapshot greps print nothing (if they print anything, rename those literals by hand in Step 5 and say so in the report).

- [ ] **Step 2: Create `logic/message.rs`**

Move the following out of `tui/src/components/events.rs` into `tui/src/logic/message.rs`, verbatim except for the renames listed after: `SortTarget`, `SaveSource`, `AppEvent` (as `AppMessage`, **without** the `Input(InputEvent)` variant and without `send_input`), `AskData`, `UpdateFlow`, `FileOp`, `PinnedRow`, `OverlayData`, `SavedSearchFlow`, `ScreenEvent`, `AppTx`, `AppTxExt` + impl, `redraw_callback` and everything below it that is not `InputEvent`. Keep every doc comment. Required edits:

- `pub enum AppEvent` → `pub enum AppMessage`; delete the `Input(InputEvent),` variant; `impl AppEvent { … fn open … }` → `impl AppMessage { pub fn open … }` (drop `send_input`).
- Imports at the top of `message.rs`:
  ```rust
  use std::num::NonZeroU64;
  use std::sync::Arc;
  use std::time::Duration;

  use tokio::sync::mpsc::UnboundedSender;

  use kimun_core::{NoteVault, nfs::VaultPath};

  use crate::logic::nav::{DrawerView, HeadingTarget};
  use crate::logic::properties::PropertyWriteError;
  use crate::logic::sort::SortState;
  ```
  and fully-qualified paths inside variants that named moved types must point at `crate::logic::…` (e.g. `crate::components::drawer::DrawerView` → `DrawerView`, `crate::components::drawer_views::HeadingTarget` → `HeadingTarget`, `crate::components::dialogs::properties_dialog::PropertyWriteError` → `PropertyWriteError`). Other payload paths stay (`crate::rag::RagStatus`, `crate::server_client::sync::ServerUpdate`, `crate::keys::leader::LeaderAction`, `crate::update::UpdateStatus`, `crate::settings::themes::Theme`, `crate::ask::AskSource`, `kimun_core::note::PropertyEntry`).
- `pub type AppTx = UnboundedSender<AppMessage>;` and every `AppEvent::` inside this file becomes `AppMessage::`.
- Add `pub mod message;` to `tui/src/logic/mod.rs`.

`tui/src/components/events.rs` is reduced to:
```rust
//! Terminal input, the one part of the app's event vocabulary that names the
//! terminal. Everything else moved to [`crate::logic::message`] (ADR-0049 §4).

use ratatui::crossterm::event::{KeyEvent, MouseEvent};

#[derive(Debug, Clone)]
pub enum InputEvent {
    Key(KeyEvent),
    Mouse(MouseEvent),
    /// (keep the existing doc comment on `Paste` verbatim)
    Paste(String),
}
```

- [ ] **Step 3: Write the rewrite script**

`.superpowers/m0b-rewrite.py`:
```python
#!/usr/bin/env python3
"""Route `components::events` imports to their new homes and rename AppEvent -> AppMessage.

Skips the four loop files, which are edited by hand, and the two files that now
define the types.
"""
import re
import sys
from pathlib import Path

ROOT = Path("tui")
SKIP = {
    ROOT / "src/app/events.rs",
    ROOT / "src/app/mod.rs",
    ROOT / "tests/common/mod.rs",
    ROOT / "tests/app_loop_test.rs",
    ROOT / "src/components/events.rs",
    ROOT / "src/logic/message.rs",
}
MESSAGE_NAMES = {
    "AppEvent": "AppMessage", "AppTx": "AppTx", "AppTxExt": "AppTxExt",
    "redraw_callback": "redraw_callback", "FileOp": "FileOp",
    "OverlayData": "OverlayData", "AskData": "AskData", "UpdateFlow": "UpdateFlow",
    "SavedSearchFlow": "SavedSearchFlow", "ScreenEvent": "ScreenEvent",
    "SortTarget": "SortTarget", "SaveSource": "SaveSource", "PinnedRow": "PinnedRow",
}
PREFIX = r"(crate|kimun_notes)"

def route(prefix: str, names: list[str]) -> str:
    msg = [MESSAGE_NAMES[n] for n in names if n in MESSAGE_NAMES]
    keep = [n for n in names if n not in MESSAGE_NAMES]
    out = []
    if msg:
        out.append(f"use {prefix}::logic::message::{{{', '.join(msg)}}};" if len(msg) > 1
                   else f"use {prefix}::logic::message::{msg[0]};")
    if keep:
        out.append(f"use {prefix}::components::events::{{{', '.join(keep)}}};" if len(keep) > 1
                   else f"use {prefix}::components::events::{keep[0]};")
    return "\n".join(out)

def rewrite(text: str) -> str:
    # 1. brace imports (single or multi-line)
    def brace(m):
        prefix = m.group(1)
        names = [n.strip() for n in m.group(2).replace("\n", " ").split(",") if n.strip()]
        return route(prefix, names)
    text = re.sub(rf"use {PREFIX}::components::events::\{{(.*?)\}};", brace, text, flags=re.S)
    # 2. single imports
    def single(m):
        return route(m.group(1), [m.group(2)])
    text = re.sub(rf"use {PREFIX}::components::events::([A-Za-z_]+);", single, text)
    # 3. inline paths for moved names
    def inline(m):
        return f"{m.group(1)}::logic::message::{MESSAGE_NAMES[m.group(2)]}"
    text = re.sub(
        rf"{PREFIX}::components::events::({'|'.join(MESSAGE_NAMES)})\b", inline, text)
    # 4. the type / variants
    text = re.sub(r"\bAppEvent\b", "AppMessage", text)
    return text

changed = 0
for base in ("src", "tests", "benches"):
    for path in sorted((ROOT / base).rglob("*.rs")):
        if path in SKIP:
            continue
        old = path.read_text()
        if "components::events" not in old and "AppEvent" not in old:
            continue
        new = rewrite(old)
        if new != old:
            path.write_text(new)
            changed += 1
            print(path.relative_to(ROOT))
print(f"{changed} files rewritten", file=sys.stderr)
```

- [ ] **Step 4: Run the script and count**

```bash
python3 .superpowers/m0b-rewrite.py | tail -5
grep -rln 'AppEvent' tui/src tui/tests tui/benches --include=*.rs
```
Expected: ≈ 54–58 files rewritten; the second command lists **only** the four skipped loop files (`app/events.rs`, `app/mod.rs`, `tests/common/mod.rs`, `tests/app_loop_test.rs`) plus, if any, files whose only mention is a comment you will fix by hand in Step 5.

- [ ] **Step 5: Hand-edit the four loop files**

`tui/src/app/events.rs`:
```rust
use crate::components::events::InputEvent;
use crate::logic::message::{AppMessage, AppTx};

/// What the **App loop** awaits: a terminal-originated input, or a message from
/// the app's own tasks and components (CONTEXT.md § App shell). Messages are the
/// shared, terminal-free vocabulary; only `Input` names the terminal.
#[derive(Debug)]
pub enum AppEvent {
    Input(InputEvent),
    Message(AppMessage),
}

impl From<AppMessage> for AppEvent {
    fn from(m: AppMessage) -> Self {
        AppEvent::Message(m)
    }
}
```
`EventHandler`: `rx: mpsc::UnboundedReceiver<AppMessage>`; in `next()`:
```rust
Some(msg) = self.rx.recv() => AppEvent::Message(msg),
event = self.input.next() => event.unwrap_or(AppEvent::Message(AppMessage::Quit)),
```
in `try_next()`: `Ok(msg) => Some(AppEvent::Message(msg))`. In `decode`: `Ok(CrosstermEvent::Resize(_, _)) => Some(AppEvent::Message(AppMessage::Redraw))`. Update every test in the file: `AppEvent::Redraw` → `AppEvent::Message(AppMessage::Redraw)`, `AppEvent::Quit` → `AppEvent::Message(AppMessage::Quit)`, `events.app_sender().send(AppEvent::X)` → `.send(AppMessage::X)`, `matches!(events.next().await, AppEvent::Quit)` → `matches!(events.next().await, AppEvent::Message(AppMessage::Quit))`. No test is deleted; the module docs keep saying "`Stream<Item = AppEvent>`".

`tui/src/app/mod.rs` loop (around the `match event`): imports `crate::app::events::AppEvent` (or `events::AppEvent`), `crate::logic::message::{AppMessage, AppTx, ScreenEvent}`; arms become
```rust
AppEvent::Message(AppMessage::Quit) => { app.current_screen.on_exit(&tx).await; return Ok(()); }
AppEvent::Message(AppMessage::Redraw) => { /* unchanged comment */ }
AppEvent::Input(input) => { /* unchanged body */ }
AppEvent::Message(msg) => { /* unchanged body: handle_app_message(msg, app, &tx).await? … */ }
```
`tx.send(AppEvent::Quit)` / `AppEvent::OpenScreen(..)` inside the loop become `tx.send(AppMessage::Quit)` / `AppMessage::OpenScreen(..)`; `async fn handle_app_message(msg: AppMessage, app: &mut App, tx: &AppTx)` with `AppMessage::` arms throughout (this function is below the loop in the same file; sed it: `AppEvent::` → `AppMessage::` for the lines at/after `async fn handle_app_message`). The `AppScreen` trait (`app_screen/mod.rs`, already rewritten by the script) is now `handle_app_message(&mut self, _msg: AppMessage, _tx: &AppTx)`.

`tui/tests/common/mod.rs`: `use kimun_notes::app::events::AppEvent;` and keep `AppEvent::Input(InputEvent::Key(key))` (import `kimun_notes::components::events::InputEvent`).
`tui/tests/app_loop_test.rs`: `use kimun_notes::app::events::{AppEvent, EventHandler};` only if still needed, plus `use kimun_notes::logic::message::AppMessage;`; lines `.send(AppEvent::VaultConflict(..))` and `.send(AppEvent::open(note))` become `AppMessage::VaultConflict(..)` / `AppMessage::open(note)`.

- [ ] **Step 6: Compile until green**

```bash
cargo check -p kimun-notes --all-targets 2>&1 | grep -E '^(error|warning: unused)' | sort | uniq -c | head -40
```
Fix what remains by hand (typical: a `use super::…events…` or a macro-built path the script's regex missed, `rustfmt` line reflow of the single-line `use` statements the script emitted, an `unused import` for an `AppMessage` that only appeared in a comment). Do not reintroduce a shim.

- [ ] **Step 7: Behaviour verification**

```bash
cargo test -p kimun-notes --lib -- --list 2>/dev/null | grep ': test' | sed 's/: test//' | sed 's/.*:://' | sort > .superpowers/m0b-t2-after.txt
diff .superpowers/m0b-t2-before.txt .superpowers/m0b-t2-after.txt && echo NAMES_SAME
cargo test -p kimun-notes --lib 2>&1 | grep -E 'passed' | tail -1
cargo test -p kimun-notes --tests 2>&1 | grep -E '^test result' | diff - .superpowers/m0b-t2-int-before.txt && echo INT_SAME
cargo test -p kimun-notes --test app_loop_test 2>&1 | tail -4
cargo test -p kimun-notes --lib app::events 2>&1 | tail -4
cargo check --profile bench --workspace --all-targets
```
Expected: `NAMES_SAME`; `2453 passed, 9 ignored`; `INT_SAME` (same pass counts — only timing may differ in the lines, so if the diff is only `finished in …` compare the `N passed` numbers by hand and say so); `app_loop_test` green; the `app::events` tests green (these pin Review Focus 1 and 2); bench check clean.

- [ ] **Step 8: Prove the new module is clean and the rename left no collateral**

```bash
bash .github/scripts/check-logic-layer.sh && echo GUARD_OK
grep -rn 'crate::components\|crate::app' tui/src/logic | grep -v '^[^:]*:[0-9]*: *//' ; echo "(must be empty above)"
grep -rn '"[^"]*AppMessage[^"]*"' tui/src tui/tests | head
grep -rn 'AppEvent' tui/src tui/tests tui/benches --include=*.rs | grep -v 'src/app/\|tests/common/mod.rs\|tests/app_loop_test.rs'
```
Expected: `GUARD_OK`; first grep prints nothing; second prints nothing (no user-visible string gained the new name); third prints at most comments/docs that deliberately describe the loop-level `AppEvent` — fix any that is now wrong.

- [ ] **Step 9: fmt, clippy**

```bash
rustfmt --edition 2024 $(git diff --name-only HEAD -- '*.rs'; git ls-files --others --exclude-standard -- '*.rs')
cargo clippy -p kimun-notes --all-targets -- -D warnings
```
Expected: clean. (Only files this task touched are formatted; the script's single-line `use` lines are reflowed by rustfmt.)

---

### Task 3: `TextAction` joins the Logic layer

**Files:**
- Create: `tui/src/logic/text_action.rs`
- Modify: `tui/src/logic/mod.rs`, `tui/src/keys/action_shortcuts.rs`, `tui/src/logic/editor/markdown_edits.rs`, and the importers: `app_screen/editor_input.rs`, `app_screen/editor.rs`, `components/dialogs/help_dialog.rs`, `components/text_editor/mod.rs`, `keys/mod.rs`, `settings/config_migration.rs`

**Interfaces:**
- Produces: `crate::logic::text_action::TextAction` with unchanged derives (`Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize`), `Display`, and `TryFrom<String>`.
- Reason: M0a's final review flagged `logic/editor/markdown_edits.rs` importing `crate::keys::action_shortcuts::TextAction`, tying the Logic layer to the `keys` module (which names crossterm).

- [ ] **Step 1: Baseline** — capture test names into `.superpowers/m0b-t3-before.txt` (command in Global Constraints).

- [ ] **Step 2: Move** — cut the block from `#[derive(...)] pub enum TextAction` through the end of `impl TryFrom<String> for TextAction` (it is the tail of `keys/action_shortcuts.rs`) into `tui/src/logic/text_action.rs`, with `use serde::{Deserialize, Serialize}; use std::fmt::Display;`. Move any `#[test]` that exercises only `TextAction` Display/TryFrom with it; tests that exercise `ActionShortcuts` stay. Add `pub mod text_action;` to `logic/mod.rs`. In `action_shortcuts.rs` add `use crate::logic::text_action::TextAction;` (the `ActionShortcuts` enum still embeds it).

- [ ] **Step 3: Repoint** — `grep -rn 'action_shortcuts::TextAction\|action_shortcuts::{[^}]*TextAction' tui/src tui/tests tui/benches` and rewrite each to `crate::logic::text_action::TextAction` (`kimun_notes::logic::text_action::TextAction` in tests/benches). `markdown_edits.rs` line 16 becomes `use crate::logic::text_action::TextAction;`.

- [ ] **Step 4: Verify**

```bash
cargo test -p kimun-notes --lib -- --list 2>/dev/null | grep ': test' | sed 's/: test//' | sed 's/.*:://' | sort > .superpowers/m0b-t3-after.txt
diff .superpowers/m0b-t3-before.txt .superpowers/m0b-t3-after.txt && echo NAMES_SAME
cargo test -p kimun-notes --lib 2>&1 | grep -E 'passed' | tail -1
grep -n 'crate::keys' tui/src/logic/editor/markdown_edits.rs; echo "(must print nothing)"
bash .github/scripts/check-logic-layer.sh && echo GUARD_OK
cargo clippy -p kimun-notes --all-targets -- -D warnings
```
Expected: `NAMES_SAME`, `2453 passed, 9 ignored`, no `crate::keys` import left in `markdown_edits.rs` (the one remaining `crate::keys` hit under `logic/` is `message.rs`'s `LeaderAction`, accepted by decision 4), `GUARD_OK`, clippy clean.

---

### Task 4: Record the decision and run every gate

**Files:**
- Modify: `design/adr/0049-the-gui-is-a-sibling-frontend-over-shared-modules.md`, `design/adr/0045-the-app-loop-is-library-code-and-the-input-source-is-a-seam.md`, `CONTEXT.md`

- [ ] **Step 1: ADR-0049 §4** — replace the sentence "`AppEvent` is split so everything but `Input` is a terminal-free `AppMessage`, with its channel and background tasks (autosave, indexing, RAG, update, Ask) shared" with the shipped shape: `AppMessage` and `AppTx` live in `logic::message`; `app::events::AppEvent { Input, Message }` is the loop-level wrapper only; the channel narrowing is invisible to ADR-0045's separation of the app channel from the input stream. Under Consequences add: "`ApplyTheme` carries `Theme` into the Logic layer as plain data; splitting its ratatui helpers off is deferred. `LeaderAction` stays in `keys::leader`."

- [ ] **Step 2: ADR-0045** — add a short "Amended by ADR-0049" line under Status: the Input source still yields `AppEvent`; `AppEvent` is now `Input | Message(AppMessage)` and the app channel carries `AppMessage`. No decision in 0045 changes.

- [ ] **Step 3: CONTEXT.md** — in the **App message** entry replace "The terminal-free half of the app's event vocabulary — everything … as opposed to a terminal **Input source** event" with wording that matches the shipped type (`AppMessage`, carried on the app channel; the loop's own `AppEvent` wraps it with terminal input). Keep the entry two sentences and keep its `_Avoid_`.

- [ ] **Step 4: Full gates**

```bash
find core server tui gui -name '*.rs' -print0 | xargs -0 touch
cargo fmt --all -- --check
bash .github/scripts/check-logic-layer.sh
grep -rn --include='*.rs' -E '\bcrate::' tui/src/ropetext tui/src/server_client | grep -vE '^[^:]+:[0-9]+: *//' | grep -vE '\bcrate::(ropetext|server_client)::'
python3 .github/scripts/check-host-fs.py
cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test --workspace
cargo fmt --all -- --check
```
Expected: every command exits 0; the module-boundary grep prints nothing; `kimun-notes --lib` 2453 passed / 9 ignored, `kimun-gui` 4 passed. If `cargo fmt --all -- --check` would reformat files this plan did not touch, stop and report which. Clean up `.superpowers/m0b-*` scratch files.

---

## Self-review

- **Spec coverage:** decision 1 (shape) → Task 2; decision 2 (`Theme` as-is) → Task 2 Step 2 keeps `ApplyTheme(Box<Theme>)` and Task 4 Step 1 records it; decision 3 (keep all variants) → Task 2 Step 2 moves the enum whole; decision 4 (`LeaderAction` stays) → Task 1 only repoints its two imports; the M0a "optional tail" (`TextAction`) → Task 3. The inventory's step 5 (new tests) is covered by converting, not adding: the ADR-0045 rules already have tests in `app/events.rs` and `tests/app_loop_test.rs` (Review Focus 1–2), and the plan forbids deleting any.
- **Placeholders:** none. Moved-code steps are "cut verbatim" with text anchors because reproducing ~480 lines of enum here would only invite transcription drift; every edit that is *not* a verbatim move (imports, renames, the `AppEvent` wrapper, the rewrite script) is spelled out.
- **Type consistency:** `AppMessage`/`AppTx`/`AppEvent { Input, Message }`/`From<AppMessage> for AppEvent` are the same in Tasks 2 and 4; module paths (`logic::nav`, `logic::sort`, `logic::properties`, `logic::message`, `logic::text_action`) are the same everywhere they appear.
- **Review Focus coverage:** 1,2 → Task 2 Step 7; 3 → Task 2 Steps 1 and 8; 4 → Task 2 Step 7 (bench check) and Task 4; 5 → Task 2 Step 8.
