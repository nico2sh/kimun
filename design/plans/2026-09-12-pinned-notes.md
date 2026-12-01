# Pinned Notes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let the user pin up to nine notes per vault, reorder them, and jump to pinned note N with leader `N`, or manage them in a dialog reached by leader `f p`.

**Architecture:** Core owns the pinned list as a new `nfs` module (`.kimun/pinned-notes.toml`, modelled on `saved_searches.rs`) plus `NoteVault` methods; rename/move/delete keep pins in step from inside the existing core operations. The TUI adds three leader actions (`PinnedJump(n)`, `FindPinned`, `NoteTogglePin`), one dialog (`PinnedNotesDialog`, an `ActiveDialog` variant), and a which-key/cheatsheet display collapse for the nine root digits.

**Tech Stack:** Rust, tokio, serde + toml (core), ratatui + crossterm (tui).

**Spec:** The glossary entries **Pinned note** and **Pinned notes dialog** in `CONTEXT.md` (added 2026-09-12), plus the decisions recorded in the "Decisions" section below. No separate spec file.

## Decisions (from the grilling session)

- Term: **pinned note** / verb pin, unpin. Never "favorite", "bookmark", "starred".
- Only notes are pinnable (not attachments, not directories).
- Hard cap **9**. Tenth pin refused with footer flash "already 9 pinned — unpin one first".
- **Dense list**: unpinning #2 makes old #3 the new #2. Pin appends to the end. User reorders.
- Storage: `.kimun/pinned-notes.toml` in the vault, core-owned. TOML shape: `notes = ["dir/a.md", "b.md"]` (VaultPath serializes as its string form).
- Keys: leader root digits `1`–`9` jump; `f p` opens the dialog; `m i` toggles pin on the open note. Command palette gets "find · pinned notes" and "this note · pin / unpin"; the nine jump leaves are excluded from the palette.
- Which-key root and the cheatsheet show the nine digits as **one** row `1–9 → pinned note`.
- Dialog: plain list, no query input. Digit opens that note at once. `j`/`k`/↑/↓ move, Enter opens selected, `J`/`K` move row down/up, `d`/Delete unpins, Esc closes. Every change writes immediately.
- Lifecycle: rename/move of a note rewrites its pin; directory rename rewrites pins beneath it; deleting a note (or a directory) unpins. A pin whose note is missing is **kept** and shown as "(missing)"; jumping to it flashes "pinned note not found: <path>".
- Pin bookkeeping inside rename/delete is **best-effort**: a failure to update the pin file logs a warning and never fails the note operation.
- Toggle with no note open (attachment view, Ask workspace, root path) flashes "no note open".
- Empty dialog shows "No pinned notes yet — leader m i pins the open note".

## Global Constraints

- CLAUDE.md: all filesystem ops in core live in `nfs` or `system`; never hardcode `.md` or `/` — use `VaultPath`, `PATH_SEPARATOR`, `get_clean_name()`.
- Core public API takes/returns `VaultPath` for vault-internal paths.
- TUI never touches the filesystem for this feature; everything goes through `NoteVault`.
- Every task ends green on `cargo test -p kimun_core` / `cargo test -p kimun --lib` as applicable, and `cargo clippy --all-targets -- -D warnings`.
- Commit after each task. The user commits themselves per their preference — **do not** run `git commit`; leave the tree staged-ready and report.

## File Structure

| File | Responsibility |
| --- | --- |
| `core/src/nfs/pinned_notes.rs` (new) | Read/write `.kimun/pinned-notes.toml`; pure list-edit fns (toggle, remove, move, rename rewrite); `PINNED_NOTES_CAP`. |
| `core/src/nfs/mod.rs` | `pub mod pinned_notes;` |
| `core/src/lib.rs` | `NoteVault` methods: `list_pinned_notes`, `toggle_pinned_note`, `unpin_note`, `move_pinned_note`; hooks in `delete_note`, `delete_directory`, `rename_directory`. Re-export `PinToggle`, `PINNED_NOTES_CAP`. |
| `core/src/note_rename.rs` | Hook after the filesystem move: rewrite the renamed note's pin. |
| `tui/src/keys/leader.rs` | `LeaderAction::{PinnedJump(u8), FindPinned, NoteTogglePin}`, ids, labels, `ALL`, tree entries, `LeaderNode::display_children`. |
| `tui/src/components/which_key.rs` | Render `display_children()` rows instead of raw children. |
| `tui/src/components/dialogs/help_dialog.rs` | Cheatsheet root loop uses `display_children()`. |
| `tui/src/components/command_palette.rs` | Skip `PinnedJump(_)` leaves. |
| `tui/src/components/events.rs` | `OverlayData::PinnedNotesLoaded(Vec<PinnedRow>)`. |
| `tui/src/components/dialogs/pinned_notes_dialog.rs` (new) | `PinnedNotesDialog`: load, keys, render. |
| `tui/src/components/dialogs/mod.rs` | `ActiveDialog::PinnedNotes` variant + constructor + dispatch arms. |
| `tui/src/app_screen/editor_input.rs` | `OverlayOpen::PinnedNotes`. |
| `tui/src/app_screen/editor.rs` | `build_overlay` arm; `execute_leader_action` arms for the three actions. |
| `docs/content/using-kimun/keybindings.md`, `docs/content/using-kimun/tui.md` | User docs. |

---

### Task 1: Core storage module `pinned_notes.rs` (read/write + pure edits)

**Files:**
- Create: `core/src/nfs/pinned_notes.rs`
- Modify: `core/src/nfs/mod.rs:3` (add `pub mod pinned_notes;` after `pub mod saved_searches;`)

**Interfaces:**
- Consumes: `crate::system::SystemPath`, `crate::nfs::{VaultPath, PATH_SEPARATOR}`, `crate::error::FSError`, `crate::system::sys` (tests).
- Produces:
  ```rust
  pub const PINNED_NOTES_CAP: usize = 9;
  pub enum PinToggle { Pinned { position: usize }, Unpinned, Full }
  pub async fn read_pinned_notes(workspace_path: &SystemPath) -> Result<Vec<VaultPath>, FSError>;
  pub async fn write_pinned_notes(workspace_path: &SystemPath, notes: &[VaultPath]) -> Result<(), FSError>;
  pub fn position_of(notes: &[VaultPath], path: &VaultPath) -> Option<usize>;
  pub fn toggle(notes: &mut Vec<VaultPath>, path: &VaultPath) -> PinToggle;
  pub fn remove(notes: &mut Vec<VaultPath>, path: &VaultPath) -> bool;
  pub fn move_entry(notes: &mut Vec<VaultPath>, from: usize, to: usize) -> bool;
  pub fn rewrite_note_rename(notes: &mut [VaultPath], from: &VaultPath, to: &VaultPath) -> bool;
  pub fn rewrite_directory_rename(notes: &mut [VaultPath], from: &VaultPath, to: &VaultPath) -> bool;
  pub fn remove_under_directory(notes: &mut Vec<VaultPath>, dir: &VaultPath) -> bool;
  ```
  Every `bool` means "the list changed". `position_of` is 0-based.

- [ ] **Step 1: Write the failing tests**

Create `core/src/nfs/pinned_notes.rs` with only the test module first:

