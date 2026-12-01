# Rope buffer: one indent step, markdown edits over the buffer — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Name `RopeBuffer` for what it owns, give it the one indent operation both backends use, and move the markdown edit operations (list continuation, auto-surround, emphasis markers, heading jump) off `TextEditorComponent` into a module that takes `&mut RopeBuffer` — so they are tested against a bare buffer and the component keeps only routing and its per-edit epilogue.

**Architecture:** `tui/src/components/text_editor/rope_buffer.rs` is the kimün-side buffer over the `ropetext` engine; its module doc still calls itself a migration shim although it owns undo groups, the edit outcome, the goal column, the find pattern, the yank transport and the indent step. Two indent implementations exist — `vim.rs` (`>>`, spaces only, ignores `hard_tab_indent`) and `mod.rs` (Tab, honours it) — and four markdown edit operations (`smart_enter`, `wrap_selection`, `apply_text_action`, `jump_to_heading`, ~300 lines) sit on the component behind `as_textarea_mut()` guards, so 29 tests build a full editor (view, nvim host, two channel pairs) to assert a list continuation. After this plan: `RopeBuffer::indent_rows` is the single indent door (always spaces; `hard_tab_indent` deleted — it was never wired to any setting); a new sibling module `markdown_edits.rs` holds the four operations as free functions over `&mut RopeBuffer` (the shape `plain_keys::apply` and `find_bar::handle_key` already use), with their tests; the component keeps thin wrappers plus one `after_edit()` epilogue; the textarea-era `cursor_tuple` alias (95 sites) goes.

**Tech Stack:** Rust edition 2024 (`kimun-notes` crate), ratatui 0.30, the in-tree `ropetext` module (ADR-0042), `cargo test -p kimun-notes --lib`.

**Spec:** `CONTEXT.md` — **Rope buffer**, **Edit buffer**, **Indent step** (all three written/split 2026-09-08 for this plan), **Auto-surround**, **Undo group**, **Unnamed register**; ADR-0039, ADR-0040 (status amended 2026-09-08: the rope buffer is the kept design), ADR-0041 (the engine knows no markdown), ADR-0042 (boundary grep). The design decisions are in § Design below. The review card that motivated this is candidate 9 of `/tmp/architecture-review-20260908-0849.html` (not in the repo).

## Global Constraints

- ADR-0042: nothing under `tui/src/ropetext` changes. `rope_buffer.rs` keeps importing only what it imports today from `crate::ropetext`; no new file names `crate::ropetext` internals.
- ADR-0041, one level up: `RopeBuffer` never learns markdown. `rope_buffer.rs` must not import `super::markdown`. `markdown_edits.rs` may call `super::markdown::{leading_ws_byte_len, list_marker_len}` (they are `pub(super)` in `markdown/mod.rs`, visible to every module under `text_editor`).
- **Indent step** (CONTEXT.md): one step is `indent_width` spaces (4 by default). **Never insert a `\t`.** A dedent removes up to one step of leading spaces, or the run up to and including a first leading tab, which counts as a whole step. `hard_tab_indent` and its getter/setter are deleted, not kept.
- Behaviour is preserved for every operation except these four, all intended (a fifth — `apply_text_action` on Nvim no longer clearing the visual goal — was listed here in error: the `interrupt_typing` call precedes the backend check in both old and new code):
  1. vim `>>` / `<<` / visual `>` `<` / `>j` use the buffer's step and dedent rule — so `<<` on a tab-indented row now removes the tab (it removed nothing), and `>>` always inserts spaces.
  2. A counted `N>>` past the last row indents each remaining row once (it re-indented the last row N−k times).
  3. A dedent no longer fills the yank transport (the plain Tab path did, unobserved: nothing reads `yank_text()` except the vim engine right after its own cut/copy).
  4. The free `set_selection`'s `u16::MAX` refusal goes: `RopeBuffer::set_selection` refuses unaddressable positions instead, and rows past 65535 are addressed correctly.
  5. `apply_text_action` on an unsupported action (Link, Image, headers) returns before `interrupt_typing`, as before; on the Nvim backend a supported action no longer clears the view's visual goal (it did, as a side effect of `interrupt_typing` before the backend check). Unobservable there — nvim owns its cursor.
