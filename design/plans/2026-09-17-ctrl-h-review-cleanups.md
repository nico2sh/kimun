# Ctrl-H Branch Review — Cleanups Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Apply the reuse/simplification findings from the 2026-09-17 code review of branch `ctrl_h`: drop the hand-rolled `libc` FFI for `rustix`, give `Reach` one wording, derive the F1 formatting hint from the leader tree, and remove two small duplications the review noted in passing.

**Architecture:** Behaviour-preserving refactors, each with a test that pins the behaviour before the code moves. No new modules; every change stays inside the file that owns the duplicated logic.

**Tech Stack:** Rust, ratatui + crossterm 0.29, `rustix` 1.x (`termios` feature, already compiled into the tree via crossterm). Tests: `cargo test -p kimun-notes --lib`.

**Spec:** The review findings, reproduced verbatim in each task's "Finding" block. **Prerequisite:** `design/plans/2026-09-17-ctrl-h-review-bugfixes.md` applied first — Task 1 below edits `erase_char_of`, which that plan introduces, and Task 2 edits the `unreachable_binding_notice` tail that plan reshapes.

## Global Constraints

- Follow `CLAUDE.md`: no host filesystem mutation in the TUI; `File::open` for reading is fine.
- No new crates in `Cargo.lock`. `rustix` 1.1.4 with `termios` is already a dependency of crossterm; adding it to `tui/Cargo.toml` only changes the `kimun-notes` entry.
- User-visible wording that the docs quote (`docs/content/using-kimun/cli.md` doctor sample) must not change.
- Gates before push: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test -p kimun-notes --lib`, `cargo doc --no-deps`, `python3 .github/scripts/check-host-fs.py`, `zola build` in `docs/`, bench-profile check.
- The user commits. Do not commit unless asked.

---

### Task 1: Read the erase character through `rustix`, not `libc`

**Finding:** `tui/src/app/ctrl_h.rs:178` — `tty_erase_char` adds a direct `libc` dependency plus two `unsafe` blocks and a `MaybeUninit<termios>` to call `tcgetattr`, while `rustix` 1.x with the `termios` feature is already compiled into the tree via crossterm and exposes a safe `tcgetattr` (crossterm's own `terminal/sys/unix.rs:173` uses it).

Verified in `rustix-1.1.4/src/termios/tc.rs:30`: `pub fn tcgetattr<Fd: AsFd>(fd: Fd) -> io::Result<Termios>`; `Termios::special_codes: SpecialCodes` indexable by `SpecialCodeIndex::VERASE` → `u8`.

**Files:**
- Modify: `tui/Cargo.toml:79-83`
- Modify: `tui/src/app/ctrl_h.rs` (`erase_char_of`)
- Test: `tui/src/app/ctrl_h.rs` `mod tests` (existing `a_non_tty_descriptor_has_no_erase_char` from the bugfix plan pins the error path)

**Interfaces:**
- Keeps: `fn erase_char_of(fd: std::os::fd::BorrowedFd<'_>) -> Option<u8>`.

- [ ] **Step 1: Confirm the pinning test passes before the swap**

Run: `cargo test -p kimun-notes --lib a_non_tty_descriptor_has_no_erase_char`
Expected: PASS.

- [ ] **Step 2: Swap the dependency**

In `tui/Cargo.toml`, replace the `[target.'cfg(unix)'.dependencies]` block:

```toml
# `src/app/ctrl_h.rs` only: `tcgetattr`, to read the tty's erase character.
# The Backspace-vs-Ctrl-H tie cannot be broken from the byte stream, and this
# is the one signal about which convention the terminal is set up for. rustix
# rather than libc: crossterm already compiles it with `termios`, and its
# `tcgetattr` needs no `unsafe`.
[target.'cfg(unix)'.dependencies]
rustix = { version = "1", features = ["termios"] }
```

- [ ] **Step 3: Replace the FFI body**

In `tui/src/app/ctrl_h.rs`, replace `erase_char_of`:

```rust
/// `VERASE` of one descriptor, or `None` when it is not a terminal.
#[cfg(unix)]
fn erase_char_of(fd: std::os::fd::BorrowedFd<'_>) -> Option<u8> {
    use rustix::termios::{SpecialCodeIndex, tcgetattr};
    let termios = tcgetattr(fd).ok()?;
    Some(termios.special_codes[SpecialCodeIndex::VERASE])
}
```

- [ ] **Step 4: Verify no crate was added**

Run: `cargo tree -p kimun-notes -i rustix@1.1.4 --depth 1 | head -3 && git diff --stat Cargo.lock`
Expected: `kimun-notes` now appears as a direct dependent of rustix; `Cargo.lock` diff touches only the `kimun-notes` package's `dependencies` list (`libc` out, `rustix 1.1.4` in), no new `[[package]]`.

Run: `grep -rn "libc" tui/src tui/Cargo.toml`
Expected: no matches.

- [ ] **Step 5: Run the tests and clippy**

Run: `cargo test -p kimun-notes --lib ctrl_h && cargo clippy -p kimun-notes --all-targets -- -D warnings`
Expected: all PASS, clippy clean.

---

### Task 2: One wording for a chord's fate

**Finding:** `tui/src/cli/commands/doctor.rs:91` — the `Reach` → phrase mapping is written out three times (doctor.rs, `unreachable_binding_notice` in app/mod.rs where the `Reach::Ok => continue` arm is dead by construction, and the settings test `every_default_action_keeps_a_chord_a_legacy_terminal_can_send`), and the wording has already drifted ("(not sent by this terminal)" / "is not sent by this terminal" / "is never sent").

**Files:**
- Modify: `tui/src/keys/reachability.rs:55-77` (`Reach`)
- Modify: `tui/src/cli/commands/doctor.rs` (key-bindings table)
- Modify: `tui/src/app/mod.rs` (`unreachable_binding_notice` warn loop)
- Modify: `tui/src/settings/mod.rs:1307-1327` (test)
- Test: `tui/src/keys/reachability.rs` `mod tests`

**Interfaces:**
- Produces: `impl std::fmt::Display for Reach` — the fate phrase only, no combo: `Ok` → `arrives`, `Shadowed(by)` → `arrives as {by}`, `Untransmitted` → `not sent by this terminal`. Callers prepend the combo however their line needs.

- [ ] **Step 1: Write the failing test**

In `tui/src/keys/reachability.rs` `mod tests`:

```rust
    /// Three callers print a chord's fate — doctor, the startup log line and
    /// the default-keymap invariant test — and they had three wordings. One
    /// `Display`, so the docs' doctor sample stays the wording everywhere.
    #[test]
    fn a_fate_has_one_wording() {
        assert_eq!(Reach::Ok.to_string(), "arrives");
        assert_eq!(
            Reach::Shadowed(KeyCombo::new(KeyModifiers::new(), KeyStrike::Tab)).to_string(),
            "arrives as <Tab>"
        );
        assert_eq!(Reach::Untransmitted.to_string(), "not sent by this terminal");
    }
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p kimun-notes --lib a_fate_has_one_wording`
Expected: FAIL to compile — `Reach` does not implement `Display`.

- [ ] **Step 3: Implement `Display`**

In `tui/src/keys/reachability.rs`, after `impl Reach { pub fn is_ok ... }`:

```rust
/// The fate as a phrase, without the chord — `arrives`, `arrives as <Tab>`,
/// `not sent by this terminal`. `kimun doctor`, the startup log line and the
/// settings invariant test all print it, and `docs/.../cli.md` quotes
/// doctor's output, so the words live here and nowhere else.
impl std::fmt::Display for Reach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reach::Ok => f.write_str("arrives"),
            Reach::Shadowed(by) => write!(f, "arrives as {by}"),
            Reach::Untransmitted => f.write_str("not sent by this terminal"),
        }
    }
}
```

- [ ] **Step 4: Use it at the three sites**

`tui/src/cli/commands/doctor.rs`, the `fates` closure:

```rust
                .map(|c| match reach(*c, keys) {
                    Reach::Ok => c.to_string(),
                    fate => format!("{c} ({fate})"),
                })
```

`tui/src/app/mod.rs`, the warn loop in `unreachable_binding_notice` (the `Ok => continue` arm goes; `Ok` cannot occur for a stranded action, and if it ever did "arrives" is the truth):

```rust
    for u in &stranded {
        for (combo, fate) in &u.combos {
            tracing::warn!("key binding {combo} for {}: {fate}", u.action);
        }
    }
```

Remove the now-unused `Reach` import from that function's `use` line.

`tui/src/settings/mod.rs`, `every_default_action_keeps_a_chord_a_legacy_terminal_can_send`:

```rust
            let verdicts: Vec<String> = combos
                .iter()
                .map(|c| format!("{c}: {}", reach(*c, TerminalKeys::LEGACY)))
                .collect();
```

and drop `Reach` from that test's `use` if it becomes unused.

- [ ] **Step 5: Run the tests**

Run: `cargo test -p kimun-notes --lib reachability doctor:: every_default_action_keeps_a_chord`
Expected: all PASS.

Run: `grep -n "not sent by this terminal" docs/content/using-kimun/cli.md`
Expected: the doctor sample at line ~545 still matches what doctor prints (`ctrl&, (not sent by this terminal)`).

- [ ] **Step 6: Clippy**

Run: `cargo clippy -p kimun-notes --all-targets -- -D warnings`
Expected: clean (unused-import warnings are errors here).

---

### Task 3: Derive the F1 formatting hint from the leader tree

**Finding:** `tui/src/components/dialogs/help_dialog.rs:79` — the F1 fallback row hardcodes `"{leader} t"` and `"bold / italic / strikethrough (+text)"` as a special case for `TextEditing`, while `leader_tree()` already carries that group (and `HelpDialog::cheatsheet` renders it from the tree). A user who binds only the no-op `TextEditor-Underline = ["ctrl&U"]` makes `by_category` contain `TextEditing`, so the hint vanishes and F1 lists a chord that does nothing while omitting the three that work.

**Decision:** the leader route is always the primary way to format, so the row is always listed when the gateway is bound and the tree has a group holding `TextBold`, beside any chord the user bound. This replaces the earlier "chord wins over hint" rule and its test.

**Files:**
- Modify: `tui/src/components/dialogs/help_dialog.rs:43-87` (`HelpDialog::new`), `:116-123` and `:178` (`cheatsheet` passes the tree)
- Modify: `tui/src/components/dialogs/mod.rs:96-99` (`ActiveDialog::help`), `:398` (test)
- Modify: `tui/src/app_screen/editor.rs:1118` (`OverlayOpen::Help`)
- Test: `tui/src/components/dialogs/help_dialog.rs` `mod tests`

**Interfaces:**
- Changes: `HelpDialog::new(key_bindings: &KeyBindings, tree: &LeaderNode) -> Self` and `ActiveDialog::help(key_bindings: &KeyBindings, tree: &LeaderNode) -> Self`.
- Consumes: `LeaderNode::{children, label, child}`, `LeaderNode::Leaf { action, .. }`, `LeaderAction::TextBold`, `AppSettings::leader_tree()`, `crate::keys::leader::leader_tree()`.

- [ ] **Step 1: Write the failing tests**

In `tui/src/components/dialogs/help_dialog.rs` `mod tests`, replace `f1_prefers_a_real_formatting_chord_over_the_hint` with, and add:

```rust
    /// The leader route is the primary way to format, so it is listed even
    /// beside a chord the user bound — a lone `TextEditor-Underline` chord is
    /// a no-op, and hiding the three leaves that work behind it was the bug.
    #[test]
    fn f1_lists_the_leader_route_beside_a_real_formatting_chord() {
        let mut kb = bindings_with_bold_and_quit();
        kb.batch_add()
            .with_ctrl()
            .add(KeyStrike::KeyG, ActionShortcuts::Leader);
        let dialog = HelpDialog::new(&kb, &crate::keys::leader::leader_tree());
        let labels: Vec<&str> = dialog
            .rows
            .iter()
            .filter_map(|r| match r {
                HelpRow::Binding { label, .. } => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert!(labels.contains(&"Bold"), "{labels:?}");
        assert!(
            labels.iter().any(|l| l.contains("+text")),
            "the leader route must stand beside the chord: {labels:?}"
        );
    }

    /// The row is read off the tree, so a rebound or relabelled `+text`
    /// group shows up as it really is rather than as the shipped default.
    #[test]
    fn f1_formatting_hint_follows_the_tree() {
        use crate::keys::leader::{LeaderAction, LeaderNode};
        let tree = LeaderNode::Group {
            label: "leader".into(),
            children: vec![(
                'x',
                LeaderNode::Group {
                    label: "+fmt".into(),
                    children: vec![
                        ('b', LeaderNode::Leaf { label: "bold", action: LeaderAction::TextBold }),
                        ('i', LeaderNode::Leaf { label: "italic", action: LeaderAction::TextItalic }),
                    ],
                },
            )],
        };
        let dialog = HelpDialog::new(&crate::settings::AppSettings::default().key_bindings, &tree);
        let row = dialog.rows.iter().find_map(|r| match r {
            HelpRow::Binding { keys, label } if label.contains("+fmt") => {
                Some((keys.clone(), label.clone()))
            }
            _ => None,
        });
        let (keys, label) = row.expect("the hint must be built from the tree");
        assert_eq!(keys, "ctrl&G x");
        assert_eq!(label, "bold / italic (+fmt)");
    }
```

Update the existing tests' constructor calls: `HelpDialog::new(&…)` → `HelpDialog::new(&…, &crate::keys::leader::leader_tree())` in `f1_names_the_leader_route_when_no_formatting_chord_is_bound`, `rows_contain_both_categories`, `binding_row_has_correct_keys_and_label`, `empty_keybindings_produces_no_rows`, and in `tui/src/components/dialogs/mod.rs:398`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p kimun-notes --lib help_dialog`
Expected: FAIL to compile — `new` takes one argument.

- [ ] **Step 3: Change the constructor**

In `tui/src/components/dialogs/help_dialog.rs`, `HelpDialog::new`:

```rust
    pub fn new(key_bindings: &KeyBindings, tree: &crate::keys::leader::LeaderNode) -> Self {
        use crate::keys::action_shortcuts::ActionShortcuts;
        use crate::keys::leader::{LeaderAction, LeaderNode};

        let mut by_category: BTreeMap<ShortcutCategory, Vec<(String, String)>> = BTreeMap::new();
        // ... existing loop over `entries` unchanged ...

        // Formatting carries no default chord — it lives on the leader's
        // `+text` group, because `Ctrl+I` is Tab's byte outside the kitty
        // keyboard protocol. This list is built from the binding map, so with
        // nothing bound the whole section would vanish and formatting would
        // read as removed rather than moved. Name the route, and read it off
        // the tree the cheatsheet renders from, so a rebound or relabelled
        // group is described as it is. Listed beside any chord the user
        // bound: the leader is the route that always works.
        //
        // Both conditions matter. With the gateway unbound there is no
        // `<leader> t` to reach, so there is nothing truthful to say — which
        // is why the gateway is read as an Option rather than defaulted to a
        // placeholder. And a tree with no group holding `TextBold` (an
        // override removed it) has no route to name.
        let text_group = tree.children().iter().find(|(_, node)| {
            node.children().iter().any(|(_, leaf)| {
                matches!(leaf, LeaderNode::Leaf { action: LeaderAction::TextBold, .. })
            })
        });
        if let Some(leader) = key_bindings.first_combo_for(&ActionShortcuts::Leader)
            && let Some((key, group)) = text_group
        {
            let leaves = group
                .children()
                .iter()
                .map(|(_, leaf)| leaf.label())
                .collect::<Vec<_>>()
                .join(" / ");
            by_category
                .entry(ShortcutCategory::TextEditing)
                .or_default()
                .push((format!("{leader} {key}"), format!("{leaves} ({})", group.label())));
        }

        // ... rest unchanged ...
```

In `cheatsheet`, change `let flat = Self::new(key_bindings);` to `let flat = Self::new(key_bindings, &tree);` (the `tree` local is already built above it).

- [ ] **Step 4: Thread the tree through the two callers**

`tui/src/components/dialogs/mod.rs`:

```rust
    pub fn help(
        key_bindings: &crate::keys::KeyBindings,
        tree: &crate::keys::leader::LeaderNode,
    ) -> Self {
        ActiveDialog::Help(HelpDialog::new(key_bindings, tree))
    }
```

`tui/src/app_screen/editor.rs:1118`:

```rust
            OverlayOpen::Help => Box::new(ActiveDialog::help(&s.key_bindings, &s.leader_tree())),
```

- [ ] **Step 5: Run the tests**

Run: `cargo test -p kimun-notes --lib help_dialog dialogs::`
Expected: all PASS — including `f1_names_the_leader_route_when_no_formatting_chord_is_bound`, whose assertions (`ends_with(" t")`, `starts_with("ctrl&G")`, `contains("italic")`) hold for the default tree.

- [ ] **Step 6: Clippy**

Run: `cargo clippy -p kimun-notes --all-targets -- -D warnings`
Expected: clean.

Noted, not done: `ToggleQueryPanel` (leader/rail only) is likewise absent from F1. Listing leader groups generally in F1 is a design change for a separate discussion.

---

### Task 4: `CtrlHPolicy::resolve` tests stop probing the runner's stdin

**Finding (lower priority):** `CtrlHPolicy::resolve` tests (`auto_keeps_the_chord_under_the_kitty_protocol`, `explicit_settings_ignore_the_protocol`) call `resolve()` and so perform the termios read on the test runner's stdin — the very thing `resolve_with`'s doc says it exists to avoid.

**Files:**
- Modify: `tui/src/app/ctrl_h.rs` `mod tests` (two tests)

- [ ] **Step 1: Rewrite the two tests on `resolve_with`**

```rust
    /// The kitty protocol makes the keys distinct, so `Auto` must not spend
    /// the chord — even when the tty's erase character says otherwise.
    #[test]
    fn auto_keeps_the_chord_under_the_kitty_protocol() {
        assert_eq!(
            CtrlHPolicy::resolve_with(CtrlHSetting::Auto, true, true),
            CtrlHPolicy::Chord
        );
    }

    /// Both explicit settings are obeyed on every terminal: naming one is the
    /// escape hatch for a session whose ambiguity `Auto` guessed wrong.
    #[test]
    fn explicit_settings_ignore_the_terminal() {
        for enhanced in [false, true] {
            for erase_is_bs in [false, true] {
                assert_eq!(
                    CtrlHPolicy::resolve_with(CtrlHSetting::Backspace, enhanced, erase_is_bs),
                    CtrlHPolicy::Backspace,
                    "explicit `backspace` must hold with enhanced={enhanced} erase_is_bs={erase_is_bs}"
                );
                assert_eq!(
                    CtrlHPolicy::resolve_with(CtrlHSetting::Chord, enhanced, erase_is_bs),
                    CtrlHPolicy::Chord,
                    "explicit `chord` must hold with enhanced={enhanced} erase_is_bs={erase_is_bs}"
                );
            }
        }
    }
```

- [ ] **Step 2: Run the tests**

Run: `cargo test -p kimun-notes --lib ctrl_h`
Expected: all PASS; `grep -n "CtrlHPolicy::resolve(" tui/src/app/ctrl_h.rs` matches only inside `resolve`'s own doc/body, not in `mod tests`.

---

### Task 5: One "still at its old default" predicate for the migrations

**Finding (lower priority):** `migrate_to_v7` is the fourth inline copy of the "still at old default" predicate (`map.get(&action).is_some_and(|v| v.as_slice() == [combo])`); v4, v5 and v6 each inline it too.

**Files:**
- Modify: `tui/src/settings/config_migration.rs` (`migrate_to_v4`, `_v5`, `_v6`, `_v7`; new private fn)
- Test: existing `config_migration` tests pin every branch (`v4_*`, `v5_*`, `v6_*`, `v7_*`)

**Interfaces:**
- Produces (private): `fn still_at_default(map: &HashMap<ActionShortcuts, Vec<KeyCombo>>, action: ActionShortcuts, default: KeyCombo) -> bool`.

- [ ] **Step 1: Confirm the pinning tests pass**

Run: `cargo test -p kimun-notes --lib config_migration`
Expected: all PASS.

- [ ] **Step 2: Add the helper and use it**

Add below `impl ConfigMigration { ... }` (module level):

```rust
/// Whether `action` is bound to exactly `default` and nothing else — the
/// "the user never touched this" test every keymap migration makes before it
/// moves a binding. Someone who typed the old default by hand is
/// indistinguishable from someone who inherited it; that is the accepted
/// cost of serializing defaults, and re-adding the line is how they get it
/// back.
fn still_at_default(
    map: &std::collections::HashMap<
        crate::keys::action_shortcuts::ActionShortcuts,
        Vec<crate::keys::key_combo::KeyCombo>,
    >,
    action: crate::keys::action_shortcuts::ActionShortcuts,
    default: crate::keys::key_combo::KeyCombo,
) -> bool {
    map.get(&action).is_some_and(|v| v.as_slice() == [default])
}
```

(`KeyBindings::to_hashmap()` returns exactly `HashMap<ActionShortcuts, Vec<KeyCombo>>`.)

Then:

- `migrate_to_v4`: `let follow_is_old_default = still_at_default(&map, ActionShortcuts::FollowLink, ctrl_g);`
- `migrate_to_v5`: `let settings_is_old_default = still_at_default(&map, ActionShortcuts::OpenPreferences, ctrl_p);` (the palette predicate has a different shape — `is_none_or(empty || == [..])` — and stays inline.)
- `migrate_to_v6`: `let at_old_default = still_at_default(&map, ActionShortcuts::OpenPreferences, ctrl_shift_p);`
- `migrate_to_v7`: the loop body becomes

```rust
        for (action, old_default) in retired {
            let action = ActionShortcuts::Text(action);
            if still_at_default(&map, action, old_default) {
                map.remove(&action);
            }
        }
```

and delete the sentence "Someone who typed the old default by hand … how they get it back." from `migrate_to_v7`'s doc, which now lives on the helper.

- [ ] **Step 3: Run the tests and clippy**

Run: `cargo test -p kimun-notes --lib config_migration && cargo test -p kimun-notes --test config_migration_test && cargo clippy -p kimun-notes --all-targets -- -D warnings`
Expected: all PASS, clippy clean.

---

### Task 6: Full gate run

- [ ] **Step 1: Format and lint**

Run: `cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings`
Expected: clean.

- [ ] **Step 2: Tests**

Run: `cargo test -p kimun-notes --lib && cargo test -p kimun-notes --tests`
Expected: all PASS.

- [ ] **Step 3: Docs, host-fs, bench-profile**

Run: `cargo doc --no-deps -p kimun-notes 2>&1 | grep -i warn; python3 .github/scripts/check-host-fs.py; (cd docs && zola build)`
Expected: no warnings, script exits 0, zola builds. Run the bench-profile check the way CI does.

- [ ] **Step 4: Report**

Report green gates with test counts. Do not commit.

---

## Not done, on purpose

- **v7 removes working Ctrl+B / Ctrl+S / Ctrl+U bindings silently and reverses the recorded "Ctrl-B stays Bold" decision without an ADR.** Intentional and documented in `docs/content/getting-started/troubleshooting.md`; whether it needs an ADR (and a `tracing::info!` line on migration) is the user's call — see memory `revamp-spec-deviations`.
- **`from_hashmap` last-wins on duplicate actions is invisible to `kimun doctor`** (the loser is simply absent). A doctor line for "actions in your config that lost a duplicate" is a feature, not a cleanup.
- **`Ctrl+F-key` / `Ctrl+Arrow` report `Untransmitted`** though crossterm parses their CSI modifier sequences. Predates the branch; fix with a `key.is_fkey()` arm when touched next.

## Self-review

- **Coverage:** findings 8, 9, 10 → Tasks 1, 2, 3; the two lower-priority notes the review listed → Tasks 4, 5. Remaining notes are listed above with the reason they stay.
- **Types:** `erase_char_of(BorrowedFd<'_>) -> Option<u8>` matches the bugfix plan's Task 6; `HelpDialog::new(&KeyBindings, &LeaderNode)` is used identically in Task 3's four call sites; `still_at_default` takes `&HashMap<ActionShortcuts, Vec<KeyCombo>>`.
- **Docs invariant:** Task 2's `Display` phrases reproduce doctor's current `(not sent by this terminal)` so `cli.md` needs no edit.