```rust
//! Pinned notes: an ordered, capped list of notes the user keeps within
//! reach, persisted in the vault under `.kimun/pinned-notes.toml` so it
//! travels with the notes (same rationale as saved searches). All
//! filesystem access for it lives here per the project rule that fs ops
//! belong in `nfs`. The list edits are pure functions over a `Vec` so the
//! rules (cap, dense order, rename rewrites) are tested without a disk.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::sys;

    fn p(s: &str) -> VaultPath {
        VaultPath::new(s)
    }

    #[tokio::test]
    async fn read_missing_file_returns_empty() {
        let dir = tempfile::TempDir::new().unwrap();
        let got = read_pinned_notes(&sys(dir.path())).await.unwrap();
        assert!(got.is_empty());
    }

    #[tokio::test]
    async fn write_then_read_round_trips_in_order() {
        let dir = tempfile::TempDir::new().unwrap();
        let ws = sys(dir.path());
        let notes = vec![p("b.md"), p("dir/a.md"), p("c.md")];
        write_pinned_notes(&ws, &notes).await.unwrap();
        let got = read_pinned_notes(&ws).await.unwrap();
        assert_eq!(got, notes);
        assert!(dir.path().join(".kimun").join("pinned-notes.toml").exists());
    }

    #[test]
    fn toggle_appends_then_removes() {
        let mut notes = vec![p("a.md")];
        assert_eq!(toggle(&mut notes, &p("b.md")), PinToggle::Pinned { position: 1 });
        assert_eq!(notes, vec![p("a.md"), p("b.md")]);
        assert_eq!(toggle(&mut notes, &p("a.md")), PinToggle::Unpinned);
        assert_eq!(notes, vec![p("b.md")]);
    }

    #[test]
    fn toggle_matches_case_insensitively() {
        let mut notes = vec![p("Notes/Plan.md")];
        assert_eq!(toggle(&mut notes, &p("notes/plan.md")), PinToggle::Unpinned);
        assert!(notes.is_empty());
    }

    #[test]
    fn toggle_refuses_a_tenth_pin() {
        let mut notes: Vec<VaultPath> = (0..PINNED_NOTES_CAP)
            .map(|i| p(&format!("n{i}.md")))
            .collect();
        assert_eq!(toggle(&mut notes, &p("extra.md")), PinToggle::Full);
        assert_eq!(notes.len(), PINNED_NOTES_CAP);
        // A pinned entry can still be unpinned when full.
        assert_eq!(toggle(&mut notes, &p("n0.md")), PinToggle::Unpinned);
        assert_eq!(notes.len(), PINNED_NOTES_CAP - 1);
    }

    #[test]
    fn remove_is_dense() {
        let mut notes = vec![p("a.md"), p("b.md"), p("c.md")];
        assert!(remove(&mut notes, &p("b.md")));
        assert_eq!(notes, vec![p("a.md"), p("c.md")]);
        assert!(!remove(&mut notes, &p("zzz.md")));
    }

    #[test]
    fn move_entry_reorders_and_rejects_out_of_range() {
        let mut notes = vec![p("a.md"), p("b.md"), p("c.md")];
        assert!(move_entry(&mut notes, 2, 0));
        assert_eq!(notes, vec![p("c.md"), p("a.md"), p("b.md")]);
        assert!(move_entry(&mut notes, 0, 2));
        assert_eq!(notes, vec![p("a.md"), p("b.md"), p("c.md")]);
        assert!(!move_entry(&mut notes, 0, 3));
        assert!(!move_entry(&mut notes, 5, 0));
        assert!(!move_entry(&mut notes, 1, 1));
        assert_eq!(notes, vec![p("a.md"), p("b.md"), p("c.md")]);
    }

    #[test]
    fn position_of_is_zero_based() {
        let notes = vec![p("a.md"), p("b.md")];
        assert_eq!(position_of(&notes, &p("b.md")), Some(1));
        assert_eq!(position_of(&notes, &p("x.md")), None);
    }

    #[test]
    fn note_rename_rewrites_the_matching_entry_only() {
        let mut notes = vec![p("a.md"), p("dir/b.md")];
        assert!(rewrite_note_rename(&mut notes, &p("dir/b.md"), &p("other/c.md")));
        assert_eq!(notes, vec![p("a.md"), p("other/c.md")]);
        assert!(!rewrite_note_rename(&mut notes, &p("nope.md"), &p("x.md")));
    }

    #[test]
    fn directory_rename_rewrites_entries_beneath_it() {
        let mut notes = vec![p("proj/a.md"), p("proj/sub/b.md"), p("projx/c.md"), p("d.md")];
        assert!(rewrite_directory_rename(&mut notes, &p("proj"), &p("work")));
        assert_eq!(
            notes,
            vec![p("work/a.md"), p("work/sub/b.md"), p("projx/c.md"), p("d.md")]
        );
        assert!(!rewrite_directory_rename(&mut notes, &p("missing"), &p("x")));
    }

    #[test]
    fn remove_under_directory_drops_descendants_only() {
        let mut notes = vec![p("proj/a.md"), p("proj/sub/b.md"), p("projx/c.md")];
        assert!(remove_under_directory(&mut notes, &p("proj")));
        assert_eq!(notes, vec![p("projx/c.md")]);
        assert!(!remove_under_directory(&mut notes, &p("proj")));
    }
}
```

Add `pub mod pinned_notes;` to `core/src/nfs/mod.rs` directly after `pub mod saved_searches;`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p kimun_core pinned_notes`
Expected: compile error — `read_pinned_notes`, `toggle`, etc. not found.

- [ ] **Step 3: Write the implementation** (above the test module in the same file)

```rust
use serde::{Deserialize, Serialize};

use crate::error::FSError;
use crate::nfs::{VaultPath, PATH_SEPARATOR};
use crate::system::SystemPath;

/// The most notes a vault can pin. The cap is the feature: every pinned
/// note has a one-digit shortcut, so a tenth is refused, never unreachable.
pub const PINNED_NOTES_CAP: usize = 9;

/// What [`toggle`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinToggle {
    /// Appended; `position` is 0-based.
    Pinned { position: usize },
    Unpinned,
    /// Not pinned and the list already holds [`PINNED_NOTES_CAP`] entries.
    Full,
}

/// On-disk wrapper: `notes = ["a.md", "dir/b.md"]`.
#[derive(Debug, Default, Serialize, Deserialize)]
struct PinnedNotesFile {
    #[serde(default)]
    notes: Vec<VaultPath>,
}

fn pinned_notes_path(workspace_path: &SystemPath) -> std::path::PathBuf {
    workspace_path
        .as_path()
        .join(".kimun")
        .join("pinned-notes.toml")
}