- Every `pub fn` on `RopeBuffer` and in `markdown_edits` carries a doc comment. `RUSTDOCFLAGS="-D warnings" cargo doc` rejects a link to a private item — link only `pub` items, or use plain backticks.
- `cargo clippy --workspace --all-targets -- -D warnings` is a gate: no `#[allow(dead_code)]`, no leftover helpers. A task that deletes a function deletes its last caller in the same task.
- CLAUDE.md: no host file operations in the TUI (none are involved); never hardcode `.md` or `/` (none are involved).
- The user commits. Every task ends at green; **never run `git commit`, never `git add -f`**. New files: `git add -N <file>` only.
- `rtk` proxies the shell and mangles `grep` patterns containing `\|`, `{`, `[`, `(`. Use `grep -E`, or put multi-command scripts in a file under the scratchpad directory and run `bash <file>`.
- Full local gate before calling the work done (mirrors CI's Linux leg):

```bash
cargo fmt --all -- --check
grep -rn --include='*.rs' -E '\bcrate::' tui/src/ropetext tui/src/server_client \
  | grep -vE '^[^:]+:[0-9]+: *//' | grep -vE '\bcrate::(ropetext|server_client)::'
python3 .github/scripts/check-host-fs.py
cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test --workspace
```

---

## Design

Decisions from the architecture grilling (2026-09-08):

- **D1 — name.** `RopeBuffer` keeps its code name (145 call sites; a rename buys nothing). Its module doc is rewritten for what it owns. CONTEXT.md now has **Edit buffer** (the engine's, in `ropetext`) and **Rope buffer** (this one) as two terms — done.
- **D2 — markdown edits.** Free functions over `&mut RopeBuffer` in a new `text_editor/markdown_edits.rs`: `surround_pair`, `emphasis_marker`, `wrap_selection`, `insert_pair`, `smart_enter`, `jump_to_heading`. Not methods on `RopeBuffer` (it would learn markdown), not inside `markdown/` (that module parses and paints). The component's wrappers do what only the component can: widen a vim charwise Visual selection, close the typing run, mirror the selection, drain the outcome.
- **D3 — one indent op.** `RopeBuffer::indent_rows(rows, dedent) -> bool`, one undo group, cursor and selection put back shifted by their own row's delta. Always spaces. Both `vim.rs::VimEngine::indent_lines` and `TextEditorComponent::indent_lines` call it.
- **D4 — tests.** The 29 component tests that only exercise these operations move to the buffer / `markdown_edits` (fixture: `RopeBuffer::new(Text::from(..))`). The component keeps 10 wiring tests and gains 3 (Tab/BackTab through the key path, Enter through the key path, the selection-ends-at-column-0 row rule).
- **D5 — ADR-0040** status amended (done): the outcome/revision layer is the kept design.
- Also in scope, same deletion test: `cursor_tuple(ta)` is a pure alias of `ta.cursor()` with a textarea-era doc — deleted, 95 sites mechanically rewritten. `selection_text` / `selection_text_in` become `RopeBuffer::selection_text` / `text_between`; the free `set_selection` in `mod.rs` is a duplicate of `RopeBuffer::set_selection` and goes.

## File structure

- `tui/src/components/text_editor/rope_buffer.rs` — modify. Module doc; `DEFAULT_INDENT_WIDTH` doc; drop `hard_tab_indent` field/getter/setter; add `text_between`, `selection_text`, `indent_rows`, private `leading_step`; new test modules `read_tests`, `indent_tests`.
- `tui/src/components/text_editor/markdown_edits.rs` — create. The six operations + `increment_ordered_marker` (private) + their tests.
- `tui/src/components/text_editor/mod.rs` — modify. Declare `pub mod markdown_edits;`; `after_edit`; the five wrappers (`indent_lines`, `wrap_selection`, `apply_text_action`, `smart_enter`, `jump_to_heading`); delete `increment_ordered_marker`, `selection_text`, `selection_text_in`, `surround_pair`, free `set_selection`, `cursor_tuple`; re-point `copy_selection_to_clipboard`, `paste_text`, `extend_visual_selection_inclusive`, `handle_textarea_key`; trim tests.
- `tui/src/components/text_editor/vim.rs` — modify `VimEngine::indent_lines`; `cursor_tuple` rewrite.
- `tui/src/components/text_editor/vim_tests.rs` — add 3 tests; `cursor_tuple` rewrite.
- `tui/src/components/text_editor/plain_keys.rs` — one doc paragraph.
- `tui/src/components/text_editor/backend.rs`, `vim_objects.rs` — `cursor_tuple` rewrite (one site each).

---

### Task 1: `RopeBuffer` owns the indent step and its reads

**Files:**
- Modify: `tui/src/components/text_editor/rope_buffer.rs` (module doc `:1-15`, `DEFAULT_INDENT_WIDTH` doc `:17-30`, struct `:146-168`, `new` `:177-191`, `indent_width`/`hard_tab_indent` accessors `:203-219`, add methods after `set_selection` `:704-722`, add tests at the end)
- Modify: `tui/src/components/text_editor/mod.rs` (`indent_lines` `:1290-1406`; add `after_edit` next to `apply_edit_outcome` `:1593`; one new test)

**Interfaces:**
- Consumes: `RopeBuffer::{row, row_count, cursor, selection_range, set_selection, cancel_selection, jump_to, insert_str, edit, span_between}`, private `forward_by`, `delete_between`, `Yank`.
- Produces (later tasks rely on these exact signatures):

```rust
impl RopeBuffer {
    pub fn text_between(&self, start: (usize, usize), end: (usize, usize)) -> Option<String>;
    pub fn selection_text(&self) -> Option<String>;
    pub fn indent_rows(&mut self, rows: std::ops::RangeInclusive<usize>, dedent: bool) -> bool;
}
impl TextEditorComponent {
    fn after_edit(&mut self) -> bool;   // private; Task 3 uses it
}
```
- Removes: `RopeBuffer::hard_tab_indent()`, `RopeBuffer::set_hard_tab_indent()`, the `hard_tab_indent` field.

- [ ] **Step 1: Write the failing buffer tests**

Append to the end of `rope_buffer.rs` (after `damage_tests`):

```rust
#[cfg(test)]
mod read_tests {
    use super::*;
    use crate::ropetext::Text;

    #[test]
    fn text_between_slices_by_char_columns_across_rows_in_either_order() {
        let buf = RopeBuffer::new(Text::from("héllo🦀\nworld"));
        assert_eq!(
            buf.text_between((0, 1), (1, 2)).as_deref(),
            Some("éllo🦀\nwo")
        );
        assert_eq!(
            buf.text_between((1, 2), (0, 1)).as_deref(),
            Some("éllo🦀\nwo")
        );
    }

    #[test]
    fn an_empty_or_unaddressable_range_is_none() {
        let buf = RopeBuffer::new(Text::from("abc"));
        assert_eq!(buf.text_between((0, 1), (0, 1)), None);
        assert_eq!(buf.text_between((0, 0), (7, 0)), None);
    }

    #[test]
    fn selection_text_is_the_live_selection_or_none() {
        let mut buf = RopeBuffer::new(Text::from("hello world"));
        assert_eq!(buf.selection_text(), None);
        assert!(buf.set_selection((0, 0), (0, 5)));
        assert_eq!(buf.selection_text().as_deref(), Some("hello"));
        buf.start_selection();
        assert_eq!(
            buf.selection_text(),
            None,
            "a zero-width selection is not text"
        );
    }
}

#[cfg(test)]
mod indent_tests {
    use super::*;
    use crate::ropetext::Text;

    fn buffer(text: &str) -> RopeBuffer {
        RopeBuffer::new(Text::from(text))
    }

    #[test]
    fn indent_inserts_one_step_of_spaces_never_a_tab() {
        let mut buf = buffer("foo\nbar");
        assert!(buf.indent_rows(0..=1, false));
        assert_eq!(buf.rows(), &["    foo", "    bar"]);
    }

    #[test]
    fn indent_follows_indent_width() {
        let mut buf = buffer("x");
        buf.set_indent_width(2);
        assert!(buf.indent_rows(0..=0, false));
        assert_eq!(buf.rows(), &["  x"]);
    }

    #[test]
    fn a_zero_width_step_changes_nothing() {
        let mut buf = buffer("  x");
        buf.set_indent_width(0);
        assert!(!buf.indent_rows(0..=0, false));
        assert!(!buf.indent_rows(0..=0, true));
        assert_eq!(buf.rows(), &["  x"]);
        assert!(!buf.take_outcome().changed);
    }

    #[test]
    fn dedent_removes_up_to_one_step_of_spaces() {
        let mut buf = buffer("        x\n  y\nz");
        assert!(buf.indent_rows(0..=2, true));
        assert_eq!(buf.rows(), &["    x", "y", "z"]);
    }

    #[test]
    fn dedent_counts_a_leading_tab_as_a_whole_step() {
        let mut buf = buffer("\t\tx\n  \ty");
        assert!(buf.indent_rows(0..=1, true));
        // One tab is one step; the spaces before a tab go with it, and the
        // step ends there.
        assert_eq!(buf.rows(), &["\tx", "y"]);
    }

    #[test]
    fn dedent_with_nothing_to_remove_reports_no_change() {
        let mut buf = buffer("foo");
        assert!(!buf.indent_rows(0..=0, true));
        assert_eq!(buf.rows(), &["foo"]);
        assert!(!buf.take_outcome().changed);
    }

    #[test]
    fn rows_past_the_end_are_ignored() {
        let mut buf = buffer("a\nb");
        assert!(buf.indent_rows(1..=9, false));
        assert_eq!(buf.rows(), &["a", "    b"]);
        assert!(!buf.indent_rows(5..=9, false));
        assert_eq!(buf.rows(), &["a", "    b"]);
    }

    #[test]
    fn the_cursor_keeps_its_character() {
        let mut buf = buffer("one\ntwo");
        assert!(buf.jump_to(0, 1)); // on 'n'
        buf.indent_rows(0..=1, false);
        assert_eq!(buf.cursor(), (0, 1 + 4));
        buf.indent_rows(0..=1, true);
        assert_eq!(buf.cursor(), (0, 1));
    }

    #[test]
    fn a_cursor_outside_the_rows_does_not_move() {
        let mut buf = buffer("a\nb\nc");
        assert!(buf.jump_to(2, 1));
        buf.indent_rows(0..=1, false);
        assert_eq!(buf.cursor(), (2, 1));
    }

    #[test]
    fn a_dedent_never_pushes_the_cursor_below_column_zero() {
        let mut buf = buffer("    x");
        assert!(buf.jump_to(0, 2));
        buf.indent_rows(0..=0, true);
        assert_eq!(buf.cursor(), (0, 0));
    }

    #[test]
    fn the_selection_is_put_back_shifted_with_its_rows() {
        let mut buf = buffer("hello world\nnext");
        assert!(buf.set_selection((0, 6), (1, 2)));
        buf.indent_rows(0..=1, false);
        assert_eq!(buf.selection_range(), Some(((0, 10), (1, 6))));
        assert_eq!(buf.rows()[0].trim_start(), "hello world");
    }

    #[test]
    fn a_block_indent_is_one_undo_group() {
        let mut buf = buffer("a\nb\nc");
        buf.indent_rows(0..=2, false);
        assert!(buf.undo(), "the block is one entry");
        assert_eq!(buf.rows(), &["a", "b", "c"]);
        assert!(!buf.undo(), "and has nothing left to take back");
    }

    #[test]
    fn a_dedent_does_not_fill_the_yank_transport() {
        let mut buf = buffer("    x");
        buf.set_yank_text("kept");
        buf.indent_rows(0..=0, true);
        assert_eq!(buf.yank_text(), "kept");
    }

    #[test]
    fn damage_covers_every_touched_row() {
        let mut buf = buffer("a\nb\nc\nd");
        buf.indent_rows(1..=2, false);
        let outcome = buf.take_outcome();
        assert!(outcome.changed);
        let damage = outcome.damage.expect("the edits were reported");
        assert!(damage.contains(&1) && damage.contains(&2), "{damage:?}");
        assert_eq!(outcome.line_delta, 0);
    }
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p kimun-notes --lib rope_buffer:: 2>&1 | tail -20`
Expected: compile errors — `no method named text_between`, `selection_text`, `indent_rows`.

- [ ] **Step 3: Rewrite the module doc and the indent-width doc**

Replace the module doc (`rope_buffer.rs:1-15`, everything before `use crate::ropetext::motion`) with:

```rust
//! The **rope buffer**: the editor's buffer over the `ropetext` **edit buffer**.
//!
//! The engine owns the text, the cursor, the selection and the history, and
//! deliberately nothing else (ADR-0041). This is the rest of an editor's buffer —
//! what kimün adds, not what it adapts:
//!
//! - **undo groups**: [`RopeBuffer::edit`] scopes and [`RopeBuffer::continue_group`],
//!   so a compound action or a typing run is one history entry;
//! - the edit outcome: what a mutation did, measured — changed, bulk, the damage
//!   hull in one numbering, the line delta — drained by the component through
//!   [`RopeBuffer::take_outcome`];
//! - the goal column a vertical motion aims at;
//! - the **indent step** ([`RopeBuffer::indent_rows`]): the one place Tab, `>>` and
//!   a list continuation's dedent move a row by;
//! - the **find pattern** and its row-wise, wrapping search, which outlive the
//!   find bar so vim's `n`/`N` can repeat them;
//! - the yank transport the vim engine's **unnamed register** fills from;
//! - the `(row, col)` vocabulary every caller speaks: the vim engine, the plain
//!   key table, the find bar and the component all take `&mut RopeBuffer`.
//!
//! It knows text, not markdown. List continuation, **auto-surround** and the
//! emphasis markers are operations *over* it, in `markdown_edits`, and are
//! tested against a bare one.
//!
//! Nothing here mirrors the text into a second representation. Callers that want
//! rows ask for them ([`RopeBuffer::rows`]) and pay for them there; the buffer
//! keeps one copy of the note and no derived copy in step with it.
//!
```

Replace the `DEFAULT_INDENT_WIDTH` doc comment (the block ending at `const DEFAULT_INDENT_WIDTH: u8 = 4;`) with:

```rust
/// How far one **indent step** moves a row, in spaces — what Tab, `>>` and the
/// visual `>` add, and what their inverses remove.
///
/// Not a tab stop, and deliberately not derived from one. A tab stop is elastic
/// (a `\t` advances to the next multiple of it, so its width depends on where it
/// starts) and describes how an existing character *draws*; an indent step is a
/// fixed amount of text an edit *inserts*, and here it is always spaces. Vim
/// keeps the two apart as `tabstop` and `shiftwidth`, EditorConfig as
/// `tab_width` and `indent_size`. That both are 4 today
/// ([`crate::ropetext::Metrics::DEFAULT_TAB_WIDTH`]) is a coincidence of defaults.
const DEFAULT_INDENT_WIDTH: u8 = 4;
```

- [ ] **Step 4: Delete `hard_tab_indent`; add the reads and `indent_rows`**

In the struct: delete the `hard_tab_indent: bool,` field. In `new`: delete `hard_tab_indent: false,`. Delete the `hard_tab_indent()` and `set_hard_tab_indent()` methods. Replace the `indent_width` doc with:

```rust
    /// Spaces one **indent step** inserts — see [`Self::indent_rows`].
    pub fn indent_width(&self) -> u8 {
```

Directly after `set_selection` (before the `// ── Search` section) add:

```rust
    /// The text between two `(row, col)` pairs, in either order; `None` when the
    /// range is empty or names a position the buffer cannot address.
    pub fn text_between(&self, start: (usize, usize), end: (usize, usize)) -> Option<String> {
        let span = self
            .span_between(start, end)
            .filter(|span| !span.is_empty())?;
        self.inner.text().slice(span).map(|text| text.into_owned())
    }

    /// The selected text, or `None` when nothing — or nothing of width — is
    /// selected.
    pub fn selection_text(&self) -> Option<String> {
        let (start, end) = self.selection_range()?;
        self.text_between(start, end)
    }

    // ── Indent ───────────────────────────────────────────────────────────────

    /// Indent or dedent `rows` by one **indent step**, as one **undo group**.
    ///
    /// Indenting puts [`Self::indent_width`] spaces at the start of every row —
    /// always spaces, never a tab. Dedenting takes up to one step of leading
    /// spaces, or the run up to and including a first tab, which counts as a
    /// whole step: `"  \tfoo"` loses both spaces and the tab and stops there.
    ///
    /// The cursor keeps the character it sat on — its column moves by its own
    /// row's change, so `>>` on the `n` of `one` leaves it on `n`, neovim's rule —
    /// and a selection is put back the same way, endpoint by endpoint. Rows past
    /// the end are ignored. Reports whether any text changed; a dedent that finds
    /// nothing to remove changes nothing and says so.
    pub fn indent_rows(&mut self, rows: std::ops::RangeInclusive<usize>, dedent: bool) -> bool {
        let step = self.indent_width as usize;
        let first = *rows.start();
        let last = (*rows.end()).min(self.row_count() - 1);
        if step == 0 || first > last {
            return false;
        }
        let cursor = self.cursor();
        let selection = self.selection_range();
        // Drop the live selection before mutating: with the anchor still set,
        // `jump_to` extends it, and an insert would then replace the text before
        // it. It is put back below, shifted.
        self.cancel_selection();

        // One undo for the whole block, however many rows it is.
        let (deltas, changed) = self.edit(|buf| {
            let mut deltas: Vec<isize> = Vec::with_capacity(last - first + 1);
            let mut changed = false;
            for row in first..=last {
                if dedent {
                    let count = buf.leading_step(row);
                    if count > 0 {
                        let from = buf
                            .inner
                            .text()
                            .position(row, Column::new(0))
                            .expect("row is within the buffer");
                        let to = buf.forward_by(from, count);
                        // A dedent is not a yank: the transport keeps what it had.
                        buf.delete_between(from, to, Yank::Discard);
                        changed = true;
                    }
                    deltas.push(-(count as isize));
                } else {
                    buf.jump_to(row, 0);
                    buf.insert_str(" ".repeat(step));
                    deltas.push(step as isize);
                    changed = true;
                }
            }
            (deltas, changed)
        });

        let shifted = |(row, col): (usize, usize)| -> (usize, usize) {
            if row < first || row > last {
                return (row, col);
            }
            (row, col.saturating_add_signed(deltas[row - first]))
        };
        match selection {
            Some((start, end)) => {
                self.set_selection(shifted(start), shifted(end));
            }
            None => {
                let (row, col) = shifted(cursor);
                self.jump_to(row, col);
            }
        }
        changed
    }

    /// What one dedent removes from the front of `row`: up to a step of spaces,
    /// or the run up to and including a first tab.
    fn leading_step(&self, row: usize) -> usize {
        let step = self.indent_width as usize;
        let Some(line) = self.row(row) else {
            return 0;
        };
        let mut count = 0;
        for c in line.chars().take(step) {
            match c {
                ' ' => count += 1,
                '\t' => return count + 1,
                _ => break,
            }
        }
        count
    }
```

- [ ] **Step 5: Run the buffer tests**

Run: `cargo test -p kimun-notes --lib rope_buffer:: 2>&1 | tail -20`
Expected: the crate still fails to compile — `mod.rs:1298` calls `ta.hard_tab_indent()`. Continue.

- [ ] **Step 6: Re-point the component's `indent_lines` and add `after_edit`**

In `mod.rs`, replace the whole `indent_lines` method (doc comment through closing brace, `:1290-1406`) with:

```rust
    /// Indent or dedent whole rows by one **indent step** — the cursor's row,
    /// or every row a selection touches. A selection ending at column 0 of a
    /// later row does not visually include that row, so it is left alone.
    /// No-op on the Nvim backend.
    pub fn indent_lines(&mut self, dedent: bool) {
        let Some(ta) = self.backend.as_textarea_mut() else {
            return;
        };
        let rows = match ta.selection_range() {
            Some(((sr, _), (er, ec))) => {
                let last = if ec == 0 && er > sr { er - 1 } else { er };
                sr..=last
            }
            None => {
                let (row, _) = ta.cursor();
                row..=row
            }
        };
        if ta.indent_rows(rows, dedent) {
            self.after_edit();
        }
    }
```

Directly above `fn apply_edit_outcome` add:

```rust
    /// What every edit made through the buffer owes the component: the
    /// selection mirror the renderer reads, and the outcome drain that bumps
    /// the revision and tells the view what to re-parse. Reports whether the
    /// text changed.
    fn after_edit(&mut self) -> bool {
        self.selection = self
            .backend
            .as_textarea()
            .and_then(|ta| ta.selection_range());
        self.apply_edit_outcome()
    }
```

- [ ] **Step 7: Add the component's row-rule test**

In `mod.rs`'s `mod tests`, directly after `indent_with_selection_indents_all_touched_lines`, add:

```rust
    #[test]
    fn a_selection_ending_at_column_zero_leaves_that_row_alone() {
        let mut editor = make_editor();
        editor.set_text("foo\nbar\nbaz".to_string());
        select_range(&mut editor, (0, 0), (2, 0));
        editor.indent_lines(false);
        assert_eq!(get_ta(&mut editor).rows(), &["    foo", "    bar", "baz"]);
        assert_eq!(editor.selection, Some(((0, 4), (2, 0))));
    }
```

- [ ] **Step 8: Run the editor unit suite**

Run: `cargo test -p kimun-notes --lib text_editor 2>&1 | tail -20`
Expected: all pass — the new `read_tests` (3), `indent_tests` (14), the new component test, and every existing `indent_*`, `dedent_*`, `smart_enter_*` test unchanged (`smart_enter_preserves_tab_indent` and `smart_enter_on_tab_only_line_dedents` still pass: Smart Enter copies an existing indent, and a dedent takes a tab as one step).

Then: `cargo clippy -p kimun-notes --all-targets -- -D warnings` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p kimun-notes`.
Expected: clean. (`grep -rn hard_tab_indent tui/src` must print nothing.)

---

### Task 2: The vim engine indents through the buffer

**Files:**
- Modify: `tui/src/components/text_editor/vim.rs` (`indent_lines` `:2119-2166`)
- Modify: `tui/src/components/text_editor/vim_tests.rs` (add after `outdent_removes_spaces`, `:942-949`)

**Interfaces:**
- Consumes: `RopeBuffer::indent_rows` (Task 1), `RopeBuffer::cursor`.
- Produces: nothing new; `VimEngine::indent_lines(&self, outdent, count, ta)` keeps its signature (called from `handle_visual`, `Command::IndentLines`, `apply_operator_on_selection`, `apply_operator_linewise`).

- [ ] **Step 1: Write the failing tests**

After `outdent_removes_spaces` in `vim_tests.rs` add:

```rust
/// `<<` takes back what Tab put in — and a tab already on the row, which a
/// note written elsewhere may carry, counts as one step rather than being
/// walked past.
#[test]
fn outdent_removes_a_leading_tab_as_one_step() {
    let mut e = VimEngine::default();
    let mut t = RopeBuffer::new(Text::from("\tx"));
    e.handle_key(&key('<'), &mut t);
    e.handle_key(&key('<'), &mut t);
    assert_eq!(t.rows(), &["x"]);
}

/// `>>` inserts the step as spaces, whatever the row already uses.
#[test]
fn indent_always_inserts_spaces() {
    let mut e = VimEngine::default();
    let mut t = RopeBuffer::new(Text::from("\tx"));
    e.handle_key(&key('>'), &mut t);
    e.handle_key(&key('>'), &mut t);
    assert_eq!(t.rows(), &["    \tx"]);
}

/// A counted indent past the last row indents what is there, once each, and
/// leaves the cursor on the first row over the character it sat on.
#[test]
fn a_counted_indent_stops_at_the_last_row() {
    let mut e = VimEngine::default();
    let mut t = RopeBuffer::new(Text::from("a\nb"));
    e.handle_key(&key('5'), &mut t);
    e.handle_key(&key('>'), &mut t);
    e.handle_key(&key('>'), &mut t);
    assert_eq!(t.rows(), &["    a", "    b"]);
    assert_eq!(t.cursor(), (0, 4));
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p kimun-notes --lib vim_tests::outdent_removes_a_leading_tab -- --exact 2>&1 | tail -5` and likewise `vim_tests::indent_always_inserts_spaces`, `vim_tests::a_counted_indent_stops_at_the_last_row`.
Expected: the first fails (`["\tx"]`), the second passes already, the third fails (`"b"` indented more than once).

- [ ] **Step 3: Replace the engine's `indent_lines`**

Replace the method (doc comment through closing brace) with:

```rust
    /// Indent or outdent the cursor's line by one **indent step**, then `count`
    /// lines in all. Used by `>>`, `<<`, operator-plus-motion forms like `>j`,
    /// and the visual `>`/`<`.
    ///
    /// The step, the dedent rule and the cursor rule are the buffer's
    /// (`RopeBuffer::indent_rows`), so `>>` and the plain backend's Tab move a
    /// line by the same amount and take the same thing back.
    fn indent_lines(&self, outdent: bool, count: usize, ta: &mut RopeBuffer) {
        let (row, _) = ta.cursor();
        let last = row.saturating_add(count.max(1) - 1);
        ta.indent_rows(row..=last, outdent);
    }
```

- [ ] **Step 4: Run the vim suite**

Run: `cargo test -p kimun-notes --lib vim_tests 2>&1 | tail -15`
Expected: all pass, including the existing `indent_follows_the_buffers_indent_width`, `outdent_removes_one_step_not_all_leading_space`, `indent_keeps_cursor_over_same_char`, `outdent_keeps_cursor_over_same_char`, `outdent_removes_spaces`, every dot-repeat test touching `>>`, and the visual `>`/`<` tests.

Then `cargo clippy -p kimun-notes --all-targets -- -D warnings`.
Expected: clean.

---

### Task 3: `markdown_edits` — the markdown operations over the buffer, tested there

**Files:**
- Create: `tui/src/components/text_editor/markdown_edits.rs`
- Modify: `tui/src/components/text_editor/mod.rs` (module list `:1-20`; helpers `:113-199`; `copy_selection_to_clipboard` `:910`; `extend_visual_selection_inclusive` `:988`; `paste_text` `:1014`; `wrap_selection`/`apply_text_action`/`smart_enter`/`jump_to_heading` `:1115-1288`; `handle_textarea_key` `:1755`; tests `:2699-3550`)
- Modify: `tui/src/components/text_editor/plain_keys.rs` (doc `:14-17`)

**Interfaces:**
- Consumes: `RopeBuffer::{selection_range, selection_text, set_selection, insert_str, move_cursor, cursor, row, row_count, jump_to, indent_rows, delete_str, insert_newline, edit}`, `CursorMove`, `super::markdown::{leading_ws_byte_len, list_marker_len}`, `crate::keys::action_shortcuts::TextAction`, `TextEditorComponent::after_edit` (Task 1).
- Produces:

```rust
// markdown_edits.rs
pub fn surround_pair(c: char) -> Option<(&'static str, &'static str)>;
pub fn emphasis_marker(action: TextAction) -> Option<&'static str>;
pub fn wrap_selection(buf: &mut RopeBuffer, open: &str, close: &str) -> bool;
pub fn insert_pair(buf: &mut RopeBuffer, open: &str, close: &str);
pub fn smart_enter(buf: &mut RopeBuffer) -> bool;
pub fn jump_to_heading(buf: &mut RopeBuffer, heading: &str) -> bool;
```

The component's `pub fn apply_text_action`, `pub fn smart_enter`, `pub fn jump_to_heading`, `pub fn indent_lines` keep their signatures — `app_screen/editor.rs:938` and `:1280` are untouched.

- [ ] **Step 1: Create the module with its tests**

Write `tui/src/components/text_editor/markdown_edits.rs`:

```rust
//! Markdown-aware edits over the **rope buffer**: list continuation on Enter,
//! **auto-surround**, the emphasis markers behind Bold / Italic / Strikethrough,
//! and the heading jump the OUTLINE drawer asks for.
//!
//! Every operation here takes `&mut RopeBuffer` and nothing else — the same
//! shape as the plain key table and the vim engine — so each is tested against
//! a bare buffer, not an editor. The buffer knows text; this module knows
//! markdown; the component that calls both knows which backend is live, what a
//! vim Visual selection includes, and what an edit owes it afterwards (the
//! selection mirror, the typing run, the outcome drain). None of that is here.

use super::markdown;
use super::rope_buffer::{CursorMove, RopeBuffer};
use crate::keys::action_shortcuts::TextAction;

/// Auto-surround pair for `c`: typing an opening pair character or a
/// symmetric one while a selection is active wraps the selection instead of
/// replacing it. Closing characters return `None` — they replace, like any
/// other key. See CONTEXT.md **Auto-surround**.
pub fn surround_pair(c: char) -> Option<(&'static str, &'static str)> {
    match c {
        '(' => Some(("(", ")")),
        '[' => Some(("[", "]")),
        '{' => Some(("{", "}")),
        '<' => Some(("<", ">")),
        '"' => Some(("\"", "\"")),
        '\'' => Some(("'", "'")),
        '`' => Some(("`", "`")),
        '*' => Some(("*", "*")),
        '_' => Some(("_", "_")),
        '~' => Some(("~", "~")),
        _ => None,
    }
}

/// The marker an emphasis action wraps a selection in, or `None` for the
/// actions that are not emphasis — Link, Image and the headers, which nothing
/// here handles.
pub fn emphasis_marker(action: TextAction) -> Option<&'static str> {
    match action {
        TextAction::Bold => Some("**"),
        TextAction::Italic => Some("*"),
        TextAction::Strikethrough => Some("~~"),
        _ => None,
    }
}

/// Wrap the selection in `open` … `close` and reselect the inner text, so
/// wraps chain — `[` `[` builds a wikilink. One **undo group**: the replace is
/// a single transaction. `false`, touching nothing, without a selection of
/// some width.
pub fn wrap_selection(buf: &mut RopeBuffer, open: &str, close: &str) -> bool {
    let Some(((sr, sc), (er, ec))) = buf.selection_range() else {
        return false;
    };
    let Some(text) = buf.selection_text() else {
        return false;
    };
    buf.insert_str(format!("{open}{text}{close}"));
    // The open marker shifts columns on the first selected row only; columns
    // are chars, matching `selection_range`.
    let shift = open.chars().count();
    let inner_end_col = if sr == er { ec + shift } else { ec };
    buf.set_selection((sr, sc + shift), (er, inner_end_col));
    true
}

/// Insert `open` and `close` at the cursor and leave the cursor between them —
/// what Bold does with nothing selected: `****`, cursor in the middle.
pub fn insert_pair(buf: &mut RopeBuffer, open: &str, close: &str) {
    buf.insert_str(format!("{open}{close}"));
    for _ in 0..close.chars().count() {
        buf.move_cursor(CursorMove::Back);
    }
}

/// Smart Enter at the end of a row: continue a list marker (an ordered one
/// incremented), carry the indent, dedent an indent-only row, and clear an
/// empty list item — dedenting it first while it is indented. `true` when
/// handled, so the caller does not insert a plain newline; `false` mid-row,
/// with a selection of some width, or on a row that is neither indented nor a
/// list item.
pub fn smart_enter(buf: &mut RopeBuffer) -> bool {
    enum Action {
        ClearRow { chars: usize },
        InsertPrefix(String),
        Dedent,
    }
    // A mouse click leaves a zero-width selection active, so only a selection
    // of some width declines.
    if buf
        .selection_range()
        .is_some_and(|(start, end)| start != end)
    {
        return false;
    }
    let (row, action) = {
        let (row, col) = buf.cursor();
        let Some(line) = buf.row(row) else {
            return false;
        };
        let total_chars = line.chars().count();
        if col != total_chars {
            return false;
        }
        // ASCII whitespace, so byte index == char index here.
        let ws_end = markdown::leading_ws_byte_len(&line);
        let (ws, after_ws) = line.split_at(ws_end);
        let action = if let Some(marker_len) = markdown::list_marker_len(after_ws) {
            if after_ws.len() == marker_len {
                // An empty item: dedent while indented, then clear the marker
                // once fully unindented.
                if ws_end > 0 {
                    Action::Dedent
                } else {
                    Action::ClearRow { chars: total_chars }
                }
            } else {
                let marker = &after_ws[..marker_len];
                let next = increment_ordered_marker(marker).unwrap_or_else(|| marker.to_string());
                Action::InsertPrefix(format!("{ws}{next}"))
            }
        } else if ws_end > 0 && total_chars == ws_end {
            Action::Dedent
        } else if ws_end > 0 {
            Action::InsertPrefix(ws.to_string())
        } else {
            return false;
        };
        (row, action)
    };
    match action {
        Action::Dedent => {
            buf.indent_rows(row..=row, true);
        }
        Action::ClearRow { chars } => {
            buf.move_cursor(CursorMove::Head);
            buf.delete_str(chars);
        }
        Action::InsertPrefix(prefix) => {
            // Newline plus prefix is two history entries; one `edit()` scope
            // makes continuing a list one undo.
            buf.edit(|buf| {
                buf.insert_newline();
                buf.insert_str(prefix);
            });
        }
    }
    true
}

/// Move the cursor to the first heading whose text equals `heading`, at any
/// level — the OUTLINE drawer's jump. `false`, cursor untouched, when none
/// matches.
///
/// OUTLINE entries carry the extractor-rendered heading text (inline markup
/// resolved, closing ATX `#` dropped), so both sides are normalised before
/// comparing: ATX markers stripped, the common inline-emphasis characters
/// removed.
pub fn jump_to_heading(buf: &mut RopeBuffer, heading: &str) -> bool {
    fn normalise(text: &str) -> String {
        text.trim()
            .trim_end_matches('#')
            .trim()
            .replace(['*', '_', '`'], "")
    }
    let wanted = normalise(heading);
    let row = (0..buf.row_count()).find(|&row| {
        let Some(line) = buf.row(row) else {
            return false;
        };
        let t = line.trim_start();
        let stripped = t.trim_start_matches('#');
        stripped.len() != t.len() && normalise(stripped) == wanted
    });
    match row {
        Some(row) => buf.jump_to(row, 0),
        None => false,
    }
}

/// If `marker` is an ordered-list marker like `"3. "`, the next one (`"4. "`).
/// `None` for unordered markers or unrecognised input.
fn increment_ordered_marker(marker: &str) -> Option<String> {
    let trimmed = marker.trim_end_matches(' ');
    let dot = trimmed.strip_suffix('.')?;
    let n: u32 = dot.parse().ok()?;
    Some(format!("{}. ", n + 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ropetext::Text;

    fn buffer(text: &str) -> RopeBuffer {
        RopeBuffer::new(Text::from(text))
    }

    /// A buffer with the cursor at the very end of its text.
    fn at_end(text: &str) -> RopeBuffer {
        let mut buf = buffer(text);
        buf.move_cursor(CursorMove::Bottom);
        buf.move_cursor(CursorMove::End);
        buf
    }

    fn text(buf: &RopeBuffer) -> String {
        buf.text().to_string()
    }

    // ── surround / wrap ───────────────────────────────────────────────────

    #[test]
    fn surround_pair_maps_open_and_symmetric_chars() {
        assert_eq!(surround_pair('('), Some(("(", ")")));
        assert_eq!(surround_pair('['), Some(("[", "]")));
        assert_eq!(surround_pair('{'), Some(("{", "}")));
        assert_eq!(surround_pair('<'), Some(("<", ">")));
        assert_eq!(surround_pair('"'), Some(("\"", "\"")));
        assert_eq!(surround_pair('\''), Some(("'", "'")));
        assert_eq!(surround_pair('`'), Some(("`", "`")));
        assert_eq!(surround_pair('*'), Some(("*", "*")));
        assert_eq!(surround_pair('_'), Some(("_", "_")));
        assert_eq!(surround_pair('~'), Some(("~", "~")));
        assert_eq!(surround_pair(')'), None);
        assert_eq!(surround_pair(']'), None);
        assert_eq!(surround_pair('}'), None);
        assert_eq!(surround_pair('>'), None);
        assert_eq!(surround_pair('a'), None);
    }

    #[test]
    fn emphasis_marker_covers_bold_italic_and_strikethrough_only() {
        assert_eq!(emphasis_marker(TextAction::Bold), Some("**"));
        assert_eq!(emphasis_marker(TextAction::Italic), Some("*"));
        assert_eq!(emphasis_marker(TextAction::Strikethrough), Some("~~"));
        assert_eq!(emphasis_marker(TextAction::Underline), None);
        assert_eq!(emphasis_marker(TextAction::Link), None);
        assert_eq!(emphasis_marker(TextAction::Image), None);
        assert_eq!(emphasis_marker(TextAction::ToggleHeader), None);
        assert_eq!(emphasis_marker(TextAction::Header(1)), None);
    }

    #[test]
    fn wrap_reselects_the_inner_text_so_wraps_chain() {
        let mut buf = buffer("my note");
        assert!(buf.set_selection((0, 0), (0, 7)));
        assert!(wrap_selection(&mut buf, "[", "]"));
        assert_eq!(text(&buf), "[my note]");
        assert_eq!(buf.selection_range(), Some(((0, 1), (0, 8))));
        assert!(wrap_selection(&mut buf, "[", "]"));
        assert_eq!(text(&buf), "[[my note]]");
        assert_eq!(buf.selection_range(), Some(((0, 2), (0, 9))));
    }

    #[test]
    fn wrap_spans_a_multi_row_selection() {
        let mut buf = buffer("abc\ndef");
        assert!(buf.set_selection((0, 0), (1, 3)));
        assert!(wrap_selection(&mut buf, "(", ")"));
        assert_eq!(text(&buf), "(abc\ndef)");
        // The open marker shifts only the first row.
        assert_eq!(buf.selection_range(), Some(((0, 1), (1, 3))));
    }

    #[test]
    fn wrap_counts_columns_in_chars() {
        let mut buf = buffer("héllo🦀 x");
        assert!(buf.set_selection((0, 0), (0, 6))); // "héllo🦀" = 6 chars
        assert!(wrap_selection(&mut buf, "`", "`"));
        assert_eq!(text(&buf), "`héllo🦀` x");
        assert_eq!(buf.selection_range(), Some(((0, 1), (0, 7))));
    }

    #[test]
    fn wrap_handles_a_selection_made_right_to_left() {
        let mut buf = buffer("hello world");
        assert!(buf.jump_to(0, 5));
        buf.start_selection();
        assert!(buf.jump_to(0, 0));
        assert!(wrap_selection(&mut buf, "(", ")"));
        assert_eq!(text(&buf), "(hello) world");
        assert_eq!(buf.selection_range(), Some(((0, 1), (0, 6))));
    }

    #[test]
    fn wrap_uses_a_word_selection_as_it_stands() {
        let mut buf = buffer("hello world");
        buf.move_cursor(CursorMove::Head);
        buf.start_selection();
        buf.move_cursor(CursorMove::WordForward);
        assert!(wrap_selection(&mut buf, "~~", "~~"));
        assert_eq!(text(&buf), "~~hello ~~world");
    }

    #[test]
    fn wrap_handles_a_non_ascii_selection() {
        let mut buf = buffer("hello 你好 world");
        buf.move_cursor(CursorMove::Head);
        buf.move_cursor(CursorMove::WordForward);
        buf.start_selection();
        buf.move_cursor(CursorMove::WordForward);
        assert!(wrap_selection(&mut buf, "**", "**"));
        assert_eq!(text(&buf), "hello **你好 **world");
    }

    #[test]
    fn wrap_without_a_selection_touches_nothing() {
        let mut buf = at_end("hello");
        assert!(!wrap_selection(&mut buf, "(", ")"));
        assert_eq!(text(&buf), "hello");
        assert!(!buf.take_outcome().changed);
    }

    #[test]
    fn a_zero_width_selection_does_not_wrap() {
        let mut buf = buffer("hello");
        assert!(buf.jump_to(0, 2));
        buf.start_selection();
        assert!(!wrap_selection(&mut buf, "(", ")"));
        assert_eq!(text(&buf), "hello");
    }

    #[test]
    fn a_wrap_is_one_undo_group() {
        // The replace is a single transaction, so the gesture is one history
        // entry. Asserting what each undo *returns* is what makes this a claim
        // about grouping rather than about the final text.
        let mut buf = buffer("hello world");
        assert!(buf.set_selection((0, 0), (0, 5)));
        assert!(wrap_selection(&mut buf, "(", ")"));
        assert_eq!(text(&buf), "(hello) world");
        assert!(buf.undo(), "the wrap is one entry");
        assert_eq!(text(&buf), "hello world");
        assert!(!buf.undo(), "and has no second half left to take back");
    }

    #[test]
    fn insert_pair_leaves_the_cursor_between_the_markers() {
        let mut buf = at_end("hello");
        insert_pair(&mut buf, "**", "**");
        assert_eq!(text(&buf), "hello****");
        assert_eq!(buf.cursor(), (0, 7));
    }

    #[test]
    fn insert_pair_with_a_single_char_marker() {
        let mut buf = buffer("");
        insert_pair(&mut buf, "*", "*");
        assert_eq!(text(&buf), "**");
        assert_eq!(buf.cursor(), (0, 1));
    }

    // ── smart enter ───────────────────────────────────────────────────────

    #[test]
    fn smart_enter_continues_an_unordered_list() {
        let mut buf = at_end("- foo");
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "- foo\n- ");
    }

    #[test]
    fn smart_enter_increments_an_ordered_list() {
        let mut buf = at_end("1. foo");
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "1. foo\n2. ");
    }

    #[test]
    fn smart_enter_continues_an_indented_list() {
        let mut buf = at_end("  - foo");
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "  - foo\n  - ");
    }

    #[test]
    fn smart_enter_continues_a_list_with_non_ascii_content() {
        let mut buf = at_end("- 你好");
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "- 你好\n- ");
    }

    #[test]
    fn smart_enter_on_an_empty_list_marker_clears_the_row() {
        let mut buf = at_end("- ");
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "");
    }

    #[test]
    fn smart_enter_on_an_empty_indented_list_marker_dedents_keeping_the_marker() {
        let mut buf = at_end("    - ");
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "- ");
    }

    #[test]
    fn smart_enter_clears_an_empty_list_marker_once_fully_dedented() {
        let mut buf = at_end("    - ");
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "- ");
        buf.move_cursor(CursorMove::End);
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "");
    }

    #[test]
    fn smart_enter_carries_the_indent() {
        let mut buf = at_end("    body");
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "    body\n    ");
    }

    #[test]
    fn smart_enter_carries_an_existing_tab_indent() {
        // Carrying is not inserting: a tab the row already has is kept as it is.
        let mut buf = at_end("\tbody");
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "\tbody\n\t");
    }

    #[test]
    fn smart_enter_on_an_indent_only_row_dedents() {
        let mut buf = at_end("    ");
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "");
    }

    #[test]
    fn smart_enter_on_a_tab_only_row_dedents_one_tab() {
        let mut buf = at_end("\t\t");
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "\t");
    }

    #[test]
    fn smart_enter_declines_a_plain_row() {
        let mut buf = at_end("plain");
        assert!(!smart_enter(&mut buf));
        assert_eq!(text(&buf), "plain");
    }

    #[test]
    fn smart_enter_declines_mid_row() {
        let mut buf = buffer("- foo");
        assert!(buf.jump_to(0, 2));
        assert!(!smart_enter(&mut buf));
        assert_eq!(text(&buf), "- foo");
    }

    #[test]
    fn smart_enter_declines_a_selection_of_width() {
        let mut buf = at_end("- foo");
        assert!(buf.set_selection((0, 0), (0, 2)));
        assert!(!smart_enter(&mut buf));
        assert_eq!(text(&buf), "- foo");
    }

    #[test]
    fn a_zero_width_selection_does_not_stop_smart_enter() {
        // A mouse click leaves one behind.
        let mut buf = at_end("- foo");
        buf.start_selection();
        assert!(smart_enter(&mut buf));
        assert_eq!(text(&buf), "- foo\n- ");
    }

    #[test]
    fn continuing_a_list_is_one_undo_group() {
        let mut buf = at_end("- foo");
        assert!(smart_enter(&mut buf));
        assert!(buf.undo(), "newline plus marker is one entry");
        assert_eq!(text(&buf), "- foo");
        assert!(!buf.undo());
    }

    // ── heading jump ──────────────────────────────────────────────────────

    #[test]
    fn jump_to_heading_finds_any_level_and_normalises_markup() {
        let mut buf = buffer("intro\n# Top\nbody\n## **Sub** One ##\nmore\n");
        assert!(jump_to_heading(&mut buf, "Sub One"));
        assert_eq!(buf.cursor(), (3, 0));
        assert!(jump_to_heading(&mut buf, "Top"));
        assert_eq!(buf.cursor(), (1, 0));
    }

    #[test]
    fn an_unknown_heading_leaves_the_cursor_where_it_was() {
        let mut buf = buffer("intro\n# Top\nbody");
        assert!(buf.jump_to(2, 1));
        assert!(!jump_to_heading(&mut buf, "Nope"));
        assert_eq!(buf.cursor(), (2, 1));
    }

    #[test]
    fn a_hash_inside_a_row_is_not_a_heading() {
        let mut buf = buffer("see #tag here\n# Real");
        assert!(jump_to_heading(&mut buf, "Real"));
        assert_eq!(buf.cursor(), (1, 0));
        assert!(!jump_to_heading(&mut buf, "tag here"));
    }
}
```

- [ ] **Step 2: Declare the module and run its tests**

In `mod.rs`, add `pub mod markdown_edits;` to the module list, alphabetically (between `pub mod markdown;` and `pub mod nvim_decode;`). Then:

Run: `cargo test -p kimun-notes --lib markdown_edits:: 2>&1 | tail -15`
Expected: all 33 pass. (If `smart_enter_on_an_indent_only_row_dedents` fails on the borrow of `line`, the `(row, action)` block scoping above is what ends it — keep the block.)

- [ ] **Step 3: Replace the component's operations with wrappers**

In `mod.rs`, replace the whole of `wrap_selection`, `apply_text_action`, `smart_enter` and `jump_to_heading` (`:1115-1288`, four methods with their doc comments; `indent_lines` from Task 1 stays) with:

```rust
    /// Auto-surround: wrap the selection in `open`…`close`. A vim charwise
    /// Visual selection is inclusive, so it is widened by one char first
    /// (otherwise `ve` then Bold yields `**hell**o`). `false` — and nothing
    /// touched — without a selection or on the Nvim backend.
    fn wrap_selection(&mut self, open: &str, close: &str) -> bool {
        self.extend_visual_selection_inclusive();
        let Some(ta) = self.backend.as_textarea_mut() else {
            return false;
        };
        if !markdown_edits::wrap_selection(ta, open, close) {
            return false;
        }
        // Only here, past every `return false` above: this function is consulted
        // for each bare `( [ { < " ' ` * _ ~` keystroke, and the declining ones
        // fall through to ordinary typing, which must keep its run.
        self.interrupt_typing();
        self.after_edit();
        true
    }

    /// Bold / Italic / Strikethrough: wrap the selection in the marker, or with
    /// nothing selected insert a pair and leave the cursor between. No-op for
    /// other actions and on the Nvim backend.
    pub fn apply_text_action(&mut self, action: TextAction) {
        let Some(marker) = markdown_edits::emphasis_marker(action) else {
            return;
        };
        if self.wrap_selection(marker, marker) {
            return;
        }
        self.interrupt_typing();
        let Some(ta) = self.backend.as_textarea_mut() else {
            return;
        };
        markdown_edits::insert_pair(ta, marker, marker);
        self.after_edit();
    }

    /// Smart Enter — [`markdown_edits::smart_enter`] on the live buffer. `true`
    /// when handled, so the caller does not insert a plain newline; always
    /// `false` on the Nvim backend.
    pub fn smart_enter(&mut self) -> bool {
        let Some(ta) = self.backend.as_textarea_mut() else {
            return false;
        };
        if !markdown_edits::smart_enter(ta) {
            return false;
        }
        self.after_edit();
        true
    }

    /// The OUTLINE drawer's jump — [`markdown_edits::jump_to_heading`] on the
    /// live buffer. No-op on the Nvim backend.
    pub fn jump_to_heading(&mut self, heading: &str) {
        if let Some(ta) = self.backend.as_textarea_mut() {
            markdown_edits::jump_to_heading(ta, heading);
        }
    }
