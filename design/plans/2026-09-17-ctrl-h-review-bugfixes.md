# Ctrl-H Branch Review — Bugfixes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix the seven correctness findings from the 2026-09-17 code review of branch `ctrl_h` (Ctrl-H/Backspace policy, `kimun doctor`, leader-based formatting, config v7, key reachability).

**Architecture:** Every fix is local to the TUI crate. Pure logic (reachability table, notice wording, migration table) gets a unit test in its own module; screen-level behaviour (leader formatting under a find-bar claim, the parked startup flash) gets a `#[tokio::test]` against `EditorScreen` / `App` fixtures that already exist. No core changes.

**Tech Stack:** Rust, ratatui + crossterm 0.29, tokio tests. Run tests with `cargo test -p kimun-notes --lib` (the TUI test target is the lib, not the bin).

**Spec:** The review findings, reproduced verbatim in each task's "Finding" block below. Branch: `ctrl_h`. Companion plan: `design/plans/2026-09-17-ctrl-h-review-cleanups.md` (apply this plan first).

## Global Constraints

- Follow `CLAUDE.md`: no hardcoded `.md` / `/`, no host filesystem mutation in the TUI (`File::open` for reading is allowed; `.github/scripts/check-host-fs.py` enforces).
- Wording in user-facing strings and doc comments follows the existing style in these modules (full sentences, explain *why*).
- Gates before push (all must be green): `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test -p kimun-notes --lib`, `cargo doc --no-deps`, `python3 .github/scripts/check-host-fs.py`, `zola build` in `docs/`, bench-profile check (see memory `ci-gates-before-push`).
- The user commits. Tasks end at "run the tests"; do not commit unless asked.

---

### Task 1: Park the startup key warning until a screen that shows flashes

**Finding:** `tui/src/app/mod.rs:298` — `app.key_warning` is `take()`n on the first `switch_screen` regardless of target, but only `EditorScreen` handles `AppEvent::FlashMessage`. When Start routes to Browse or Onboarding first, the one-shot notice is consumed and lost.

**Files:**
- Modify: `tui/src/app/mod.rs:160-167` (doc comment on `key_warning`), `tui/src/app/mod.rs:263-312` (`switch_screen`)
- Test: `tui/src/app/mod.rs` `mod tests` (bottom of file)

**Interfaces:**
- Consumes: `App::from_settings(SharedSettings)`, `switch_screen(&mut App, &AppTx, ScreenEvent)` (private, same module), `ScreenEvent::{OpenOnboarding, OpenEditor(Arc<NoteVault>, VaultPath)}`, `crate::test_support::sys(&Path)`.
- Produces: nothing new. Behaviour: `key_warning` survives a swap to any screen other than the editor.

- [ ] **Step 1: Write the failing test**

Append to the `tests` module at the bottom of `tui/src/app/mod.rs`:

```rust
    /// The startup key warning is parked until a screen that can show it.
    /// Start can route to Onboarding or Browse before any editor exists;
    /// consuming the flash there loses the only notice the user gets.
    #[tokio::test]
    async fn the_key_warning_waits_for_a_screen_that_shows_flashes() {
        use crate::app::events::ScreenEvent;
        use kimun_core::{NoteVault, VaultConfig};
        use kimun_core::nfs::VaultPath;

        let settings = Arc::new(RwLock::new(AppSettings::default()));
        let mut app = App::from_settings(settings).await;
        app.key_warning = Some("stranded".to_string());
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        super::switch_screen(&mut app, &tx, ScreenEvent::OpenOnboarding).await;
        assert_eq!(
            app.key_warning.as_deref(),
            Some("stranded"),
            "onboarding cannot show a flash, so the warning must still be parked"
        );

        let dir = tempfile::TempDir::new().unwrap();
        let vault = Arc::new(
            NoteVault::new(VaultConfig::new(crate::test_support::sys(dir.path())))
                .await
                .unwrap(),
        );
        super::switch_screen(&mut app, &tx, ScreenEvent::OpenEditor(vault, VaultPath::root()))
            .await;
        assert!(
            app.key_warning.is_none(),
            "the editor shows flashes, so the one-shot is delivered and gone"
        );
    }
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p kimun-notes --lib the_key_warning_waits_for_a_screen_that_shows_flashes`
Expected: FAIL on the first assertion (`key_warning` is `None` after the Onboarding swap).

- [ ] **Step 3: Gate the take on the target screen**

In `switch_screen`, capture the decision before `new_screen` is moved into the `match`, and replace the take block:

```rust
async fn switch_screen(app: &mut App, tx: &AppTx, new_screen: ScreenEvent) {
    app.current_screen.on_exit(tx).await;

    // Decided before `new_screen` is consumed below. Only the editor handles
    // `FlashMessage`; every other screen drops it on the floor.
    let shows_flashes = matches!(new_screen, ScreenEvent::OpenEditor(..));

    let mut screen: Box<dyn AppScreen> = match new_screen {
        // ... unchanged ...
    };
```

and

```rust
    // `take`, not `clone`: a flash is a one-shot, and re-firing it on every
    // screen swap would turn a warning into a nag. Taken only for a screen
    // that shows flashes — Start can route through Onboarding or Browse
    // first, and handing the notice to one of those loses it for good.
    if shows_flashes && let Some(msg) = app.key_warning.take() {
        screen
            .handle_app_message(AppEvent::FlashMessage(msg), tx)
            .await;
    }
```

Update the `key_warning` field doc (`tui/src/app/mod.rs:160-167`), replacing the last sentence with:

```rust
    /// handled by the editor. `switch_screen` takes it the first time it
    /// opens an editor, so it is shown once and not re-flashed on every later
    /// screen swap (unlike `update`, which is a standing indicator and is
    /// re-seeded).
```