/// Read the pinned list, in order. A vault with no file has none.
pub async fn read_pinned_notes(workspace_path: &SystemPath) -> Result<Vec<VaultPath>, FSError> {
    let path = pinned_notes_path(workspace_path);
    match tokio::fs::read_to_string(&path).await {
        Ok(body) => {
            let parsed: PinnedNotesFile =
                toml::from_str(&body).map_err(|e| FSError::SerializationError(e.to_string()))?;
            Ok(parsed.notes)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(FSError::ReadFileError(e)),
    }
}

/// Write the whole list, creating `.kimun/` if needed.
pub async fn write_pinned_notes(
    workspace_path: &SystemPath,
    notes: &[VaultPath],
) -> Result<(), FSError> {
    let path = pinned_notes_path(workspace_path);
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let file = PinnedNotesFile {
        notes: notes.to_vec(),
    };
    let body =
        toml::to_string_pretty(&file).map_err(|e| FSError::SerializationError(e.to_string()))?;
    tokio::fs::write(&path, body).await?;
    Ok(())
}

/// 0-based position of `path` in the list. The one match rule for pins:
/// component-wise, case-insensitive (`VaultPath::is_like`).
pub fn position_of(notes: &[VaultPath], path: &VaultPath) -> Option<usize> {
    notes.iter().position(|n| n.is_like(path))
}

/// Pin `path` (appending) or unpin it if already pinned. Unpinning always
/// works; pinning is refused at the cap.
pub fn toggle(notes: &mut Vec<VaultPath>, path: &VaultPath) -> PinToggle {
    if let Some(i) = position_of(notes, path) {
        notes.remove(i);
        return PinToggle::Unpinned;
    }
    if notes.len() >= PINNED_NOTES_CAP {
        return PinToggle::Full;
    }
    notes.push(path.clone());
    PinToggle::Pinned {
        position: notes.len() - 1,
    }
}

/// Remove `path` if pinned. Later entries move up (dense list).
pub fn remove(notes: &mut Vec<VaultPath>, path: &VaultPath) -> bool {
    match position_of(notes, path) {
        Some(i) => {
            notes.remove(i);
            true
        }
        None => false,
    }
}

/// Move the entry at `from` so it lands at index `to`. Out-of-range or
/// no-op moves return `false` and leave the list untouched.
pub fn move_entry(notes: &mut Vec<VaultPath>, from: usize, to: usize) -> bool {
    if from == to || from >= notes.len() || to >= notes.len() {
        return false;
    }
    let entry = notes.remove(from);
    notes.insert(to, entry);
    true
}

/// A note was renamed/moved: point its pin at the new path.
pub fn rewrite_note_rename(notes: &mut [VaultPath], from: &VaultPath, to: &VaultPath) -> bool {
    match notes.iter_mut().find(|n| n.is_like(from)) {
        Some(slot) => {
            *slot = to.clone();
            true
        }
        None => false,
    }
}

/// `"dir"` → `"dir/"` so a prefix test cannot match `dirx/`.
fn dir_prefix(dir: &VaultPath) -> String {
    let s = dir.flatten().to_string();
    if s.ends_with(PATH_SEPARATOR) {
        s
    } else {
        format!("{s}{PATH_SEPARATOR}")
    }
}

/// A directory was renamed: rewrite every pin beneath it.
pub fn rewrite_directory_rename(
    notes: &mut [VaultPath],
    from: &VaultPath,
    to: &VaultPath,
) -> bool {
    let from_prefix = dir_prefix(from);
    let to_prefix = dir_prefix(to);
    let mut changed = false;
    for slot in notes.iter_mut() {
        if let Some(rest) = slot.flatten().to_string().strip_prefix(&from_prefix) {
            *slot = VaultPath::new(format!("{to_prefix}{rest}"));
            changed = true;
        }
    }
    changed
}

/// A directory was deleted: drop every pin beneath it.
pub fn remove_under_directory(notes: &mut Vec<VaultPath>, dir: &VaultPath) -> bool {
    let prefix = dir_prefix(dir);
    let before = notes.len();
    notes.retain(|n| !n.flatten().to_string().starts_with(&prefix));
    notes.len() != before
}
```

Note: `VaultPath::new` lowercases and sanitizes, and `Display` for a relative path writes no leading separator (`core/src/nfs/vault_path.rs:641`), so the string prefix rewrite is the same trick `core/src/index/mod.rs::dir_prefix` uses.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p kimun_core pinned_notes`
Expected: 11 tests PASS.

- [ ] **Step 5: Clippy**

Run: `cargo clippy -p kimun_core --all-targets -- -D warnings`
Expected: clean.

- [ ] **Step 6: Stage**

```bash
git add core/src/nfs/pinned_notes.rs core/src/nfs/mod.rs
```
Suggested message: `feat(core): pinned-notes storage and list rules`

---

### Task 2: `NoteVault` pinned-note API

**Files:**
- Modify: `core/src/lib.rs` — re-exports near line 66; new methods right after `rename_saved_search` (ends ~line 836).
- Test: inline `#[cfg(test)]` in `core/src/lib.rs` (find the existing `mod tests` and the helper that builds a temp vault; if none fits, use the pattern below).

**Interfaces:**
- Consumes: Task 1 fns.
- Produces (on `NoteVault`):
  ```rust
  pub async fn list_pinned_notes(&self) -> Result<Vec<VaultPath>, VaultError>;
  pub async fn toggle_pinned_note(&self, path: &VaultPath) -> Result<PinToggle, VaultError>;
  pub async fn unpin_note(&self, path: &VaultPath) -> Result<bool, VaultError>;
  pub async fn move_pinned_note(&self, from: usize, to: usize) -> Result<bool, VaultError>;
  ```
  Re-exports: `pub use nfs::pinned_notes::{PinToggle, PINNED_NOTES_CAP};`

- [ ] **Step 1: Write the failing tests**

Add to `core/src/lib.rs` tests module (create a small helper if the file has none that returns a `NoteVault` on a tempdir — mirror `test_support::temp_vault` in the tui crate):

```rust
    async fn pin_vault() -> (tempfile::TempDir, NoteVault) {
        let dir = tempfile::TempDir::new().unwrap();
        let vault = NoteVault::new(VaultConfig::new(crate::system::sys(dir.path())))
            .await
            .unwrap();
        vault.validate_and_init().await.unwrap();
        (dir, vault)
    }

    #[tokio::test]
    async fn toggle_pins_then_unpins_through_the_vault() {
        let (_dir, vault) = pin_vault().await;
        let a = VaultPath::new("a.md");
        assert_eq!(
            vault.toggle_pinned_note(&a).await.unwrap(),
            PinToggle::Pinned { position: 0 }
        );
        assert_eq!(vault.list_pinned_notes().await.unwrap(), vec![a.clone()]);
        assert_eq!(vault.toggle_pinned_note(&a).await.unwrap(), PinToggle::Unpinned);
        assert!(vault.list_pinned_notes().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn toggle_refuses_past_the_cap() {
        let (_dir, vault) = pin_vault().await;
        for i in 0..PINNED_NOTES_CAP {
            vault
                .toggle_pinned_note(&VaultPath::new(format!("n{i}.md")))
                .await
                .unwrap();
        }
        assert_eq!(
            vault.toggle_pinned_note(&VaultPath::new("extra.md")).await.unwrap(),
            PinToggle::Full
        );
    }

    #[tokio::test]
    async fn unpin_and_move_persist() {
        let (_dir, vault) = pin_vault().await;
        for n in ["a.md", "b.md", "c.md"] {
            vault.toggle_pinned_note(&VaultPath::new(n)).await.unwrap();
        }
        assert!(vault.move_pinned_note(2, 0).await.unwrap());
        assert_eq!(
            vault.list_pinned_notes().await.unwrap(),
            vec![VaultPath::new("c.md"), VaultPath::new("a.md"), VaultPath::new("b.md")]
        );
        assert!(vault.unpin_note(&VaultPath::new("a.md")).await.unwrap());
        assert!(!vault.unpin_note(&VaultPath::new("a.md")).await.unwrap());
        assert_eq!(
            vault.list_pinned_notes().await.unwrap(),
            vec![VaultPath::new("c.md"), VaultPath::new("b.md")]
        );
    }
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p kimun_core pinned`
Expected: compile error — no method `toggle_pinned_note`.

- [ ] **Step 3: Implement**

In `core/src/lib.rs`, next to line 66:

```rust
pub use nfs::pinned_notes::{PinToggle, PINNED_NOTES_CAP};
```

and beside `use crate::nfs::saved_searches;` (line 91):

```rust
use crate::nfs::pinned_notes;
```

Add after `rename_saved_search`:

```rust
    // ── Pinned notes ──────────────────────────────────────────────────────

    /// The vault's pinned notes, in the user's order (at most
    /// [`PINNED_NOTES_CAP`]). A vault with no pin file has none.
    pub async fn list_pinned_notes(&self) -> Result<Vec<VaultPath>, VaultError> {
        Ok(pinned_notes::read_pinned_notes(self.workspace_path()).await?)
    }

    /// Pin `path` (appended last) or unpin it if it is already pinned.
    /// Returns [`PinToggle::Full`] — and writes nothing — when the list is at
    /// the cap and `path` is not in it.
    pub async fn toggle_pinned_note(&self, path: &VaultPath) -> Result<PinToggle, VaultError> {
        let path = path.flatten();
        let mut all = pinned_notes::read_pinned_notes(self.workspace_path()).await?;
        let outcome = pinned_notes::toggle(&mut all, &path);
        if outcome != PinToggle::Full {
            pinned_notes::write_pinned_notes(self.workspace_path(), &all).await?;
        }
        Ok(outcome)
    }

    /// Unpin `path`. `Ok(false)` when it was not pinned (nothing written).
    pub async fn unpin_note(&self, path: &VaultPath) -> Result<bool, VaultError> {
        let path = path.flatten();
        let mut all = pinned_notes::read_pinned_notes(self.workspace_path()).await?;
        let changed = pinned_notes::remove(&mut all, &path);
        if changed {
            pinned_notes::write_pinned_notes(self.workspace_path(), &all).await?;
        }
        Ok(changed)
    }

    /// Move the pin at 0-based `from` to index `to`. `Ok(false)` for an
    /// out-of-range or no-op move (nothing written).
    pub async fn move_pinned_note(&self, from: usize, to: usize) -> Result<bool, VaultError> {
        let mut all = pinned_notes::read_pinned_notes(self.workspace_path()).await?;
        let changed = pinned_notes::move_entry(&mut all, from, to);
        if changed {
            pinned_notes::write_pinned_notes(self.workspace_path(), &all).await?;
        }
        Ok(changed)
    }
```

- [ ] **Step 4: Run tests**

Run: `cargo test -p kimun_core pinned`
Expected: PASS (Task 1's 11 + these 3).

- [ ] **Step 5: Clippy + stage**

Run: `cargo clippy -p kimun_core --all-targets -- -D warnings`

```bash
git add core/src/lib.rs
```
Suggested message: `feat(core): NoteVault pinned-note API`

---

### Task 3: Keep pins in step with rename, directory rename, and delete

**Files:**
- Modify: `core/src/note_rename.rs:77-104` (`rename`), plus its test module (`Fixture` at ~276).
- Modify: `core/src/lib.rs` — `delete_note` (~1071), `delete_directory` (~1196), `rename_directory` (~1228).
- Modify: `core/src/nfs/pinned_notes.rs` — three async helpers.

**Interfaces:**
- Produces in `pinned_notes.rs`:
  ```rust
  pub async fn on_note_renamed(ws: &SystemPath, from: &VaultPath, to: &VaultPath);
  pub async fn on_directory_renamed(ws: &SystemPath, from: &VaultPath, to: &VaultPath);
  pub async fn on_note_deleted(ws: &SystemPath, path: &VaultPath);
  pub async fn on_directory_deleted(ws: &SystemPath, dir: &VaultPath);
  ```
  All four are **best-effort**: they read, apply the pure edit, write only if changed, and on any error `tracing::warn!` and return. They never fail the caller.

- [ ] **Step 1: Write the failing tests**

In `core/src/note_rename.rs` tests (uses the existing `Fixture`; `Fixture::note(path, text)` writes + indexes a note and returns its `VaultPath`):

```rust
    #[tokio::test]
    async fn rename_keeps_the_pin_on_the_note() {
        let fx = Fixture::new().await;
        let from = fx.note("old.md", "body").await;
        crate::nfs::pinned_notes::write_pinned_notes(&fx.ws, &[from.clone()])
            .await
            .unwrap();
        let to = VaultPath::new("new.md");
        NoteRename::new(&fx.index, &fx.ws, false, &fx.locks)
            .rename(&from, &to)
            .await
            .unwrap();
        let pins = crate::nfs::pinned_notes::read_pinned_notes(&fx.ws)
            .await
            .unwrap();
        assert_eq!(pins, vec![to]);
    }
```

In `core/src/lib.rs` tests (reuse `pin_vault()` from Task 2):

```rust
    #[tokio::test]
    async fn deleting_a_note_unpins_it() {
        let (_dir, vault) = pin_vault().await;
        let a = VaultPath::new("a.md");
        vault.create_note(&a, "hi").await.unwrap();
        vault.toggle_pinned_note(&a).await.unwrap();
        vault.toggle_pinned_note(&VaultPath::new("keep.md")).await.unwrap();
        vault.delete_note(&a).await.unwrap();
        assert_eq!(
            vault.list_pinned_notes().await.unwrap(),
            vec![VaultPath::new("keep.md")]
        );
    }

    #[tokio::test]
    async fn renaming_a_directory_rewrites_pins_beneath_it() {
        let (_dir, vault) = pin_vault().await;
        let inside = VaultPath::new("proj/a.md");
        vault.create_note(&inside, "hi").await.unwrap();
        vault.toggle_pinned_note(&inside).await.unwrap();
        vault
            .rename_directory(&VaultPath::new("proj"), &VaultPath::new("work"))
            .await
            .unwrap();
        assert_eq!(
            vault.list_pinned_notes().await.unwrap(),
            vec![VaultPath::new("work/a.md")]
        );
    }

    #[tokio::test]
    async fn deleting_a_directory_unpins_everything_beneath_it() {
        let (_dir, vault) = pin_vault().await;
        let inside = VaultPath::new("proj/a.md");
        vault.create_note(&inside, "hi").await.unwrap();
        vault.toggle_pinned_note(&inside).await.unwrap();
        vault.toggle_pinned_note(&VaultPath::new("keep.md")).await.unwrap();
        vault.delete_directory(&VaultPath::new("proj")).await.unwrap();
        assert_eq!(
            vault.list_pinned_notes().await.unwrap(),
            vec![VaultPath::new("keep.md")]
        );
    }
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p kimun_core pin`
Expected: the four new tests FAIL on the pin assertions (stale list); everything else passes.

- [ ] **Step 3: Implement the best-effort helpers** in `core/src/nfs/pinned_notes.rs` (below `remove_under_directory`):

```rust
/// Apply `edit` to the stored list and write it back if it changed. Pins are
/// non-critical bookkeeping beside a note operation that already succeeded,
/// so any failure is logged and swallowed — the caller's operation stands.
async fn best_effort_edit(
    workspace_path: &SystemPath,
    what: &str,
    edit: impl FnOnce(&mut Vec<VaultPath>) -> bool,
) {
    let mut all = match read_pinned_notes(workspace_path).await {
        Ok(all) => all,
        Err(e) => {
            log::warn!("pinned notes: could not read list while {what}: {e}");
            return;
        }
    };
    if !edit(&mut all) {
        return;
    }
    if let Err(e) = write_pinned_notes(workspace_path, &all).await {
        log::warn!("pinned notes: could not write list while {what}: {e}");
    }
}

/// A note was renamed or moved: keep its pin.
pub async fn on_note_renamed(workspace_path: &SystemPath, from: &VaultPath, to: &VaultPath) {
    best_effort_edit(workspace_path, "renaming a note", |all| {
        rewrite_note_rename(all, from, to)
    })
    .await;
}

/// A directory was renamed: keep every pin beneath it.
pub async fn on_directory_renamed(
    workspace_path: &SystemPath,
    from: &VaultPath,
    to: &VaultPath,
) {
    best_effort_edit(workspace_path, "renaming a directory", |all| {
        rewrite_directory_rename(all, from, to)
    })
    .await;
}

/// A note was deleted: drop its pin.
pub async fn on_note_deleted(workspace_path: &SystemPath, path: &VaultPath) {
    best_effort_edit(workspace_path, "deleting a note", |all| remove(all, path)).await;
}

/// A directory was deleted: drop every pin beneath it.
pub async fn on_directory_deleted(workspace_path: &SystemPath, dir: &VaultPath) {
    best_effort_edit(workspace_path, "deleting a directory", |all| {
        remove_under_directory(all, dir)
    })
    .await;
}
```

Core logs with the `log` crate (`log::warn!`, see `core/src/index/mod.rs:51`); `tracing` is TUI-only. Do not add a dependency.

- [ ] **Step 4: Wire the hooks**

`core/src/note_rename.rs` `rename`, directly after the `nfs::rename_note(...)` stage and before `prepared.commit()`:

```rust
        // Stage 4b: the note moved on disk — keep its pin pointing at it.
        // Best-effort: a pin-file failure never fails the rename.
        crate::nfs::pinned_notes::on_note_renamed(workspace_path, &from, &to).await;
```

`core/src/lib.rs` `delete_note`, after `nfs::delete_note(...)`:

```rust
        pinned_notes::on_note_deleted(self.workspace_path(), &path).await;
```

`delete_directory`, after `nfs::delete_directory(...)`:

```rust
        pinned_notes::on_directory_deleted(self.workspace_path(), &path).await;
```

`rename_directory`, after `nfs::rename_directory(...)` succeeds (before the index call is fine — the index step cannot roll back the fs move either):

```rust
        pinned_notes::on_directory_renamed(self.workspace_path(), &from, &to).await;
```

- [ ] **Step 5: Run tests**

Run: `cargo test -p kimun_core`
Expected: all PASS, including the four new ones.

- [ ] **Step 6: Clippy + stage**

Run: `cargo clippy -p kimun_core --all-targets -- -D warnings`

```bash
git add core/src/nfs/pinned_notes.rs core/src/lib.rs core/src/note_rename.rs
```
Suggested message: `feat(core): rename/delete keep pinned notes in step`

---

### Task 4: Leader actions, ids, tree entries, and display collapse

**Files:**
- Modify: `tui/src/keys/leader.rs` — `LeaderAction` enum (16–80), `id()` (85–143), `ALL` (146), `from_id` (203–213), `default_label` (218–267), `LeaderNode` (271–308), `leader_tree()` (313–454), tests.
- Modify: `tui/src/components/which_key.rs:91-124`.
- Modify: `tui/src/components/dialogs/help_dialog.rs` cheatsheet root loop (~lines 130–160).
- Modify: `tui/src/components/command_palette.rs:54-82`.

**Interfaces:**
- Produces:
  ```rust
  // leader.rs
  LeaderAction::PinnedJump(u8)   // 1..=9; ids "pinned.1".."pinned.9"
  LeaderAction::FindPinned       // id "find.pinned"
  LeaderAction::NoteTogglePin    // id "this.toggle-pin"
  pub struct DisplayChild { pub keys: String, pub label: String, pub is_group: bool }
  impl LeaderNode { pub fn display_children(&self) -> Vec<DisplayChild> }
  ```

- [ ] **Step 1: Write the failing tests** in `tui/src/keys/leader.rs` tests module:

```rust
    #[test]
    fn root_digits_jump_to_pinned_notes() {
        let mut e = LeaderEngine::new();
        for n in 1..=9u8 {
            e.start();
            let key = char::from(b'0' + n);
            assert_eq!(e.feed(key), LeaderOutcome::Fired(LeaderAction::PinnedJump(n)));
        }
        e.start();
        e.feed('f');
        assert_eq!(e.feed('p'), LeaderOutcome::Fired(LeaderAction::FindPinned));
        e.start();
        e.feed('m');
        assert_eq!(e.feed('i'), LeaderOutcome::Fired(LeaderAction::NoteTogglePin));
    }

    #[test]
    fn pinned_ids_round_trip() {
        assert_eq!(LeaderAction::PinnedJump(3).id(), "pinned.3");
        assert_eq!(LeaderAction::from_id("pinned.9"), Some(LeaderAction::PinnedJump(9)));
        assert_eq!(LeaderAction::from_id("pinned.0"), None);
        assert_eq!(LeaderAction::from_id("find.pinned"), Some(LeaderAction::FindPinned));
        assert_eq!(
            LeaderAction::from_id("this.toggle-pin"),
            Some(LeaderAction::NoteTogglePin)
        );
    }

    #[test]
    fn display_children_collapse_the_digit_run() {
        let tree = leader_tree();
        let rows = tree.display_children();
        let digits: Vec<&DisplayChild> = rows.iter().filter(|r| r.keys == "1–9").collect();
        assert_eq!(digits.len(), 1, "nine digit leaves collapse to one row");
        assert_eq!(digits[0].label, "pinned note");
        assert!(!digits[0].is_group);
        assert!(!rows.iter().any(|r| r.keys == "2"), "no per-digit rows");
        // Non-digit rows are untouched.
        assert!(rows.iter().any(|r| r.keys == "f" && r.is_group));
        assert!(rows.iter().any(|r| r.keys == "p" && !r.is_group));
        // A group without the run passes through one row per child.
        let find = tree.child('f').unwrap();
        assert_eq!(find.display_children().len(), find.children().len());
    }
```

Also update the existing `tree_matches_spec_groups` expectation to the new root order:

```rust
        vec!['f', 'n', 'l', 'o', 'g', 'v', 'w', 'm', 'a', 'p', 'q', '?', '1', '2', '3', '4', '5', '6', '7', '8', '9']
```

In `tui/src/components/command_palette.rs` tests, extend `entries_cover_every_leader_leaf`:

```rust
        assert!(
            !entries.iter().any(|e| matches!(e.action, LeaderAction::PinnedJump(_))),
            "the nine jump leaves stay out of the palette"
        );
        assert!(entries.iter().any(|e| e.action == LeaderAction::FindPinned));
        assert!(entries.iter().any(|e| e.action == LeaderAction::NoteTogglePin));
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p kimun --lib keys::leader`
Expected: compile error — no variant `PinnedJump`.

- [ ] **Step 3: Implement in `leader.rs`**

Enum — add after `NoteYankPath` (keep the `Copy, Clone, PartialEq, Eq, Debug` derives as they are):

```rust
    /// Jump to pinned note N (1..=9); leader root digits.
    PinnedJump(u8),
    /// Open the pinned-notes dialog (`f p`).
    FindPinned,
    /// Pin or unpin the open note (`m i`).
    NoteTogglePin,
```

`id()` — `PinnedJump` needs a `&'static str`; add nine literal arms:

```rust
            LeaderAction::PinnedJump(1) => "pinned.1",
            LeaderAction::PinnedJump(2) => "pinned.2",
            LeaderAction::PinnedJump(3) => "pinned.3",
            LeaderAction::PinnedJump(4) => "pinned.4",
            LeaderAction::PinnedJump(5) => "pinned.5",
            LeaderAction::PinnedJump(6) => "pinned.6",
            LeaderAction::PinnedJump(7) => "pinned.7",
            LeaderAction::PinnedJump(8) => "pinned.8",
            LeaderAction::PinnedJump(9) => "pinned.9",
            LeaderAction::PinnedJump(_) => "pinned.invalid",
            LeaderAction::FindPinned => "find.pinned",
            LeaderAction::NoteTogglePin => "this.toggle-pin",
```

`ALL` — bump the array length from 52 to 63 and append:

```rust
        LeaderAction::PinnedJump(1),
        LeaderAction::PinnedJump(2),
        LeaderAction::PinnedJump(3),
        LeaderAction::PinnedJump(4),
        LeaderAction::PinnedJump(5),
        LeaderAction::PinnedJump(6),
        LeaderAction::PinnedJump(7),
        LeaderAction::PinnedJump(8),
        LeaderAction::PinnedJump(9),
        LeaderAction::FindPinned,
        LeaderAction::NoteTogglePin,
```

`from_id` needs nothing extra — it searches `ALL` by `id()`; `"pinned.0"` is not in `ALL`, so it returns `None`.

`default_label`:

```rust
            LeaderAction::PinnedJump(_) => "pinned note",
            LeaderAction::FindPinned => "pinned notes",
            LeaderAction::NoteTogglePin => "pin / unpin",
```

Tree — in `+find` after `('h', leaf("headings", A::FindHeadings)),`:

```rust
                        ('p', leaf("pinned notes", A::FindPinned)),
```

in `+this note` after `('y', leaf("yank note path", A::NoteYankPath)),`:

```rust
                        ('i', leaf("pin / unpin", A::NoteTogglePin)),
```

at the root after `('?', leaf("help / cheatsheet", A::Help)),`:

```rust
            ('1', leaf("pinned note 1", A::PinnedJump(1))),
            ('2', leaf("pinned note 2", A::PinnedJump(2))),
            ('3', leaf("pinned note 3", A::PinnedJump(3))),
            ('4', leaf("pinned note 4", A::PinnedJump(4))),
            ('5', leaf("pinned note 5", A::PinnedJump(5))),
            ('6', leaf("pinned note 6", A::PinnedJump(6))),
            ('7', leaf("pinned note 7", A::PinnedJump(7))),
            ('8', leaf("pinned note 8", A::PinnedJump(8))),
            ('9', leaf("pinned note 9", A::PinnedJump(9))),
```

Update the doc comment above `leader_tree()`: "Group letters: f n l o g v w m a, plus `p` `q` `?` and the digits `1`–`9` (pinned-note jumps)."

`LeaderNode` — add after `children()`:

```rust
/// One row of a which-key panel or cheatsheet. Usually one child; the nine
/// pinned-note digit leaves collapse into a single `1–9` row so the root
/// stays readable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayChild {
    pub keys: String,
    pub label: String,
    pub is_group: bool,
}

impl LeaderNode {
    /// The rows a which-key panel or cheatsheet shows for this node's
    /// children: one per child, except that a run of consecutive
    /// [`LeaderAction::PinnedJump`] leaves becomes one `1–9 → pinned note`
    /// row. The engine still accepts each digit separately.
    pub fn display_children(&self) -> Vec<DisplayChild> {
        let mut rows = Vec::new();
        let mut in_pinned_run = false;
        for (key, child) in self.children() {
            let is_pinned_jump =
                matches!(child, LeaderNode::Leaf { action: LeaderAction::PinnedJump(_), .. });
            if is_pinned_jump {
                if !in_pinned_run {
                    rows.push(DisplayChild {
                        keys: "1–9".to_string(),
                        label: "pinned note".to_string(),
                        is_group: false,
                    });
                    in_pinned_run = true;
                }
                continue;
            }
            in_pinned_run = false;
            rows.push(DisplayChild {
                keys: key.to_string(),
                label: child.label().to_string(),
                is_group: matches!(child, LeaderNode::Group { .. }),
            });
        }
        rows
    }
}
```

- [ ] **Step 4: Which-key uses the display rows** — `tui/src/components/which_key.rs` body loop (lines 91–124). Replace `let children = node.children();` with `let children = node.display_children();`, iterate `for (i, row) in children.iter().enumerate()`, and swap the three uses inside:

```rust
        let target_style = if row.is_group {
            Style::default().fg(theme.aqua.to_ratatui())
        } else {
            Style::default().fg(theme.fg.to_ratatui())
        };
        ...
                Span::styled(format!(" {}", row.keys), keycap),
                arrow.clone(),
                Span::styled(row.label.clone(), target_style),
```

- [ ] **Step 5: Cheatsheet root loop** — `help_dialog.rs::cheatsheet`. The root `for (key, child) in tree.children()` loop is what would print nine rows. Change only its `Leaf` arm handling by iterating display rows for the root level:

```rust
        for row in tree.display_children() {
            if row.is_group {
                // Group: find the child node by its single key and walk it.
                let key = row.keys.chars().next().expect("group keys are one char");
                let child = tree.child(key).expect("display row names a real child");
                rows.push(HelpRow::Blank);
                rows.push(HelpRow::Header(format!("{gateway} {key}  {}", row.label)));
                rows.push(HelpRow::Separator);
                walk(child, &format!("{gateway} {key}"), &mut rows);
            } else {
                rows.push(HelpRow::Blank);
                rows.push(HelpRow::Binding {
                    keys: format!("{gateway} {}", row.keys),
                    label: row.label,
                });
            }
        }
```

`LeaderNode::child` is currently private (`fn child`); make it `pub fn child`.

- [ ] **Step 6: Palette skips the jump leaves** — `command_palette.rs::command_entries`, add an arm before the generic `Leaf` arm:

```rust
                LeaderNode::Leaf { action: LeaderAction::PinnedJump(_), .. } => {}
```

- [ ] **Step 7: Run tests**

Run: `cargo test -p kimun --lib keys::leader && cargo test -p kimun --lib command_palette && cargo test -p kimun --lib help_dialog && cargo test -p kimun --lib which_key`
Expected: PASS. `every_tree_leaf_is_id_addressable` and `action_ids_round_trip` prove the `ALL` entries; the existing `entries_cover_every_leader_leaf` still passes.

- [ ] **Step 8: Clippy + stage**

Run: `cargo clippy -p kimun --all-targets -- -D warnings`

```bash
git add tui/src/keys/leader.rs tui/src/components/which_key.rs tui/src/components/dialogs/help_dialog.rs tui/src/components/command_palette.rs
```
Suggested message: `feat(tui): leader actions for pinned notes, digit row collapse`

---

### Task 5: `PinnedNotesDialog`

**Files:**
- Create: `tui/src/components/dialogs/pinned_notes_dialog.rs`
- Modify: `tui/src/components/events.rs:253-268` (`OverlayData`)
- Modify: `tui/src/components/dialogs/mod.rs` — `pub mod`, `ActiveDialog::PinnedNotes`, `set_error` arm, constructor, `handle_data` arm, `handle_input`/`render` dispatch arms.

**Interfaces:**
- Consumes: `NoteVault::{list_pinned_notes, unpin_note, move_pinned_note, exists}`, `AppEvent::{OpenPath, CloseOverlay, FlashMessage, OverlayData}`, `modal_chrome`, `fixed_centered_rect`.
- Produces:
  ```rust
  // events.rs
  pub struct PinnedRow { pub path: VaultPath, pub missing: bool }
  OverlayData::PinnedNotesLoaded(Vec<PinnedRow>)
  // pinned_notes_dialog.rs
  pub struct PinnedNotesDialog { .. }
  impl PinnedNotesDialog {
      pub fn new(vault: Arc<NoteVault>, tx: &AppTx) -> Self;   // spawns the first load
      pub fn set_rows(&mut self, rows: Vec<PinnedRow>);
      pub fn handle_key(&mut self, key: KeyEvent, tx: &AppTx) -> EventState;
      pub fn spawn_load(vault: Arc<NoteVault>, tx: &AppTx);     // static: list + exists checks → OverlayData
  }
  impl Component for PinnedNotesDialog { handle_input, render }
  // dialogs/mod.rs
  ActiveDialog::PinnedNotes(PinnedNotesDialog)
  ActiveDialog::pinned_notes(vault: Arc<NoteVault>, tx: &AppTx) -> Self
  ```

- [ ] **Step 1: Add the event type** in `tui/src/components/events.rs`, above `pub enum OverlayData`:

```rust
/// One row of the pinned-notes dialog: the pin and whether its note is
/// currently on disk (a pin is kept, and shown as missing, when it is not).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedRow {
    pub path: VaultPath,
    pub missing: bool,
}
```

and a variant after `SavedSearchNamesLoaded`:

```rust
    /// Pinned-notes dialog: the list (with existence flags) has loaded or
    /// reloaded after an edit.
    PinnedNotesLoaded(Vec<PinnedRow>),
```

- [ ] **Step 2: Write the failing tests** — `tui/src/components/dialogs/pinned_notes_dialog.rs` test module (dialog tests drive `handle_key` with a channel and inspect events, like `sort_dialog.rs`):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::events::AppEvent;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use tokio::sync::mpsc::unbounded_channel;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::from(code)
    }

    fn shift(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT)
    }

    fn row(path: &str, missing: bool) -> PinnedRow {
        PinnedRow {
            path: VaultPath::new(path),
            missing,
        }
    }

    async fn dialog_with(rows: Vec<PinnedRow>) -> (PinnedNotesDialog, Arc<NoteVault>) {
        let vault = crate::test_support::temp_vault("pinned-dialog").await;
        vault.validate_and_init().await.unwrap();
        let (tx, _rx) = unbounded_channel();
        let mut d = PinnedNotesDialog::new(vault.clone(), &tx);
        d.set_rows(rows);
        (d, vault)
    }

    fn drain(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>) -> Vec<AppEvent> {
        let mut out = Vec::new();
        while let Ok(e) = rx.try_recv() {
            out.push(e);
        }
        out
    }

    #[tokio::test]
    async fn digit_opens_that_note_and_closes() {
        let (mut d, _) = dialog_with(vec![row("a.md", false), row("b.md", false)]).await;
        let (tx, mut rx) = unbounded_channel();
        d.handle_key(key(KeyCode::Char('2')), &tx);
        let events = drain(&mut rx);
        assert!(matches!(
            &events[0],
            AppEvent::OpenPath { path, emphasis: None } if *path == VaultPath::new("b.md")
        ));
        assert!(matches!(events[1], AppEvent::CloseOverlay));
    }

    #[tokio::test]
    async fn digit_past_the_end_flashes() {
        let (mut d, _) = dialog_with(vec![row("a.md", false)]).await;
        let (tx, mut rx) = unbounded_channel();
        d.handle_key(key(KeyCode::Char('5')), &tx);
        let events = drain(&mut rx);
        assert!(matches!(&events[0], AppEvent::FlashMessage(m) if m == "no pinned note 5"));
        assert!(!events.iter().any(|e| matches!(e, AppEvent::CloseOverlay)));
    }

    #[tokio::test]
    async fn missing_note_flashes_instead_of_opening() {
        let (mut d, _) = dialog_with(vec![row("gone.md", true)]).await;
        let (tx, mut rx) = unbounded_channel();
        d.handle_key(key(KeyCode::Enter), &tx);
        let events = drain(&mut rx);
        assert!(matches!(
            &events[0],
            AppEvent::FlashMessage(m) if m == "pinned note not found: gone.md"
        ));
        assert!(!events.iter().any(|e| matches!(e, AppEvent::OpenPath { .. })));
    }

    #[tokio::test]
    async fn j_k_move_the_cursor_within_bounds() {
        let (mut d, _) = dialog_with(vec![row("a.md", false), row("b.md", false)]).await;
        let (tx, _rx) = unbounded_channel();
        assert_eq!(d.selected, 0);
        d.handle_key(key(KeyCode::Char('j')), &tx);
        assert_eq!(d.selected, 1);
        d.handle_key(key(KeyCode::Down), &tx);
        assert_eq!(d.selected, 1, "clamped at the last row");
        d.handle_key(key(KeyCode::Char('k')), &tx);
        d.handle_key(key(KeyCode::Up), &tx);
        assert_eq!(d.selected, 0, "clamped at the first row");
    }

    #[tokio::test]
    async fn esc_closes_without_opening() {
        let (mut d, _) = dialog_with(vec![row("a.md", false)]).await;
        let (tx, mut rx) = unbounded_channel();
        d.handle_key(key(KeyCode::Esc), &tx);
        let events = drain(&mut rx);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0], AppEvent::CloseOverlay));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn shift_j_moves_the_row_down_and_reloads() {
        let (mut d, vault) = dialog_with(Vec::new()).await;
        for n in ["a.md", "b.md"] {
            vault.toggle_pinned_note(&VaultPath::new(n)).await.unwrap();
        }
        d.set_rows(vec![row("a.md", true), row("b.md", true)]);
        let (tx, mut rx) = unbounded_channel();
        d.handle_key(shift('J'), &tx);
        // The move + reload run on a spawned task; wait for the reload event.
        let loaded = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if let Some(AppEvent::OverlayData(OverlayData::PinnedNotesLoaded(rows))) =
                    rx.recv().await
                {
                    break rows;
                }
            }
        })
        .await
        .expect("reload event");
        assert_eq!(
            loaded.iter().map(|r| r.path.clone()).collect::<Vec<_>>(),
            vec![VaultPath::new("b.md"), VaultPath::new("a.md")]
        );
        assert_eq!(
            vault.list_pinned_notes().await.unwrap(),
            vec![VaultPath::new("b.md"), VaultPath::new("a.md")]
        );
        d.set_rows(loaded);
        assert_eq!(d.selected, 1, "the cursor follows the moved row");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn d_unpins_the_selected_row_and_reloads() {
        let (mut d, vault) = dialog_with(Vec::new()).await;
        for n in ["a.md", "b.md"] {
            vault.toggle_pinned_note(&VaultPath::new(n)).await.unwrap();
        }
        d.set_rows(vec![row("a.md", true), row("b.md", true)]);
        let (tx, mut rx) = unbounded_channel();
        d.handle_key(key(KeyCode::Char('d')), &tx);
        let loaded = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if let Some(AppEvent::OverlayData(OverlayData::PinnedNotesLoaded(rows))) =
                    rx.recv().await
                {
                    break rows;
                }
            }
        })
        .await
        .expect("reload event");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].path, VaultPath::new("b.md"));
        assert_eq!(vault.list_pinned_notes().await.unwrap(), vec![VaultPath::new("b.md")]);
    }

    #[tokio::test]
    async fn set_rows_clamps_the_cursor() {
        let (mut d, _) = dialog_with(vec![row("a.md", false), row("b.md", false)]).await;
        d.selected = 1;
        d.set_rows(vec![row("a.md", false)]);
        assert_eq!(d.selected, 0);
        d.set_rows(Vec::new());
        assert_eq!(d.selected, 0);
    }
}
```

- [ ] **Step 3: Run tests to verify they fail**

Run: `cargo test -p kimun --lib pinned_notes_dialog`
Expected: compile error (module/struct missing).

- [ ] **Step 4: Implement the dialog** (top of the same file):

```rust
//! The pinned-notes dialog: the vault's pinned notes by number, and where
//! they are managed. A digit opens that note at once (no query input — nine
//! rows never need filtering); `j`/`k`/↑/↓ move, Enter opens the selected
//! row, `J`/`K` move it down/up, `d`/Delete unpins it, Esc closes. Every
//! change is written as it is made and the list reloads through
//! [`OverlayData::PinnedNotesLoaded`]; there is no commit or cancel step.
//! A pin whose note is missing on disk is kept, drawn dimmed with
//! "(missing)", and refuses to open with a flash.