```

- [ ] **Step 4: Delete the moved helpers and re-point their callers**

In `mod.rs`:
- Delete `increment_ordered_marker` (`:113-119`), `selection_text` (`:134-139`), `selection_text_in` (`:141-158`), `surround_pair` (`:160-179`), and the free `set_selection` (`:181-197`), each with its doc comment. Keep `char_col_to_byte`.
- `copy_selection_to_clipboard`: `.and_then(|(range, ta)| selection_text_in(ta, range))` → `.and_then(|(range, ta)| ta.text_between(range.0, range.1))`.
- `extend_visual_selection_inclusive`: `set_selection(ta, start, end);` → `ta.set_selection(start, end);`.
- `paste_text`: `selection_text(&tb.ta)` → `tb.ta.selection_text()`.
- `handle_textarea_key`: `surround_pair(c)` → `markdown_edits::surround_pair(c)`.
- Run `grep -n -E 'selection_text|surround_pair|increment_ordered_marker|set_selection\(ta' tui/src/components/text_editor/mod.rs` and fix any site the list above missed.

In `plain_keys.rs`, replace the last paragraph of the module doc (`:14-17`) with:

```rust
//! What is deliberately *not* here: anything needing more than the buffer. The
//! clipboard chords reach the OS; `Tab` indents whole rows, `Enter` may continue
//! a markdown list, and an opening bracket typed over a selection wraps it — the
//! component routes those, ahead of this table, to the buffer's **indent step**
//! and to `markdown_edits`.
```

- [ ] **Step 5: Move the tests**

In `mod.rs`'s `mod tests`, **delete** these tests (they now live in `markdown_edits::tests` / `rope_buffer::indent_tests`): `surround_pair_maps_open_and_symmetric_chars`, `wrap_spans_multiline_selection`, `wrap_handles_multibyte_selection`, `wrap_with_reversed_selection_direction`, `wrap_undo_is_one_step_back_to_original`, `jump_to_heading_moves_cursor_to_heading_line`, `bold_action_with_no_selection_inserts_pair_and_centers_cursor`, `italic_action_with_no_selection_inserts_single_pair`, `strikethrough_action_with_selection_wraps_text`, `bold_action_wraps_non_ascii_selection`, `bold_action_wraps_selected_text`, `indent_no_selection_indents_current_line`, `indent_midline_selection_keeps_text_before_and_selection`, `indent_with_selection_indents_all_touched_lines`, `dedent_removes_leading_indent`, `dedent_no_leading_whitespace_is_noop_for_that_line`, and all thirteen `smart_enter_*` tests.

**Keep** (they test the component's routing and mirror): `typing_open_paren_with_selection_wraps_it`, `wrap_keeps_selection_on_inner_text`, `chained_brackets_build_a_wikilink`, `symmetric_chars_wrap_and_chain`, `closing_char_replaces_selection`, `open_char_without_selection_inserts_normally`, `text_action_keeps_selection_on_inner_text`, `bold_undo_is_one_step_back_to_original`, `unsupported_text_action_is_noop`, `a_selection_ending_at_column_zero_leaves_that_row_alone` (Task 1), and everything unrelated (`linkable_url_*`, `try_build_markdown_link_*`, find-bar, follow-target, dirty-tracking tests).

**Add**, next to `unsupported_text_action_is_noop`:

```rust
    #[test]
    fn tab_indents_the_cursor_row_and_backtab_dedents_it() {
        let mut editor = make_editor();
        editor.set_text("foo".to_string());
        let tx = dummy_tx();
        let tab = key(KeyCode::Tab, KeyModifiers::NONE);
        let _ = editor.handle_input(&InputEvent::Key(tab), &tx);
        assert_eq!(editor.get_text(), "    foo");
        assert!(editor.is_dirty(), "an indent is an edit");
        let back = key(KeyCode::BackTab, KeyModifiers::SHIFT);
        let _ = editor.handle_input(&InputEvent::Key(back), &tx);
        assert_eq!(editor.get_text(), "foo");
    }

    #[test]
    fn enter_at_the_end_of_a_list_item_continues_it() {
        let mut editor = make_editor();
        editor.set_text("- foo".to_string());
        {
            let ta = get_ta(&mut editor);
            ta.move_cursor(CursorMove::End);
        }
        let tx = dummy_tx();
        let enter = key(KeyCode::Enter, KeyModifiers::NONE);
        let _ = editor.handle_input(&InputEvent::Key(enter), &tx);
        assert_eq!(editor.get_text(), "- foo\n- ");
        assert!(editor.is_dirty());
    }