Also fix the now-stale sentence in the `unreachable_binding_notice` doc comment (`tui/src/app/mod.rs:322-325`): "parked on [`App::key_warning`] for `switch_screen` to deliver once" → "parked on [`App::key_warning`] for `switch_screen` to deliver once an editor is opened".

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p kimun-notes --lib the_key_warning_waits_for_a_screen_that_shows_flashes`
Expected: PASS

- [ ] **Step 5: Run the app module tests**

Run: `cargo test -p kimun-notes --lib app::`
Expected: all PASS

---

### Task 2: Windows console keys are unambiguous — say so in one place

**Finding:** `tui/src/app/mod.rs:346` — crossterm's `supports_keyboard_enhancement` is hard-coded `Ok(false)` on Windows, so `keyboard_enhanced()` is always false there and `reachability` treats the console as a legacy byte terminal, yielding a false "no usable key" flash and a false `kimun doctor` report. The console API delivers Ctrl+I / Ctrl+M / Ctrl+Shift+X as distinct events (already documented at `tui/src/app/ctrl_h.rs:183-189`).

**Files:**
- Modify: `tui/src/keys/reachability.rs:30-52` (`TerminalKeys`)
- Modify: `tui/src/app/mod.rs:344-352` (`unreachable_binding_notice`)
- Modify: `tui/src/cli/commands/doctor.rs:34-70` (`run`)
- Test: `tui/src/keys/reachability.rs` `mod tests`

**Interfaces:**
- Produces: `TerminalKeys::detected(kitty_pushed: bool, ctrl_h_is_backspace: bool) -> TerminalKeys` — the one constructor for a live session. `enhanced` is `cfg!(windows) || kitty_pushed`.

- [ ] **Step 1: Write the failing test**

In `tui/src/keys/reachability.rs` `mod tests`:

```rust
    /// The Windows console reports keys, not bytes: crossterm's
    /// `supports_keyboard_enhancement` is a hard-coded `Ok(false)` there, but
    /// Ctrl+I and Tab still arrive as different events. The session
    /// constructor is the one place that knows this.
    #[test]
    fn a_live_session_is_enhanced_on_windows_without_the_protocol() {
        let keys = TerminalKeys::detected(false, false);
        assert_eq!(keys.enhanced, cfg!(windows));
        assert!(!keys.ctrl_h_is_backspace);
        // The protocol answer is honoured everywhere.
        assert!(TerminalKeys::detected(true, true).enhanced);
        assert!(TerminalKeys::detected(true, true).ctrl_h_is_backspace);
    }
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p kimun-notes --lib a_live_session_is_enhanced_on_windows_without_the_protocol`
Expected: FAIL to compile — `detected` not found.

- [ ] **Step 3: Add the constructor**

In `impl TerminalKeys` (after `LEGACY`):

```rust
    /// The traits of a live session.
    ///
    /// `kitty_pushed` is whether the enhancement flags went out
    /// (`terminal::TerminalSession::keyboard_enhanced`). It is not the whole
    /// answer: on Windows crossterm never asks the terminal — its
    /// `supports_keyboard_enhancement` is a hard-coded `Ok(false)` — yet the
    /// console API reports keys rather than bytes, so none of the collisions
    /// this module tracks exist there (see `app::ctrl_h::tty_erase_char`).
    /// Folding that in here, rather than at each caller, keeps the startup
    /// notice and `kimun doctor` from disagreeing about the same terminal.
    pub fn detected(kitty_pushed: bool, ctrl_h_is_backspace: bool) -> Self {
        Self {
            enhanced: cfg!(windows) || kitty_pushed,
            ctrl_h_is_backspace,
        }
    }
```

- [ ] **Step 4: Use it at both call sites**

`tui/src/app/mod.rs` in `unreachable_binding_notice`, replace the struct literal:

```rust
    let keys = TerminalKeys::detected(
        session.keyboard_enhanced(),
        // `FocusSidebar`'s only default chord is `Ctrl+H`, so under the
        // rewrite it is stranded. The rule for when that is worth saying
        // lives with the policy.
        ctrl_h.loss_is_worth_reporting(setting),
    );
```

`tui/src/cli/commands/doctor.rs` in `run`, replace the struct literal:

```rust
    let keys = TerminalKeys::detected(enhanced, policy == CtrlHPolicy::Backspace);