use std::sync::Arc;

use kimun_core::nfs::VaultPath;
use kimun_core::NoteVault;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Paragraph;

use crate::components::event_state::EventState;
use crate::components::events::{AppEvent, AppTx, InputEvent, OverlayData, PinnedRow};
use crate::components::panel::{ModalSpec, modal_chrome};
use crate::settings::themes::Theme;

const OUTER_WIDTH: u16 = 60;
/// Body rows: the cap, so the popup never resizes as pins come and go.
const BODY_ROWS: u16 = kimun_core::PINNED_NOTES_CAP as u16;

pub struct PinnedNotesDialog {
    vault: Arc<NoteVault>,
    rows: Vec<PinnedRow>,
    /// Cursor row; always `< rows.len()` unless the list is empty.
    pub(crate) selected: usize,
    /// `false` until the first load lands, so an empty vault is not drawn
    /// as "no pinned notes" for the frame before the read completes.
    loaded: bool,
}

impl PinnedNotesDialog {
    /// Build the dialog and kick off the first load.
    pub fn new(vault: Arc<NoteVault>, tx: &AppTx) -> Self {
        Self::spawn_load(vault.clone(), tx);
        Self {
            vault,
            rows: Vec::new(),
            selected: 0,
            loaded: false,
        }
    }