```

(`key(code, mods)` is the existing helper at `mod.rs:2957`; `dummy_tx`, `get_ta`, `make_editor` exist.)

- [ ] **Step 6: Run the editor suite and the gates**

Run: `cargo test -p kimun-notes --lib text_editor 2>&1 | tail -20`
Expected: all pass. Count check: `cargo test -p kimun-notes --lib text_editor::tests 2>&1 | grep -E 'test result'` shows 29 fewer tests than before Task 3 plus 2 added; `markdown_edits::tests` shows 33.

Then:

```bash
cargo clippy -p kimun-notes --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p kimun-notes
grep -rn -E 'fn (selection_text|selection_text_in|surround_pair|increment_ordered_marker|set_selection)\b' tui/src/components/text_editor/mod.rs
```
Expected: clean, clean, and the last grep prints nothing. Then `git add -N tui/src/components/text_editor/markdown_edits.rs`.

---

### Task 4: Delete `cursor_tuple`

**Files:**
- Modify: `tui/src/components/text_editor/mod.rs` (`cursor_tuple` `:29-34` and its remaining callers), `vim.rs`, `vim_tests.rs`, `vim_objects.rs`, `backend.rs`

**Interfaces:**
- Consumes: `RopeBuffer::cursor() -> (usize, usize)`.
- Removes: `pub(crate) fn cursor_tuple(ta: &RopeBuffer) -> (usize, usize)`.

- [ ] **Step 1: Rewrite every call site**

Write this to `<scratchpad>/cursor_tuple.sh` and run it with `bash` (the `rtk` proxy mangles the parentheses otherwise):

```bash
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
d=tui/src/components/text_editor
sed -i -E 's/super::super::cursor_tuple\(&([A-Za-z0-9_]+)\)/\1.cursor()/g' $d/vim_tests.rs
sed -i -E 's/super::cursor_tuple\(&?([A-Za-z0-9_.]+)\)/\1.cursor()/g' $d/vim.rs $d/vim_objects.rs $d/backend.rs
sed -i -E 's/\bcursor_tuple\(&?([A-Za-z0-9_.]+)\)/\1.cursor()/g' $d/mod.rs
grep -rn 'cursor_tuple' tui/src || echo "no call sites left"
```
Expected: the final grep lists only the definition in `mod.rs` (the `fn` line and its doc comment).

- [ ] **Step 2: Delete the definition**

In `mod.rs`, delete the doc comment and the function:

```rust
/// Convert `TextArea::cursor()` from the library's `DataCursor` newtype to a
/// plain `(row, col)` tuple — the neutral interchange type shared with the
/// Nvim backend (whose `NvimSnapshot::cursor` is already a tuple).
pub(crate) fn cursor_tuple(ta: &rope_buffer::RopeBuffer) -> (usize, usize) {
    ta.cursor()
}
```

Run: `grep -rn cursor_tuple tui/src` — Expected: nothing.

- [ ] **Step 3: Build, format, test**

```bash
cargo fmt --all
cargo test -p kimun-notes --lib 2>&1 | tail -5
cargo clippy -p kimun-notes --all-targets -- -D warnings
```
Expected: compiles, every test passes, clippy clean. `cargo fmt` may re-wrap a few of the rewritten lines; that is expected.

- [ ] **Step 4: Run the full gate**

Run the seven commands from Global Constraints. Expected: all clean; `cargo test --workspace` green.

---

## Self-review

- **Spec coverage.** D1 → Task 1 step 3 (doc) + CONTEXT (done). D2 → Task 3. D3 → Task 1 (buffer) + Task 2 (vim) + Task 1 step 6 (Tab). D4 → Task 1 tests, Task 3 step 5. D5 → ADR (done). `cursor_tuple` → Task 4. `selection_text`/`set_selection` duplicates → Task 1 (methods) + Task 3 step 4 (deletions).
- **Placeholders.** None: every step carries its code; the deletion lists name every test.
- **Type consistency.** `indent_rows(RangeInclusive<usize>, bool) -> bool` is used with `row..=last` in Tasks 1, 2, 3. `text_between((usize,usize),(usize,usize)) -> Option<String>` matches the `copy_selection_to_clipboard` call (`range` is a pair of pairs). `after_edit() -> bool` is called for effect only. `markdown_edits::wrap_selection(&mut RopeBuffer, &str, &str) -> bool`, `insert_pair(&mut RopeBuffer, &str, &str)`, `smart_enter(&mut RopeBuffer) -> bool`, `jump_to_heading(&mut RopeBuffer, &str) -> bool`, `emphasis_marker(TextAction) -> Option<&'static str>` — all match their wrapper call sites.
- **Ordering.** Task 1 must precede 2 and 3 (both call `indent_rows`; 3 calls `after_edit`, `selection_text`, `text_between`). Task 4 last: it touches sites Task 3 deletes. Tasks 2 and 3 are independent of each other.