```

and make the "kitty keyboard" line truthful on Windows — replace the `if is_tty { println!("  kitty keyboard ...` block's inner `if enhanced { .. } else { .. }` with:

```rust
        println!(
            "  kitty keyboard       {}",
            if keys.enhanced && !enhanced {
                "not needed — the Windows console reports keys, not bytes"
            } else if enhanced {
                "supported — keys arrive unambiguously"
            } else {
                "no reply — Ctrl chords share bytes with Tab, Enter and Esc"
            }
        );
```

- [ ] **Step 5: Run the tests**

Run: `cargo test -p kimun-notes --lib reachability`
Expected: all PASS (including the new one; on Linux `enhanced == false`).

- [ ] **Step 6: Clippy**

Run: `cargo clippy -p kimun-notes --all-targets -- -D warnings`
Expected: clean.

---

### Task 3: Leader formatting honours the editor claim

**Finding:** `tui/src/app_screen/editor.rs:1684` — `apply_text_from_leader` gates only on the focused panel and calls `run_op(EditorOp::ApplyText)` directly, bypassing the editor-claim filter (`editor_input.rs` `apply_claim`). The find bar lives inside the editor panel and `LeaderKey` intents always pass the claim, so `Ctrl+G t b` while typing a find pattern wraps the note's selection in `**`.

**Files:**
- Modify: `tui/src/app_screen/editor_input.rs:63-73` (`impl InputCtx`)
- Modify: `tui/src/app_screen/editor.rs:1671-1683` (`apply_text_from_leader`)
- Test: `tui/src/app_screen/editor.rs` `mod tests`

**Interfaces:**
- Produces: `InputCtx::accepts_text_action(&self) -> bool` (`pub(crate)`), the single statement of "a buffer-targeting op may run": editor active *and* no claim held. Mirrors the `EditorIntent::Op(EditorOp::ApplyText(_)) => deliver` arm in `apply_claim`.

- [ ] **Step 1: Write the failing tests**

In `tui/src/app_screen/editor.rs` `mod tests` (next to `leader_sequence_opens_drawer_view`):

```rust
    /// `<leader> t b` while the find bar holds input must not touch the note.
    /// The chord tier already loses `ApplyText` to a claim (`apply_claim`);
    /// the leader route is the only other way to formatting and has to obey
    /// the same rule, or "Bold while typing a find pattern" comes back.
    #[tokio::test]
    async fn leader_formatting_yields_to_the_find_bar() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen
            .panels
            .editor_mut()
            .unwrap()
            .set_text("plain".to_string());
        screen.run_op(EditorOp::FindInBuffer, &tx);
        assert_eq!(
            screen.panels.editor().unwrap().claim(),
            crate::app_screen::editor_input::EditorClaim::FindBar
        );

        screen.handle_input(&ctrl_key('g'), &tx);
        screen.handle_input(&chr('t'), &tx);
        screen.handle_input(&chr('b'), &tx);

        assert!(!screen.leader.is_pending());
        let text = screen.panels.editor().unwrap().get_text();
        assert!(!text.contains("**"), "the note was formatted under a claim: {text:?}");
    }

    /// The positive case, so the test above proves the guard and not a broken
    /// leader route: with no claim, `<leader> t b` inserts the bold pair.
    #[tokio::test]
    async fn leader_formatting_applies_with_the_editor_focused() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen
            .panels
            .editor_mut()
            .unwrap()
            .set_text("plain".to_string());

        screen.handle_input(&ctrl_key('g'), &tx);
        screen.handle_input(&chr('t'), &tx);
        screen.handle_input(&chr('b'), &tx);

        let text = screen.panels.editor().unwrap().get_text();
        assert!(text.contains("**"), "no bold marker was inserted: {text:?}");
    }
```

- [ ] **Step 2: Run tests to verify the first fails and the second passes**

Run: `cargo test -p kimun-notes --lib leader_formatting_`
Expected: `leader_formatting_yields_to_the_find_bar` FAILS (text contains `**`); `leader_formatting_applies_with_the_editor_focused` PASSES.

- [ ] **Step 3: State the rule once on `InputCtx`**

In `tui/src/app_screen/editor_input.rs`, inside `impl InputCtx` after `find_panel_focused`:

```rust
    /// Whether a buffer-targeting op (`EditorOp::ApplyText`) may run right
    /// now: the editor owns input *and* no editor-internal surface holds it.
    /// The same verdict `apply_claim` reaches for the chord tier; the leader
    /// route asks here instead of re-deriving it, so the two cannot drift.
    pub(crate) fn accepts_text_action(&self) -> bool {
        self.editor_active() && self.claim == EditorClaim::None
    }
```

- [ ] **Step 4: Ask it from the leader route**

In `tui/src/app_screen/editor.rs`, replace `apply_text_from_leader`:

```rust
    /// A `+text` leader leaf: apply the formatting, or say why not.
    ///
    /// One helper for the three leaves, and one rule — `InputCtx`'s, the
    /// same one the chord tier is held to by `apply_claim`. A pending leader
    /// sequence outranks a claim so the keys reach here even with the find
    /// bar open; the leaf itself still must not edit a buffer whose input
    /// belongs to the bar. The flash matters — a leader sequence that fires
    /// and does nothing visible reads as a broken binding, and this is the
    /// only route to formatting.
    fn apply_text_from_leader(&mut self, action: TextAction, tx: &AppTx) {
        if self.input_ctx(false).accepts_text_action() {
            self.run_op(EditorOp::ApplyText(action), tx);
        } else {
            self.footer
                .flash("formatting needs the editor focused".to_string(), tx);
        }
    }
```

- [ ] **Step 5: Run the tests**

Run: `cargo test -p kimun-notes --lib leader_formatting_`
Expected: both PASS.

Run: `cargo test -p kimun-notes --lib editor_input`
Expected: all PASS (no change to `classify`).

---

### Task 4: Derive legacy control bytes instead of enumerating them

**Finding:** `tui/src/keys/reachability.rs:141` — `reach()` hand-enumerates crossterm's legacy parser per `KeyStrike` and misses cases that fall into `_ => Untransmitted`: Ctrl+2 / Ctrl+Space (0x00 → `Char(' ')`+CONTROL), Ctrl+3 (0x1B → Escape), Ctrl+8 (0x7F → Backspace), Ctrl+6 (0x1E → Ctrl+6), Ctrl+- and Ctrl+/ (0x1F → Ctrl+7). These are reported as "never arrives" when they in fact fire another key.

crossterm 0.29 `event/sys/unix/parse.rs` arms, verified: `\t` → Tab, `\r` → Enter, `\x1B` → Esc, `\x7F` → Backspace, `0x01..=0x1A` → Ctrl+letter, `0x1C..=0x1F` → Ctrl+`4`..`7`, `\0` → Ctrl+Space.

**Files:**
- Modify: `tui/src/keys/reachability.rs:78-150` (`reach`) plus two new private fns
- Test: `tui/src/keys/reachability.rs` `mod tests`

**Interfaces:**
- Produces (private): `fn control_byte(key: KeyStrike) -> Option<u8>` (the ASCII control table: what byte a Ctrl chord on this key packs to) and `fn legacy_decode(byte: u8) -> (bool, KeyStrike)` (crossterm's arms: `(ctrl, key)`). `reach` becomes: pack, decode, compare.

- [ ] **Step 1: Write the failing test**

In `tui/src/keys/reachability.rs` `mod tests`:

```rust
    /// The bytes the hand-written table used to miss. Each one is a real
    /// keypress that crossterm's legacy decoder resolves to *something*, so
    /// "never arrives" was wrong — the chord fires another key.
    #[test]
    fn every_control_byte_is_accounted_for() {
        let plain = |key| KeyCombo::new(KeyModifiers::new(), key);
        // 0x00: Ctrl+2 and Ctrl+Space share a byte; crossterm names it Ctrl+Space.
        assert_eq!(reach(ctrl(KeyStrike::Space), TerminalKeys::LEGACY), Reach::Ok);
        assert_eq!(
            reach(ctrl(KeyStrike::Digit2), TerminalKeys::LEGACY),
            Reach::Shadowed(ctrl(KeyStrike::Space))
        );
        // 0x1B: Ctrl+3 is Esc, like Ctrl+[.
        assert_eq!(
            reach(ctrl(KeyStrike::Digit3), TerminalKeys::LEGACY),
            Reach::Shadowed(plain(KeyStrike::Escape))
        );
        // 0x7F: Ctrl+8 is the *other* Backspace byte — the same class of
        // shadow as the Ctrl+H bug, and it deletes a character.
        assert_eq!(
            reach(ctrl(KeyStrike::Digit8), TerminalKeys::LEGACY),
            Reach::Shadowed(plain(KeyStrike::Backspace))
        );
        // 0x1E / 0x1F: Ctrl+6 arrives as itself; Ctrl+- and Ctrl+/ as Ctrl+7.
        assert_eq!(reach(ctrl(KeyStrike::Digit6), TerminalKeys::LEGACY), Reach::Ok);
        for key in [KeyStrike::Minus, KeyStrike::Slash] {
            assert_eq!(
                reach(ctrl(key), TerminalKeys::LEGACY),
                Reach::Shadowed(ctrl(KeyStrike::Digit7)),
                "{key}"
            );
        }
        // And the keys that genuinely have no control byte stay untransmitted.
        for key in [KeyStrike::Digit0, KeyStrike::Digit1, KeyStrike::Digit9, KeyStrike::Comma, KeyStrike::Period, KeyStrike::Equal, KeyStrike::Semicolon, KeyStrike::Quote, KeyStrike::Backquote] {
            assert_eq!(reach(ctrl(key), TerminalKeys::LEGACY), Reach::Untransmitted, "{key}");
        }
    }
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p kimun-notes --lib every_control_byte_is_accounted_for`
Expected: FAIL at the `Digit2` assertion (`Untransmitted`, expected `Shadowed(ctrl&<Space>)`).

- [ ] **Step 3: Replace the match with pack + decode**

In `tui/src/keys/reachability.rs`, add above `reach`:

```rust
/// The byte a `Ctrl` chord on `key` packs to on a legacy terminal, per the
/// ASCII control table (`ascii & 0x1F`, with `0x7F` for `8`/`?`), or `None`
/// for a key most terminals send no distinct code for. Letters and the
/// punctuation that shares their column are the only keys with a byte.
fn control_byte(key: KeyStrike) -> Option<u8> {
    use KeyStrike::*;
    let byte = match key {
        // Fieldless enum declared A..Z contiguously; `key_strike.rs` relies on
        // the same ordering for the A..=Z range check below.
        k if (KeyA..=KeyZ).contains(&k) => (k as u8) - (KeyA as u8) + 0x01,
        Space | Digit2 => 0x00,
        Digit3 | BracketLeft => 0x1B,
        Digit4 | Backslash => 0x1C,
        Digit5 | BracketRight => 0x1D,
        Digit6 => 0x1E,
        Digit7 | Minus | Slash => 0x1F,
        Digit8 => 0x7F,
        _ => return None,
    };
    Some(byte)
}

/// What crossterm's legacy decoder (`event::sys::unix::parse`, 0.29) makes
/// of one control byte: `(ctrl, key)`. Mirrors its arms in order — the named
/// keys first, then the two `Ctrl` ranges — so a crossterm bump has one
/// table to re-check.
fn legacy_decode(byte: u8) -> (bool, KeyStrike) {
    use KeyStrike::*;
    match byte {
        0x09 => (false, Tab),
        0x0D => (false, Enter),
        0x1B => (false, Escape),
        0x7F => (false, Backspace),
        0x00 => (true, Space),
        0x01..=0x1A => (true, LETTERS[usize::from(byte - 0x01)]),
        0x1C..=0x1F => (true, [Digit4, Digit5, Digit6, Digit7][usize::from(byte - 0x1C)]),
        // Every byte `control_byte` can produce is matched above.
        _ => unreachable!("not a control byte: {byte:#04x}"),
    }
}

const LETTERS: [KeyStrike; 26] = {
    use KeyStrike::*;
    [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN,
        KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ]
};
```

Then in `reach`, replace everything from `// The byte carries no shift bit ...` to the end of the function with:

```rust
    // Pack the chord into its byte, decode the byte the way crossterm does,
    // and compare. The byte carries no shift bit and no Ctrl once it is
    // decoded as a named key, so a shadow keeps only Alt — the Esc prefix is
    // sent separately and survives independently.
    let Some(byte) = control_byte(combo.key) else {
        // Ctrl plus punctuation or a remaining digit: most terminals send no
        // distinct code for these at all. `Ctrl+,` is the one the default
        // keymap cares about, which is why `OpenPreferences` leads with F4.
        return Reach::Untransmitted;
    };
    let (ctrl, key) = legacy_decode(byte);
    if ctrl && key == combo.key && !combo.modifiers.is_shift() {
        return Reach::Ok;
    }
    let mut modifiers = KeyModifiers::new();
    if combo.modifiers.is_alt() {
        modifiers = modifiers.and_alt();
    }
    if ctrl {
        modifiers = modifiers.and_ctrl();
    }
    Reach::Shadowed(KeyCombo::new(modifiers, key))
```

Update the module doc's last paragraph to say the table is derived: replace "Every rule here traces to crossterm's legacy byte decoder ... and the chord is what loses." with:

```
//! Every rule here is two small tables: the ASCII control byte a chord packs
//! to (`control_byte`) and what crossterm's legacy decoder
//! (`event::sys::unix::parse`) makes of that byte (`legacy_decode`). Where it
//! resolves a byte to a named key before it reaches the `Ctrl`+letter range —
//! `\t`, `\r`, `\x1B`, `\x7F` each have their own arm — that named key is
//! what wins, and the chord is what loses.
```

- [ ] **Step 4: Run the full reachability suite**

Run: `cargo test -p kimun-notes --lib reachability`
Expected: all PASS, including the pre-existing `named_keys_win_their_bytes`, `shift_is_lost_from_a_ctrl_chord`, `the_control_digits_alias_punctuation`, `a_ctrl_alt_collision_keeps_its_esc_prefix`, `the_scan_is_silent_for_the_default_keymap`.

Run: `cargo test -p kimun-notes --lib every_default_action_keeps_a_chord_a_legacy_terminal_can_send`
Expected: PASS (no default binding uses the newly-shadowed keys).

- [ ] **Step 5: Clippy**

Run: `cargo clippy -p kimun-notes --all-targets -- -D warnings`
Expected: clean (if clippy objects to `k as u8` on the enum, replace with `LETTERS.iter().position(|l| *l == k).map(|i| i as u8 + 0x01)`).

Out of scope, noted for later: `Ctrl+F1`..`F25` and `Ctrl+Arrow` reach `Untransmitted` today but crossterm parses their CSI modifier sequences; that over-report predates this branch.

---

### Task 5: Name `ctrl_h = "auto"` as the cause when it strands `FocusSidebar`

**Finding:** `tui/src/app/mod.rs:351` — under `ctrl_h = "auto"` on a tty whose erase char is `^H`, the notice fires every launch about `FocusSidebar` (a shipped default whose only chord is Ctrl+H), contradicting the function's "only ever their own" contract, and `kimun doctor`'s advice keys on `setting == Backspace`, so under `auto` it never names `ctrl_h` as the cause.

**Decision:** keep the per-launch flash — `loss_is_worth_reporting` documents that an `auto` decision *is* news each session — but make both the flash and doctor name `ctrl_h` as the cause and the setting as the knob. The alternative (a second legacy-safe default chord for `FocusSidebar`) changes the shipped keymap and is left as a follow-up.

**Files:**
- Modify: `tui/src/app/mod.rs:314-380` (`unreachable_binding_notice` → extract pure `notice_text`)
- Modify: `tui/src/cli/commands/doctor.rs:94-112` (advice branch)
- Test: `tui/src/app/mod.rs` `mod tests`, `tui/src/keys/reachability.rs` `mod tests`, `tui/src/cli/commands/doctor.rs` `mod tests`

**Interfaces:**
- Produces: `fn notice_text(stranded: &[Unreachable], setting: CtrlHSetting, policy: CtrlHPolicy) -> String` (private to `app/mod.rs`), `fn stranded_advice(setting: CtrlHSetting, policy: CtrlHPolicy) -> &'static str` (private to `doctor.rs`).

- [ ] **Step 1: Write the failing tests**

`tui/src/keys/reachability.rs` `mod tests` — document the default-keymap behaviour under the rewrite:

```rust
    /// Under the rewrite the default keymap *does* strand one action —
    /// `FocusSidebar`, whose only chord is Ctrl+H. The scan reports it; the
    /// callers word it as a `ctrl_h` decision rather than a user mistake.
    #[test]
    fn the_rewrite_strands_exactly_focus_sidebar_in_the_default_keymap() {
        let kb = crate::settings::AppSettings::default().key_bindings;
        let keys = TerminalKeys {
            enhanced: false,
            ctrl_h_is_backspace: true,
        };
        let found = unreachable_actions(&kb, keys);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].action, ActionShortcuts::FocusSidebar);
        assert_eq!(
            found[0].combos,
            vec![(
                ctrl(KeyStrike::KeyH),
                Reach::Shadowed(KeyCombo::new(KeyModifiers::new(), KeyStrike::Backspace))
            )]
        );
    }
```

`tui/src/app/mod.rs` `mod tests`:

```rust
    /// When `auto` chose Backspace the stranded action is kimün's own
    /// default, and the flash has to say which setting did it — "run doctor"
    /// alone reads as a broken install.
    #[test]
    fn the_notice_names_ctrl_h_when_auto_chose_backspace() {
        use crate::app::ctrl_h::CtrlHPolicy;
        use crate::keys::key_combo::{KeyCombo, KeyModifiers};
        use crate::keys::key_strike::KeyStrike;
        use crate::keys::reachability::{Reach, Unreachable};
        use crate::settings::CtrlHSetting;

        let ctrl_h = KeyCombo::new(KeyModifiers::new().and_ctrl(), KeyStrike::KeyH);
        let stranded = vec![Unreachable {
            action: ActionShortcuts::FocusSidebar,
            combos: vec![(
                ctrl_h,
                Reach::Shadowed(KeyCombo::new(KeyModifiers::new(), KeyStrike::Backspace)),
            )],
        }];

        let auto = super::notice_text(&stranded, CtrlHSetting::Auto, CtrlHPolicy::Backspace);
        assert!(auto.contains("FocusSidebar"), "{auto}");
        assert!(auto.contains("ctrl_h"), "{auto}");
        assert!(auto.contains("kimun doctor"), "{auto}");

        // A stranding the rewrite had no part in keeps the plain wording.
        let theirs = super::notice_text(&stranded, CtrlHSetting::Auto, CtrlHPolicy::Chord);
        assert!(!theirs.contains("ctrl_h"), "{theirs}");
        assert!(theirs.contains("no usable key"), "{theirs}");
    }
```

`tui/src/cli/commands/doctor.rs` `mod tests`:

```rust
    /// The advice names the setting that caused the stranding whenever the
    /// policy is Backspace — under `auto` as much as under an explicit
    /// `backspace` — because the knob is the same either way.
    #[test]
    fn the_advice_names_ctrl_h_under_auto() {
        let auto = stranded_advice(CtrlHSetting::Auto, CtrlHPolicy::Backspace);
        assert!(auto.contains("ctrl_h = \"auto\""), "{auto}");
        assert!(auto.contains("ctrl_h = \"chord\""), "{auto}");

        let explicit = stranded_advice(CtrlHSetting::Backspace, CtrlHPolicy::Backspace);
        assert!(explicit.contains("ctrl_h = \"backspace\""), "{explicit}");

        let chord = stranded_advice(CtrlHSetting::Auto, CtrlHPolicy::Chord);
        assert!(chord.contains("kitty"), "{chord}");
    }
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p kimun-notes --lib the_rewrite_strands_exactly_focus_sidebar_in_the_default_keymap the_notice_names_ctrl_h_when_auto_chose_backspace the_advice_names_ctrl_h_under_auto`
Expected: reachability test PASSES already (it documents current behaviour); the other two FAIL to compile (`notice_text`, `stranded_advice` missing).

- [ ] **Step 3: Extract `notice_text` in `app/mod.rs`**

Replace the tail of `unreachable_binding_notice` (from `for u in &stranded {` to the end) with:

```rust
    for u in &stranded {
        for (combo, reach) in &u.combos {
            let fate = match reach {
                Reach::Ok => continue,
                Reach::Shadowed(by) => format!("arrives as {by}"),
                Reach::Untransmitted => "is not sent by this terminal".to_string(),
            };
            tracing::warn!("key binding {combo} for {} {fate}", u.action);
        }
    }
    Some(notice_text(&stranded, setting, ctrl_h))
}

/// The footer line for a stranded-binding scan.
///
/// Two wordings. Under a Backspace policy the rewrite is kimün's own doing —
/// `auto` read the tty's erase character, or the user set `backspace` — and
/// `FocusSidebar`, a shipped default, is the action that loses its only
/// chord. Telling that user "no usable key on this terminal" reads as a
/// broken install; naming the setting tells them what to change. Every other
/// stranding came out of their `[key_bindings]` and gets the plain line.
fn notice_text(
    stranded: &[crate::keys::reachability::Unreachable],
    setting: crate::settings::CtrlHSetting,
    policy: ctrl_h::CtrlHPolicy,
) -> String {
    let names = stranded
        .iter()
        .map(|u| u.action.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    if policy == ctrl_h::CtrlHPolicy::Backspace {
        let setting = format!("{setting:?}").to_lowercase();
        format!(
            "{names}: Ctrl+H is Backspace here (ctrl_h = \"{setting}\") — rebind or set ctrl_h; run `kimun doctor`"
        )
    } else {
        format!("{names}: no usable key on this terminal — run `kimun doctor`")
    }
}
```

Amend the `unreachable_binding_notice` doc comment's first paragraph ("Only ever their own. ...") to:

```rust
/// Their own, with one exception. The default keymap always keeps a chord
/// that survives the weakest terminal kimün supports — `settings`' invariant
/// test holds it to that — so anything found here came out of a
/// `[key_bindings]` section and is theirs to change. The exception is the
/// Ctrl-H rewrite: under a Backspace policy `FocusSidebar` loses its only
/// default chord, and the notice then names `ctrl_h` rather than the
/// terminal (see `notice_text`). That is the whole reason this reports rather
/// than silently repairing: rebinding under them is exactly the surprise
/// moving formatting to the leader was meant to avoid.
```

- [ ] **Step 4: Extract `stranded_advice` in `doctor.rs`**

Replace the `if settings.ctrl_h == CtrlHSetting::Backspace && policy == CtrlHPolicy::Backspace { ... } else { ... }` block in `run` with:

```rust
        println!("{}", stranded_advice(settings.ctrl_h, policy));
```

and add below `describe_policy`:

```rust
/// What to do about a stranded action. Keyed on the *policy*, not the
/// setting: `auto` reaches Backspace by reading the tty, and the knob to turn
/// is `ctrl_h` either way — advice that only mentioned it under an explicit
/// `backspace` would send the `auto` user off to rebind a default.
fn stranded_advice(setting: CtrlHSetting, policy: CtrlHPolicy) -> &'static str {
    match (policy, setting) {
        (CtrlHPolicy::Backspace, CtrlHSetting::Backspace) => {
            "ctrl_h = \"backspace\" gives up the Ctrl+H chord, so any action\n\
             bound only to it is listed above. Rebind those you use."
        }
        (CtrlHPolicy::Backspace, _) => {
            "ctrl_h = \"auto\" chose Backspace because the tty's erase character\n\
             is ^H, so the Ctrl+H chord is unreachable and any action bound only\n\
             to it is listed above. Set ctrl_h = \"chord\" to keep the chord (a\n\
             ^H Backspace key then cannot delete), or rebind those actions."
        }
        (CtrlHPolicy::Chord, _) => {
            "Rebind those actions, or use a terminal that speaks the kitty\n\
             keyboard protocol (Kitty, Ghostty, foot, WezTerm with\n\
             enable_kitty_keyboard = true)."
        }
    }
}
```

- [ ] **Step 5: Run the tests**

Run: `cargo test -p kimun-notes --lib notice_ doctor:: reachability`
Expected: all PASS.

- [ ] **Step 6: Update the docs sample**

`docs/content/getting-started/troubleshooting.md` — in the Ctrl+H section (around lines 55-80), add one sentence after the `ctrl_h = "backspace"` example: "Under the default `auto`, kimün picks `backspace` by itself when the tty's erase character is `^H`; the footer then says so at launch, and `FocusSidebar` needs a new key or `ctrl_h = "chord"`." Then run `cd docs && zola build` — expected: no errors.

---

### Task 6: Probe the tty crossterm actually reads from

**Finding:** `tui/src/app/ctrl_h.rs:183` — `tty_erase_char` probes `STDIN_FILENO`, but crossterm reads keys from `/dev/tty` whenever stdin is not a tty (`terminal/sys/file_descriptor.rs` `tty_fd`), so the `auto` probe silently returns `None` in exactly the launch setups (`kimun < /dev/null`, a launcher wrapper, `cmd | kimun`) where the TUI still runs interactively.

**Files:**
- Modify: `tui/src/app/ctrl_h.rs:167-192` (`tty_erase_char`)
- Test: `tui/src/app/ctrl_h.rs` `mod tests`

**Interfaces:**
- Produces (unix only): `fn erase_char_of(fd: std::os::fd::BorrowedFd<'_>) -> Option<u8>` (private), the `tcgetattr` call on one descriptor. `tty_erase_char` picks the descriptor the way crossterm does and delegates.

- [ ] **Step 1: Write the failing test**

In `tui/src/app/ctrl_h.rs` `mod tests`:

```rust
    /// The probe answers `None` for a descriptor that is not a terminal
    /// rather than reading garbage — `/dev/null` is the classic redirected
    /// stdin, and the reason the probe now looks past stdin at all.
    #[cfg(unix)]
    #[test]
    fn a_non_tty_descriptor_has_no_erase_char() {
        use std::os::fd::AsFd;
        let null = std::fs::File::open("/dev/null").unwrap();
        assert_eq!(erase_char_of(null.as_fd()), None);
    }
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p kimun-notes --lib a_non_tty_descriptor_has_no_erase_char`
Expected: FAIL to compile — `erase_char_of` not found.

- [ ] **Step 3: Split the probe from the descriptor choice**

Replace the `#[cfg(unix)] pub fn tty_erase_char` in `tui/src/app/ctrl_h.rs` with:

```rust
/// This tty's erase character, or `None` when it cannot be read (not a tty,
/// or not a platform with `termios`).
///
/// `0x08` here is the one signal available about which convention the user's
/// terminal is set up for: a `^H` Backspace key and `stty erase ^H` are halves
/// of the same old-school setup, and a terminal emulator is not obliged to
/// agree with the line discipline — so this catches the correlated case and no
/// more. Raw mode does not touch `c_cc[VERASE]`, so the answer is the same
/// before or after `enable_raw_mode`, which is what lets `kimun doctor` read
/// it outside the TUI.
///
/// Asked of the descriptor crossterm reads keys from: stdin when it is a
/// terminal, `/dev/tty` otherwise (its `tty_fd`). A launcher that redirects
/// stdin still gets an interactive TUI, and probing fd 0 there would answer
/// `None` for the very user the probe exists for.
#[cfg(unix)]
pub fn tty_erase_char() -> Option<u8> {
    use std::io::IsTerminal;
    use std::os::fd::AsFd;

    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return erase_char_of(stdin.as_fd());
    }
    let tty = std::fs::File::open("/dev/tty").ok()?;
    erase_char_of(tty.as_fd())
}

/// `c_cc[VERASE]` of one descriptor, or `None` when it is not a terminal.
#[cfg(unix)]
fn erase_char_of(fd: std::os::fd::BorrowedFd<'_>) -> Option<u8> {
    use std::os::fd::AsRawFd;

    let mut termios = std::mem::MaybeUninit::<libc::termios>::uninit();
    // SAFETY: `tcgetattr` either fills `termios` completely or returns
    // non-zero, and it borrows nothing past the call. The buffer is only read
    // on the success path, below.
    if unsafe { libc::tcgetattr(fd.as_raw_fd(), termios.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: `tcgetattr` returned 0, so the struct is initialised.
    let termios = unsafe { termios.assume_init() };
    Some(termios.c_cc[libc::VERASE])
}
```

(The cleanup plan swaps the `libc` body for `rustix`; keep `erase_char_of`'s signature.)

- [ ] **Step 4: Run the tests**

Run: `cargo test -p kimun-notes --lib ctrl_h`
Expected: all PASS.

- [ ] **Step 5: Host-fs check and clippy**

Run: `python3 .github/scripts/check-host-fs.py`
Expected: clean — `File::open` for reading is permitted in the TUI.

Run: `cargo clippy -p kimun-notes --all-targets -- -D warnings`
Expected: clean.

- [ ] **Step 6: Manual check (optional, needs a terminal)**

Run: `stty erase ^H; cargo run -p kimun-notes -- doctor < /dev/null; stty erase ^?`
Expected: doctor still prints "not read — output is redirected" (its own gate is unchanged); the TUI path is what moved. Launch `cargo run -p kimun-notes < /dev/null` with `stty erase ^H` and confirm the footer flash names `ctrl_h`.

---

### Task 7: Retire only the chords a v6 config can contain

**Finding:** `tui/src/settings/config_migration.rs:139` — `migrate_to_v7`'s `retired` table includes `Text(Link) → Ctrl+L` and `Text(ToggleHeader) → Ctrl+T`, which its own comment says never reached a serialized config. The only config those rows can match is one where the user wrote the line by hand, and the migration then deletes it — contradicting the rule that "an edited one is left alone". The rows are also untested.

**Files:**
- Modify: `tui/src/settings/config_migration.rs:120-160` (`migrate_to_v7`)
- Test: `tui/src/settings/config_migration.rs` `mod tests`

- [ ] **Step 1: Write the failing test**

In `tui/src/settings/config_migration.rs` `mod tests`, after `v7_leaves_a_customised_formatting_chord_alone`:

```rust
    /// `Link → Ctrl+L` and `ToggleHeader → Ctrl+T` were never written to a
    /// config by kimün, so a v6 file that carries one was typed by hand —
    /// and a hand-typed line is the user's to keep.
    #[test]
    fn v7_keeps_a_hand_written_link_or_header_chord() {
        use crate::keys::KeyBindings;
        use crate::keys::action_shortcuts::{ActionShortcuts, TextAction};
        use crate::keys::key_combo::{KeyCombo, KeyModifiers};
        use crate::keys::key_strike::KeyStrike;

        let ctrl = KeyModifiers::new().and_ctrl();
        let link = KeyCombo::new(ctrl, KeyStrike::KeyL);
        let header = KeyCombo::new(ctrl, KeyStrike::KeyT);
        let mut settings = AppSettings::default();
        settings.key_bindings = KeyBindings::from_hashmap(std::collections::HashMap::from([
            (ActionShortcuts::Text(TextAction::Link), vec![link]),
            (ActionShortcuts::Text(TextAction::ToggleHeader), vec![header]),
        ]));
        settings.config_version = 6;

        ConfigMigration::run(&mut settings).unwrap();
        let map = settings.key_bindings.to_hashmap();
        assert_eq!(map.get(&ActionShortcuts::Text(TextAction::Link)), Some(&vec![link]));
        assert_eq!(
            map.get(&ActionShortcuts::Text(TextAction::ToggleHeader)),
            Some(&vec![header])
        );
    }
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p kimun-notes --lib v7_keeps_a_hand_written_link_or_header_chord`
Expected: FAIL — both lookups return `None`.

- [ ] **Step 3: Drop the two rows**

In `migrate_to_v7`, delete the `Link` and `ToggleHeader` entries and their comment, so `retired` reads:

```rust
        let retired = [
            (TextAction::Bold, KeyCombo::new(ctrl, KeyStrike::KeyB)),
            (TextAction::Italic, KeyCombo::new(ctrl, KeyStrike::KeyI)),
            (TextAction::Underline, KeyCombo::new(ctrl, KeyStrike::KeyU)),
            (
                TextAction::Strikethrough,
                KeyCombo::new(ctrl, KeyStrike::KeyS),
            ),
            (
                TextAction::Image,
                KeyCombo::new(ctrl.and_shift(), KeyStrike::KeyL),
            ),
            // `Link → Ctrl+L` and `ToggleHeader → Ctrl+T` were defaults on
            // paper only: overwritten inside `default_keybindings` before it
            // was ever serialized, so no v6 file carries them. A file that
            // does was edited by hand, and is left alone like any other edit.
        ];
```

- [ ] **Step 4: Run the migration tests**

Run: `cargo test -p kimun-notes --lib config_migration`
Expected: all PASS.

Run: `cargo test -p kimun-notes --test config_migration_test`
Expected: PASS.

---

### Task 8: Full gate run

- [ ] **Step 1: Format and lint**

Run: `cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings`
Expected: clean.

- [ ] **Step 2: Tests**

Run: `cargo test -p kimun-notes --lib && cargo test -p kimun-notes --tests`
Expected: all PASS.

- [ ] **Step 3: Docs, host-fs, bench-profile**

Run: `cargo doc --no-deps -p kimun-notes 2>&1 | grep -i warn; python3 .github/scripts/check-host-fs.py; (cd docs && zola build)`
Expected: no warnings, script exits 0, zola builds. Run the bench-profile check the way CI does (see `.github/workflows`).

- [ ] **Step 4: Report**

Report green gates to the user with the test counts. Do not commit.

---

## Self-review

- **Coverage:** findings 1–7 map to Tasks 1–7. Task 5's wording route is a decision; the alternative (second default chord for `FocusSidebar`) is named but not taken.
- **Types:** `TerminalKeys::detected(bool, bool)` (Task 2) is used verbatim in Tasks 2 and 5's callers; `erase_char_of(BorrowedFd)` (Task 6) is what the cleanup plan swaps the body of; `InputCtx::accepts_text_action` (Task 3) is `pub(crate)` because `editor.rs` is a sibling module.
- **Ordering:** Task 4 rewrites `reach`; Task 5's reachability test relies on `Ctrl+H` → `Shadowed(Backspace)` which is decided *before* the byte table, unchanged. Task 2 before Task 5 so `doctor.rs` has `keys` in scope for the Windows line.