    /// Read the list and check each note's existence, then deliver it as
    /// [`OverlayData::PinnedNotesLoaded`]. Used for the first load and
    /// after every edit; the overlay host drops the event if the dialog
    /// has closed meanwhile.
    pub fn spawn_load(vault: Arc<NoteVault>, tx: &AppTx) {
        let tx = tx.clone();
        tokio::spawn(async move {
            let paths = match vault.list_pinned_notes().await {
                Ok(paths) => paths,
                Err(e) => {
                    tracing::warn!("failed to load pinned notes: {e}");
                    tx.send(AppEvent::OverlayData(OverlayData::Error(format!(
                        "could not read pinned notes: {e}"
                    ))))
                    .ok();
                    return;
                }
            };
            let mut rows = Vec::with_capacity(paths.len());
            for path in paths {
                let missing = !vault.exists(&path).await;
                rows.push(PinnedRow { path, missing });
            }
            tx.send(AppEvent::OverlayData(OverlayData::PinnedNotesLoaded(rows)))
                .ok();
        });
    }

    /// Replace the rows (a load landed). The cursor is clamped so it never
    /// points past the end after an unpin.
    pub fn set_rows(&mut self, rows: Vec<PinnedRow>) {
        self.rows = rows;
        self.loaded = true;
        if self.rows.is_empty() {
            self.selected = 0;
        } else {
            self.selected = self.selected.min(self.rows.len() - 1);
        }
    }

    /// Open the row at `index` (0-based): OpenPath + close, or a flash when
    /// there is no such pin or its note is missing.
    fn open_row(&self, index: usize, tx: &AppTx) {
        let Some(row) = self.rows.get(index) else {
            tx.send(AppEvent::FlashMessage(format!("no pinned note {}", index + 1)))
                .ok();
            return;
        };
        if row.missing {
            tx.send(AppEvent::FlashMessage(format!(
                "pinned note not found: {}",
                row.path
            )))
            .ok();
            return;
        }
        tx.send(AppEvent::OpenPath {
            path: row.path.clone(),
            emphasis: None,
        })
        .ok();
        tx.send(AppEvent::CloseOverlay).ok();
    }

    /// Move the selected row by `delta` (−1 up, +1 down), persist, reload.
    /// The cursor follows the row so a second press keeps moving it.
    fn move_selected(&mut self, delta: isize, tx: &AppTx) {
        if self.rows.is_empty() {
            return;
        }
        let from = self.selected;
        let to = from as isize + delta;
        if to < 0 || to as usize >= self.rows.len() {
            return;
        }
        let to = to as usize;
        self.rows.swap(from, to);
        self.selected = to;
        let vault = self.vault.clone();
        let tx2 = tx.clone();
        tokio::spawn(async move {
            match vault.move_pinned_note(from, to).await {
                Ok(_) => Self::spawn_load(vault, &tx2),
                Err(e) => {
                    tx2.send(AppEvent::OverlayData(OverlayData::Error(format!(
                        "could not reorder pinned notes: {e}"
                    ))))
                    .ok();
                }
            }
        });
    }

    /// Unpin the selected row, persist, reload.
    fn unpin_selected(&mut self, tx: &AppTx) {
        let Some(row) = self.rows.get(self.selected) else {
            return;
        };
        let path = row.path.clone();
        let vault = self.vault.clone();
        let tx2 = tx.clone();
        tokio::spawn(async move {
            match vault.unpin_note(&path).await {
                Ok(_) => Self::spawn_load(vault, &tx2),
                Err(e) => {
                    tx2.send(AppEvent::OverlayData(OverlayData::Error(format!(
                        "could not unpin {path}: {e}"
                    ))))
                    .ok();
                }
            }
        });
    }

    pub fn handle_key(&mut self, key: KeyEvent, tx: &AppTx) -> EventState {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Char(c @ '1'..='9') if !shift => {
                self.open_row((c as u8 - b'1') as usize, tx);
            }
            KeyCode::Enter => self.open_row(self.selected, tx),
            KeyCode::Char('j') | KeyCode::Down => {
                if !self.rows.is_empty() {
                    self.selected = (self.selected + 1).min(self.rows.len() - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
            }
            KeyCode::Char('J') => self.move_selected(1, tx),
            KeyCode::Char('K') => self.move_selected(-1, tx),
            KeyCode::Char('d') | KeyCode::Delete => self.unpin_selected(tx),
            KeyCode::Esc => {
                tx.send(AppEvent::CloseOverlay).ok();
            }
            _ => {}
        }
        EventState::Consumed
    }
}

impl crate::components::Component for PinnedNotesDialog {
    fn handle_input(&mut self, event: &InputEvent, tx: &AppTx) -> EventState {
        if let InputEvent::Key(key) = event {
            self.handle_key(*key, tx)
        } else {
            EventState::NotConsumed
        }
    }

    fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, _focused: bool) {
        // body rows + borders(2) + footer(1)
        let outer_height = BODY_ROWS + 3;
        let popup = crate::components::fixed_centered_rect(OUTER_WIDTH, outer_height, rect);
        let inner = modal_chrome(
            f,
            popup,
            theme,
            ModalSpec {
                title: Some(" Pinned notes "),
                border: Some(Style::default().fg(theme.fg.to_ratatui())),
                ..Default::default()
            },
        );
        if inner.height < 2 {
            return;
        }
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(1), Constraint::Length(1)])
            .split(inner);
        let body = chunks[0];
        let footer_area = chunks[1];

        let bg = theme.bg_panel.to_ratatui();
        let fg = theme.fg.to_ratatui();
        let gray = theme.gray.to_ratatui();
        let fg_sel = theme.selection_fg.to_ratatui();
        let bg_sel = theme.selection_bg.to_ratatui();

        if self.loaded && self.rows.is_empty() {
            f.render_widget(
                Paragraph::new("  No pinned notes yet — leader m i pins the open note")
                    .style(Style::default().fg(gray).bg(bg)),
                Rect {
                    x: body.x,
                    y: body.y,
                    width: body.width,
                    height: 1,
                },
            );
        }

        for (i, row) in self.rows.iter().enumerate() {
            let y = body.y + i as u16;
            if y >= body.y + body.height {
                break;
            }
            let selected = i == self.selected;
            let style = if selected {
                Style::default()
                    .fg(fg_sel)
                    .bg(bg_sel)
                    .add_modifier(Modifier::BOLD)
            } else if row.missing {
                Style::default().fg(gray).bg(bg)
            } else {
                Style::default().fg(fg).bg(bg)
            };
            let marker = if selected { ">" } else { " " };
            let name = row.path.get_clean_name();
            let suffix = if row.missing { "  (missing)" } else { "" };
            let text = format!(" {marker} {}  {name}{suffix}   {}", i + 1, row.path);
            f.render_widget(
                Paragraph::new(text).style(style),
                Rect {
                    x: body.x,
                    y,
                    width: body.width,
                    height: 1,
                },
            );
        }

        f.render_widget(
            Paragraph::new("  [1-9/Enter] Open  [j/k] Move  [J/K] Reorder  [d] Unpin  [Esc] Close")
                .style(Style::default().fg(gray).bg(bg)),
            footer_area,
        );
    }
}
```

If `theme.gray` / `theme.bg_panel` / `theme.selection_fg` names differ, copy exactly the ones `sort_dialog.rs::render` uses — they are the same palette fields.

- [ ] **Step 5: Register in `dialogs/mod.rs`**

Add `pub mod pinned_notes_dialog;` in the module list (alphabetical, near `pub mod theme_picker;`), and `use pinned_notes_dialog::PinnedNotesDialog;` where the other dialog types are imported.

`ActiveDialog` enum: add `PinnedNotes(PinnedNotesDialog),` after `Sort(SortDialog),`.

`set_error`: add `ActiveDialog::PinnedNotes(_) => {} // errors flash via OverlayData::Error → set_error is a no-op; the dialog stays usable`. (Since `set_error` is a no-op here, `OverlayData::Error` for this dialog would be silent — so in `handle_data`'s `OverlayData::Error` arm, when `self` is `PinnedNotes`, forward it as a flash instead: see below.)

Constructor, after `pub fn sort(...)`:

```rust
    /// The pinned-notes dialog (leader `f p`). Loads in the background and
    /// arrives via [`OverlayData::PinnedNotesLoaded`].
    pub fn pinned_notes(vault: Arc<NoteVault>, tx: &AppTx) -> Self {
        ActiveDialog::PinnedNotes(PinnedNotesDialog::new(vault, tx))
    }
```

`impl Overlay for ActiveDialog::handle_data` — add before the `Error` arm:

```rust
            OverlayData::PinnedNotesLoaded(rows) => {
                if let ActiveDialog::PinnedNotes(d) = self {
                    d.set_rows(rows.clone());
                }
                OverlayMsg::Consumed
            }
```

and change the `Error` arm to:

```rust
            OverlayData::Error(text) => {
                if matches!(self, ActiveDialog::PinnedNotes(_)) {
                    tx.send(AppEvent::FlashMessage(text.clone())).ok();
                } else {
                    self.set_error(text.clone());
                }
                OverlayMsg::Consumed
            }
```

`impl Component for ActiveDialog` — add dispatch arms alongside `Sort`:

```rust
            ActiveDialog::PinnedNotes(d) => d.handle_input(event, tx),
            ...
            ActiveDialog::PinnedNotes(d) => d.render(f, rect, theme, focused),
```

Search `dialogs/mod.rs` for every other exhaustive `match self` over `ActiveDialog` (e.g. `hint_shortcuts`, any `title()`), and add a `PinnedNotes` arm mirroring `Sort`'s.

- [ ] **Step 6: Run tests**

Run: `cargo test -p kimun --lib pinned_notes_dialog && cargo test -p kimun --lib dialogs`
Expected: PASS (8 new).

- [ ] **Step 7: Clippy + stage**

Run: `cargo clippy -p kimun --all-targets -- -D warnings`

```bash
git add tui/src/components/dialogs/pinned_notes_dialog.rs tui/src/components/dialogs/mod.rs tui/src/components/events.rs
```
Suggested message: `feat(tui): pinned notes dialog`

---

### Task 6: Wire the editor screen (open dialog, jump, toggle)

**Files:**
- Modify: `tui/src/app_screen/editor_input.rs:143-159` (`OverlayOpen`)
- Modify: `tui/src/app_screen/editor.rs` — `build_overlay` (~961), `execute_leader_action` (~1763), tests module (~2285+).

**Interfaces:**
- Consumes: `OverlayOpen::PinnedNotes`, `ActiveDialog::pinned_notes`, `NoteVault::{list_pinned_notes, exists, toggle_pinned_note}`, `PinToggle`, `PINNED_NOTES_CAP`, `self.panels.is_showing_attachment()`, `self.panels.is_showing_ask()`, `self.path`, `AppEvent::{OpenPath, FlashMessage}`.

- [ ] **Step 1: Write the failing tests** in `editor.rs` tests (harness: `test_screen()`, `ctrl_key`, `chr`; the leader gateway is Ctrl+G by default):

```rust
    /// Drain `rx` until an event matching `pred` arrives, or time out.
    async fn wait_for(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>,
        pred: impl Fn(&AppEvent) -> bool,
    ) -> AppEvent {
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let e = rx.recv().await.expect("channel open");
                if pred(&e) {
                    break e;
                }
            }
        })
        .await
        .expect("expected event")
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn leader_f_p_opens_the_pinned_notes_dialog() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.handle_input(&ctrl_key('g'), &tx);
        screen.handle_input(&chr('f'), &tx);
        screen.handle_input(&chr('p'), &tx);
        assert!(screen.overlays.is_open());
        assert_eq!(
            screen.overlays.active_kind(),
            Some(crate::components::overlay::OverlayKind::Dialog)
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn leader_m_i_toggles_the_pin_and_flashes() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let note = VaultPath::new("plan.md");
        vault.create_note(&note, "hi").await.unwrap();
        screen.path = note.clone();

        screen.handle_input(&ctrl_key('g'), &tx);
        screen.handle_input(&chr('m'), &tx);
        screen.handle_input(&chr('i'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppEvent::FlashMessage(_))).await;
        assert!(matches!(&e, AppEvent::FlashMessage(m) if m == "pinned as 1 of 9"), "{e:?}");
        assert_eq!(vault.list_pinned_notes().await.unwrap(), vec![note.clone()]);

        screen.handle_input(&ctrl_key('g'), &tx);
        screen.handle_input(&chr('m'), &tx);
        screen.handle_input(&chr('i'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppEvent::FlashMessage(_))).await;
        assert!(matches!(&e, AppEvent::FlashMessage(m) if m == "unpinned"), "{e:?}");
        assert!(vault.list_pinned_notes().await.unwrap().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn leader_m_i_refuses_a_tenth_pin() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        for i in 0..kimun_core::PINNED_NOTES_CAP {
            vault
                .toggle_pinned_note(&VaultPath::new(format!("n{i}.md")))
                .await
                .unwrap();
        }
        screen.path = VaultPath::new("extra.md");
        screen.handle_input(&ctrl_key('g'), &tx);
        screen.handle_input(&chr('m'), &tx);
        screen.handle_input(&chr('i'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppEvent::FlashMessage(_))).await;
        assert!(
            matches!(&e, AppEvent::FlashMessage(m) if m == "already 9 pinned — unpin one first"),
            "{e:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn leader_m_i_with_no_note_open_flashes() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        // test_screen opens on VaultPath::root(), which is not a note.
        screen.handle_input(&ctrl_key('g'), &tx);
        screen.handle_input(&chr('m'), &tx);
        screen.handle_input(&chr('i'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppEvent::FlashMessage(_))).await;
        assert!(matches!(&e, AppEvent::FlashMessage(m) if m == "no note open"), "{e:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn leader_digit_opens_the_nth_pinned_note() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let a = VaultPath::new("a.md");
        let b = VaultPath::new("b.md");
        vault.create_note(&a, "a").await.unwrap();
        vault.create_note(&b, "b").await.unwrap();
        vault.toggle_pinned_note(&a).await.unwrap();
        vault.toggle_pinned_note(&b).await.unwrap();

        screen.handle_input(&ctrl_key('g'), &tx);
        screen.handle_input(&chr('2'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppEvent::OpenPath { .. })).await;
        assert!(matches!(&e, AppEvent::OpenPath { path, .. } if *path == b), "{e:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn leader_digit_with_no_such_pin_flashes() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen.handle_input(&ctrl_key('g'), &tx);
        screen.handle_input(&chr('4'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppEvent::FlashMessage(_))).await;
        assert!(matches!(&e, AppEvent::FlashMessage(m) if m == "no pinned note 4"), "{e:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn leader_digit_to_a_missing_pin_flashes() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        vault.toggle_pinned_note(&VaultPath::new("gone.md")).await.unwrap();
        screen.handle_input(&ctrl_key('g'), &tx);
        screen.handle_input(&chr('1'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppEvent::FlashMessage(_))).await;
        assert!(
            matches!(&e, AppEvent::FlashMessage(m) if m == "pinned note not found: gone.md"),
            "{e:?}"
        );
    }
```

`OverlayHost::active_kind()` exists (`tui/src/app_screen/overlay_host.rs:37`).

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p kimun --lib app_screen::editor::tests::leader_`
Expected: compile error on `OverlayOpen::PinnedNotes` after Step 3 wiring is missing — or the new tests failing on the unmatched leader actions (a `match` non-exhaustiveness error in `execute_leader_action` is the expected first failure).

- [ ] **Step 3: Implement**

`editor_input.rs` — `OverlayOpen`, after `QuickNote,`:

```rust
    /// The pinned-notes dialog (leader `f p`).
    PinnedNotes,
```

`editor.rs` `build_overlay`, after the `QuickNote` arm:

```rust
            // Leader `f p`.
            OverlayOpen::PinnedNotes => Box::new(ActiveDialog::pinned_notes(self.vault.clone(), tx)),
```

`editor.rs` `execute_leader_action`, add three arms (next to `FindSaved` / `NoteYankPath`):

```rust
            LeaderAction::FindPinned => self.open_overlay(OverlayOpen::PinnedNotes, tx),
            LeaderAction::NoteTogglePin => self.toggle_pin_open_note(tx),
            LeaderAction::PinnedJump(n) => self.jump_to_pinned(n, tx),
```

and two private methods on `EditorScreen` (place near `open_overlay`):

```rust
    /// Leader `m i`: pin the open note, or unpin it if pinned. Refused with
    /// a flash when nothing is open (attachment view, Ask workspace, root)
    /// or when the vault already holds the cap.
    fn toggle_pin_open_note(&self, tx: &AppTx) {
        let no_note = self.panels.is_showing_attachment()
            || self.panels.is_showing_ask()
            || !self.path.is_note();
        if no_note {
            tx.send(AppEvent::FlashMessage("no note open".into())).ok();
            return;
        }
        let vault = self.vault.clone();
        let path = self.path.clone();
        let tx = tx.clone();
        tokio::spawn(async move {
            let msg = match vault.toggle_pinned_note(&path).await {
                Ok(kimun_core::PinToggle::Pinned { position }) => format!(
                    "pinned as {} of {}",
                    position + 1,
                    kimun_core::PINNED_NOTES_CAP
                ),
                Ok(kimun_core::PinToggle::Unpinned) => "unpinned".to_string(),
                Ok(kimun_core::PinToggle::Full) => format!(
                    "already {} pinned — unpin one first",
                    kimun_core::PINNED_NOTES_CAP
                ),
                Err(e) => {
                    tracing::warn!("failed to toggle pin on {path}: {e}");
                    format!("could not update pinned notes: {e}")
                }
            };
            tx.send(AppEvent::FlashMessage(msg)).ok();
        });
    }

    /// Leader digit `n`: open pinned note `n` (1-based). A slot with no pin,
    /// or a pin whose note is missing on disk, flashes instead.
    fn jump_to_pinned(&self, n: u8, tx: &AppTx) {
        let vault = self.vault.clone();
        let tx = tx.clone();
        tokio::spawn(async move {
            let pins = match vault.list_pinned_notes().await {
                Ok(pins) => pins,
                Err(e) => {
                    tx.send(AppEvent::FlashMessage(format!(
                        "could not read pinned notes: {e}"
                    )))
                    .ok();
                    return;
                }
            };
            let Some(path) = pins.get(usize::from(n).saturating_sub(1)).cloned() else {
                tx.send(AppEvent::FlashMessage(format!("no pinned note {n}"))).ok();
                return;
            };
            if !vault.exists(&path).await {
                tx.send(AppEvent::FlashMessage(format!("pinned note not found: {path}")))
                    .ok();
                return;
            }
            tx.send(AppEvent::OpenPath {
                path,
                emphasis: None,
            })
            .ok();
        });
    }
```

`AppEvent::OpenPath` is handled at the app level (`tui/src/app/mod.rs:458`) and routed into the editor's `try_open_path`, so emitting it is the same path every other "open this note" surface uses — nothing else to wire. If the open note equals the target, `try_open_path` already handles the no-op.

- [ ] **Step 4: Run tests**

Run: `cargo test -p kimun --lib app_screen::editor`
Expected: PASS, including the 7 new tests.

- [ ] **Step 5: Full TUI suite + clippy**

Run: `cargo test -p kimun --lib && cargo clippy -p kimun --all-targets -- -D warnings`
Expected: green.

- [ ] **Step 6: Stage**

```bash
git add tui/src/app_screen/editor.rs tui/src/app_screen/editor_input.rs
```
Suggested message: `feat(tui): leader jump, toggle, and dialog for pinned notes`

---

### Task 7: User docs

**Files:**
- Modify: `docs/content/using-kimun/keybindings.md:40-56` (leader table)
- Modify: `docs/content/using-kimun/tui.md:189-192` (add a section after "Saved Searches")

- [ ] **Step 1: keybindings.md** — edit two rows and add one:

`f` row: append ` · f p pinned notes` inside the backticks style used by the row, i.e.

```markdown
| `f` +find | `f f` files · `f g` grep/query · `f t` tags · `f b` backlinks · `f r` recent · `f s` saved searches · `f h` headings · `f p` pinned notes |
```

`m` row:

```markdown
| `m` +this note | `m t` toggle todo · `m p` preview · `m c` copy wikilink · `m y` yank path · `m r` rename · `m i` pin / unpin |
```

New row after `| ?  | help / cheatsheet |`:

```markdown
| `1`–`9` | open pinned note 1–9 |
```

- [ ] **Step 2: tui.md** — insert after the Saved Searches paragraph (before `## Quick Note & Journal`):

```markdown
## Pinned Notes

Pin up to nine notes per vault for one-keystroke access. With a note open, **`Ctrl+G m i`** pins it (or unpins it if already pinned); **`Ctrl+G 1`**…**`Ctrl+G 9`** jumps straight to pinned note 1–9. **`Ctrl+G f p`** opens the pinned-notes dialog: press a number to open that note, `j`/`k` to move, `J`/`K` to reorder, `d` to unpin, Esc to close — changes are saved as you make them. Pins live in the vault (`.kimun/pinned-notes.toml`) so they travel with your notes; renaming or moving a pinned note keeps its pin, deleting it removes the pin, and a pin whose note vanished outside Kimün is shown as *(missing)* until you unpin it.
```

- [ ] **Step 3: Verify docs build** (the CI docs gate is zola, `.github/workflows/docs.yml`): `cd docs && zola build`. Expected: clean.

- [ ] **Step 4: Stage**

```bash
git add docs/content/using-kimun/keybindings.md docs/content/using-kimun/tui.md
```
Suggested message: `docs: pinned notes`

---

### Task 8: Full gate run

- [ ] **Step 1:** `cargo fmt --all -- --check`
- [ ] **Step 2:** `cargo clippy --all-targets --all-features -- -D warnings`
- [ ] **Step 3:** `cargo test --workspace`
- [ ] **Step 4:** `python3 .github/scripts/check-host-fs.py` (host-fs boundary check; the TUI touches no fs in this feature)
- [ ] **Step 5:** docs build (as in Task 7 Step 3), plus the remaining CI gates the user's memory lists (bench-profile) if they apply to touched crates.
- [ ] **Step 6:** Report: all gates green with the command output; list staged files; the user commits.

---

## Self-review notes

- **Spec coverage:** term/scope (T1–T2), cap 9 + dense (T1), storage location (T1), keys `1–9`/`f p`/`m i` (T4, T6), palette entries and jump exclusion (T4), which-key + cheatsheet collapse (T4), dialog behaviour incl. live writes, missing rows, empty state (T5), lifecycle rename/dir-rename/delete/dir-delete + kept-missing (T3, T5, T6), edge flashes: no note open / tenth pin / empty slot / missing (T6), docs (T7). CONTEXT.md already updated during grilling.
- **Type consistency:** `PinToggle::{Pinned{position}, Unpinned, Full}` used identically in T1, T2, T6. `PinnedRow{path, missing}` in T5 only. `DisplayChild{keys,label,is_group}` in T4 only. `OverlayOpen::PinnedNotes` T5/T6. `ActiveDialog::pinned_notes(vault, tx)` T5/T6.
- **Verified against the code before handoff:** core logs via `log::warn!` (T3); theme fields `bg_panel`/`gray`/`selection_fg`/`selection_bg` match `sort_dialog.rs` (T5); `OverlayHost::active_kind()` exists (T6); relative `VaultPath::to_string()` has no leading separator, so the prefix rewrite in T1 is sound; `PATH_SEPARATOR` is re-exported from `kimun_core::nfs`.
