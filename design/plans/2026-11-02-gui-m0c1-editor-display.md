# GUI M0c-1 — Editor display, semantic runs Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make "what the editor draws" terminal-free: the markdown spanner emits semantic **runs** instead of theme-styled ratatui spans, code-box and overlay passes work on those runs, a frame producer returns an `EditorFrame`, and the view's state moves into the Logic layer as `EditorDisplay`. The TUI paints that frame and its output stays cell-for-cell identical.

**Architecture:** `logic::editor::markdown` gains a `Role` vocabulary and a `Run { text, role, mods, code_box, overlays }`; the spanner's mapping functions and `render_runs` live there. `logic::editor::overlay` owns `Overlay`/`OverlayKind`/`OverlaySet`. `logic::editor::display::EditorDisplay` owns every logic field of today's `MarkdownEditorView` and produces `EditorFrame`. The TUI keeps `components::text_editor::view::MarkdownEditorView` as a thin wrapper (`EditorDisplay` + `applied_cursor_style` + `last_cursor_screen`) and a painter that maps `Role → Style` through `Theme`. No `Theme` ever enters `logic/`.

**Tech Stack:** Rust 2024, ratatui (TUI side only), insta snapshots.

**Spec:** `design/adr/0049-the-gui-is-a-sibling-frontend-over-shared-modules.md`, and the facts in `design/plans/2026-11-02-gui-m0c-inventory-view.md` (read it: every line number below comes from it, at commit `d48cdeae`; always locate code by name, not number). Prior plans for method: M0a and M0b in `plans/`.

**Decisions already taken (do not reopen):** runs carry **owned `String`** text; the logic struct is **`EditorDisplay`** and its output **`EditorFrame`** ("view" is reserved for drawer views); the find bar and autocomplete are **not** part of this plan (they are decoupled just before the milestones that need them); the suspected bug in `click_to_logical_u16` (it falls back to `self.cursor_vrow` as a gutter column) is **not** fixed here — this plan is behaviour-identical, the bug gets its own failing test and its own fix.

## Global Constraints

- **Nothing user-visible changes.** The 51 insta snapshots in `tui/tests/editor_render_snapshots.rs` and the 4 tests in `tui/tests/editor_overlay_cells.rs` must pass **unchanged**; no `*.snap.new` file may appear (`find tui -name '*.snap.new'` must print nothing after every test run; run snapshot tests with `INSTA_UPDATE=no`). Test-name list identical before/after every task (capture command below); baselines now: `cargo test -p kimun-notes --lib` **2453 passed, 9 ignored**, `cargo test -p kimun-gui` **4 passed**, `cargo nextest run --workspace --no-fail-fast` **3762 passed, 22 skipped**.
- `tui/src/logic/` must not name `ratatui`, `crossterm`, `egui`, `eframe`, nor import `crate::components`, `crate::app::`, `crate::app_screen` (`bash .github/scripts/check-logic-layer.sh`). **`Theme` and `Style` never appear in `logic/`.**
- No re-export shims: repoint importers (src, tests, benches). Plain `mv`; **no git write commands** (the user commits himself). IDE diagnostics go stale after moves; `cargo` is authoritative.
- Verify **after each task**, including `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace` (moved docs with intra-doc links to things left behind break this gate — turn such links into plain code spans) and `cargo check --profile bench --workspace --all-targets` (benches use the view's public API).
- Moves are **verbatim** (docs, derives, bodies) except the edits the task lists. Never hardcode `.md` or `/`; no filesystem operations are touched.
- Cold-lint before the final gates: `find core server tui gui -name '*.rs' -print0 | xargs -0 touch`.
- Test-name capture used by every task:
  ```bash
  cargo test -p kimun-notes --lib -- --list 2>/dev/null | grep ': test' | sed 's/: test//' | sed 's/.*:://' | sort > "$OUT"
  ```
  (New tests added by a task are *additions*: `diff before after` must show only `>` lines for the new test names and nothing removed.)
- Full gate set (Task 6): `cargo fmt --all -- --check`; `bash .github/scripts/check-logic-layer.sh`; the ropetext/server_client boundary grep from `.github/workflows/check.yml`; `python3 .github/scripts/check-host-fs.py`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo check --profile bench --workspace --all-targets`; `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`; `cargo nextest run --workspace --no-fail-fast`; `cargo fmt --all -- --check` again, last.

## Review Focus

1. **Painted cells identical**: any change to the insta snapshots or the overlay-cell tests is a bug, not an update. Reviewers run them with `INSTA_UPDATE=no`.
2. **Exactness traps** the semantic form must preserve (each needs a test, Tasks 2–3): revealed segments carry **no** modifiers; the code-box pad run has a background but **no** foreground; a zero-width `PreviewCurrent` overlay is widened to one cell; on a blockquote row overlays start at `blockquote_sigil_end` plus the gutter inset while the cursor uses the plain visual start column; the horizontal-rule row is as wide as the width given to the renderer.
3. **`Role` is a bijection with `span_style`'s arms**: every `(Option<ElementKind>, sigil)` pair maps to exactly one `Role` and the TUI's `role_style` returns exactly the old style (Task 2 pins it for every pair against the old function before it is replaced).
4. **Overlay stacking**: several overlays on one cell restyle in `OverlayKind` declaration order, and duplicates of one kind collapse (idempotent restyle) — `OverlaySet` must iterate in `Ord` order (Task 3 test).
5. **No `Theme` or terminal type in `logic/`** and no stale `crate::components` import there; the guard passes.
6. **Stable external surface** (integration tests and benches compile with only import-path changes): `MarkdownEditorView::{new, update(&EditorSnapshot, Rect), render(&mut Frame, Rect, &Theme, bool, Option<CursorShape>), set_overlays, last_parse_was_incremental, parsed_buffer_kinds, parsed_buffer_lines, note_damage, take_pending_full_parse/layout, install_full_parse/layout}` and `Overlay::new`.

---

### Task 1: Lift the pure dependencies into `logic/`

**Files:**
- Create: `tui/src/logic/editor/markdown/reveal.rs`, `tui/src/logic/text_match.rs`
- Move: `tui/src/components/text_editor/widener_metrics.rs` → `tui/src/logic/editor/widener_metrics.rs`
- Modify: `tui/src/components/text_editor/markdown/spanner.rs`, `tui/src/components/preview_highlight.rs`, `tui/src/logic/mod.rs`, `tui/src/logic/editor/mod.rs`, `tui/src/logic/editor/markdown/mod.rs`, importers (compiler-guided: `components/text_editor/view.rs`, `components/note_browser/*`, `components/preview_pane.rs`, `app/mod.rs`, benches)

**Interfaces:**
- Produces: `logic::editor::markdown::reveal::{rendered_cursor_col_with, rendered_col_with_reveal, visible_positions_with, rendered_col_to_logical_with}` with the exact signatures of the spanner's methods (see inventory §4); `logic::text_match::match_ranges` (+ its private helper `collect_needle`); `logic::editor::widener_metrics::{BailReason, METRICS, SuccessPath, dump_if_enabled}`. `MarkdownSpanner::{those four}` stay as one-line delegating methods (the snapshot test calls `MarkdownSpanner::rendered_col_with_reveal` / `rendered_col_to_logical_with` by path).

- [ ] **Step 1: Baseline** — `OUT=.superpowers/m0c1-t1-before.txt` (command in Global Constraints); `INSTA_UPDATE=no cargo test -p kimun-notes --tests 2>&1 | grep -E '^test result' > .superpowers/m0c1-int-before.txt`.
- [ ] **Step 2: Move the mapping functions.** Cut from `markdown/spanner.rs` the four public mapping fns (`rendered_cursor_col_with`, `rendered_col_with_reveal`, `visible_positions_with`, `rendered_col_to_logical_with`) and the private helpers they use (`draws_nothing`, `row_reveals_whole`, `visible_positions_raw`) into `reveal.rs` as free `pub fn`s (helpers `pub(super)`/private as before). Add `pub mod reveal;` in `logic/editor/markdown/mod.rs`. In `spanner.rs`, each of the four becomes
  ```rust
  pub fn rendered_col_with_reveal(/* same params */) -> usize {
      crate::logic::editor::markdown::reveal::rendered_col_with_reveal(/* same args */)
  }
  ```
  (same for the other three). `render_with` keeps calling the private helpers it needs: if it calls `draws_nothing`/`row_reveals_whole`/`visible_positions_raw`, make those `pub(crate)` in `reveal.rs` and call them from there. The 5 pure mapping tests in `spanner.rs` keep calling `MarkdownSpanner::…` and need no change.
- [ ] **Step 3: Move `match_ranges`.** Cut `match_ranges` and `collect_needle` (verbatim) from `components/preview_highlight.rs` into `logic/text_match.rs`; add `pub mod text_match;` to `logic/mod.rs`; repoint users (`view.rs`, `note_browser/preview_pane`, anything `grep -rn match_ranges tui` finds). If `match_ranges` or `collect_needle` mentions ratatui, STOP and report BLOCKED.
- [ ] **Step 4: Move `widener_metrics.rs`** with plain `mv`; add `pub mod widener_metrics;` to `logic/editor/mod.rs`; repoint `view.rs` (`super::widener_metrics::…`), `app/mod.rs` (`dump_if_enabled`), `benches/*` doc/imports. Pre-flight: `grep -n 'ratatui\|crossterm\|crate::components' tui/src/components/text_editor/widener_metrics.rs` must print nothing (else BLOCKED).
- [ ] **Step 5: Verify**
  ```bash
  OUT=.superpowers/m0c1-t1-after.txt   # capture, then:
  diff .superpowers/m0c1-t1-before.txt .superpowers/m0c1-t1-after.txt && echo NAMES_SAME
  cargo test -p kimun-notes --lib 2>&1 | grep passed | tail -1            # 2453 passed, 9 ignored
  INSTA_UPDATE=no cargo test -p kimun-notes --tests 2>&1 | grep -E '^test result' | diff - .superpowers/m0c1-int-before.txt
  find tui -name '*.snap.new'                                              # must print nothing
  bash .github/scripts/check-logic-layer.sh && echo GUARD_OK
  RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
  cargo check --profile bench --workspace --all-targets
  cargo clippy -p kimun-notes --all-targets -- -D warnings
  ```
  Expected: `NAMES_SAME`; counts unchanged (integration `finished in` timing lines may differ: compare the `N passed` numbers); no `.snap.new`; `GUARD_OK`; docs, bench check, clippy clean. `rustfmt --edition 2024` only the files you touched.

---

### Task 2: Semantic spanner — `Role`, `Run`, `render_runs`

**Files:**
- Create: `tui/src/logic/editor/markdown/runs.rs`
- Modify: `tui/src/logic/editor/markdown/mod.rs`, `tui/src/components/text_editor/markdown/spanner.rs`, `tui/src/components/text_editor/markdown_style.rs`

**Interfaces:**
- Consumes (Task 1): the `reveal` functions.
- Produces (in `logic::editor::markdown::runs`):
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
  pub enum Role {
      Plain,                       // no element, not a sigil region
      Sigil,                       // markers / hidden-syntax region (gray)
      Revealed,                    // an expanded element or a whole revealed row (gray, NO modifiers)
      Rule,                        // horizontal rule drawn as ─×width
      CodeText,                    // text inside a fenced block (force_raw)
      CodeBoxPad,                  // trailing pad of a code box (added in Task 3; defined here)
      BlockquoteBar,               // the │ gutter
      Element(ElementKind),        // Bold, Italic, Strikethrough, InlineCode, Link, Image, Blockquote, WikiLink, Label, and non-sigil headings
      ElementSigil(ElementKind),   // the marker region of HeadingH1 | HeadingH2 | HeadingH3
  }
  impl Role {
      /// The role for the spanner's old `(kind, is_sigil_region)` key. Exactly the
      /// distinctions `span_style` made: the sigil flag matters only for `None`
      /// and the three heading kinds.
      pub fn for_style(kind: Option<ElementKind>, sigil_region: bool) -> Role;
  }
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct Run {
      pub text: String,       // OWNED (decision 3)
      pub role: Role,
      pub mods: u8,           // MOD_BOLD | MOD_ITALIC | MOD_STRIKE, unchanged
  }
  pub fn render_runs(
      content: &str, logical_line: &str, parsed: &ParsedLine,
      visual_start_col: usize, cursor_col: Option<usize>,
      is_first_visual_line: bool, force_raw: bool, available_width: u16,
  ) -> Vec<Run>;
  ```
  (`ElementKind` must be `Copy + Eq + Hash`; if it lacks a derive, add it — it is a fieldless enum.) In `markdown_style.rs`: `pub(super) fn role_style(role: Role, theme: &Theme) -> Style`; `span_style` stays callable.

- [ ] **Step 1: Write the failing pin tests (TUI side, `markdown_style.rs` tests)** — before any implementation, this test compares the new mapping against the *existing* `span_style` for every key and two themes:
  ```rust
  #[test]
  fn role_style_reproduces_span_style_for_every_key() {
      use crate::logic::editor::markdown::{ElementKind, runs::Role};
      let kinds = [
          ElementKind::Bold, ElementKind::Italic, ElementKind::Strikethrough,
          ElementKind::InlineCode, ElementKind::Link, ElementKind::Image,
          ElementKind::HeadingH1, ElementKind::HeadingH2, ElementKind::HeadingH3,
          ElementKind::Blockquote, ElementKind::WikiLink, ElementKind::Label,
      ];
      let themes = [Theme::default(), crate::settings::themes::Theme::default_light_or_other()];
      for theme in &themes {
          for sigil in [false, true] {
              assert_eq!(role_style(Role::for_style(None, sigil), theme), span_style(None, sigil, theme));
              for k in kinds {
                  assert_eq!(
                      role_style(Role::for_style(Some(k), sigil), theme),
                      span_style(Some(k), sigil, theme),
                      "{k:?} sigil={sigil}"
                  );
              }
          }
      }
  }
  ```
  Use any second, visibly different `Theme` available in the code base (look at `settings/themes/builtin*.rs` for a built-in constructor; if the second theme is awkward, build one from `Theme::default()` with `bg`/`fg`/`accent` changed) — the point is that the mapping is not accidentally constant. Run: `cargo test -p kimun-notes --lib role_style_reproduces` → FAIL to compile (`Role`/`role_style` missing).
- [ ] **Step 2: Add `Role`, `Run` and `for_style`** in `runs.rs` (`pub mod runs;` in `markdown/mod.rs`). `for_style`: `(None,true)→Sigil`, `(None,false)→Plain`, `(Some(k @ (HeadingH1|HeadingH2|HeadingH3)), true)→ElementSigil(k)`, `(Some(k), _)→Element(k)`.
- [ ] **Step 3: Add `role_style` and re-express `span_style`.** In `markdown_style.rs` implement `role_style` by moving each arm of the existing `span_style` under the matching role (Plain → `fg`; Sigil, Revealed, Rule → `gray`; CodeText → `fg`; BlockquoteBar → `blockquote_bar`; CodeBoxPad → `Style::default()`; each `Element(kind)`/`ElementSigil(kind)` → that kind's existing arm). Do **not** delete `span_style` yet. Run the Step 1 test → PASS.
- [ ] **Step 4: `render_runs`.** Copy the body of `MarkdownSpanner::render_with` (spanner.rs, name-anchored) into `runs.rs::render_runs`, replacing every style construction by a role per this table (these are the seven sites from the inventory):

  | in `render_with` | role |
  |---|---|
  | HR row under the caret (gray span of `content`) | `Rule`'s revealed twin → use `Role::Sigil` (same style as before: gray) |
  | HR rule (`"─".repeat(available_width)`) | `Role::Rule` |
  | force_raw text (borrowed or tab-expanded owned) | `Role::CodeText`, mods 0 |
  | blockquote gutter (`blockquote_gutter(d)`) | `Role::BlockquoteBar`, mods 0 |
  | expanded / whole-row reveal segment | `Role::Revealed`, **mods 0** |
  | element segment (`span_style(kind, is_sigil) + mods`) | `Role::for_style(kind, is_sigil)`, `mods` as computed |
  | image placeholder | `Role::Element(ElementKind::Image)`, mods 0 |

  Text is copied into owned `String`s. Helpers the body calls live in `reveal.rs` (Task 1) or are already logic. No `Theme`, `Style` or `Span` in the file.
- [ ] **Step 5: Make `render_with` a thin painter.** In `spanner.rs`:
  ```rust
  pub fn render_with<'a>(/* unchanged params, incl. theme */) -> Vec<Span<'a>> {
      render_runs(content, logical_line, parsed, visual_start_col, cursor_col,
                  is_first_visual_line, force_raw, available_width)
          .into_iter()
          .map(|r| Span::styled(r.text, role_style(r.role, theme).add_modifier(mask_to_modifier(r.mods))))
          .collect()
  }
  ```
  (`Span::styled` takes `String`; the `'a` lifetime is satisfied by `'static`.) Then rewrite `span_style` as `role_style(Role::for_style(kind, sigil_region), theme)` — it now has a single implementation — and keep the Step 1 test (it becomes a tautology, so **delete it** and replace with the logic-level bijection test below).
- [ ] **Step 6: Logic-level tests in `runs.rs`** (the "exactness trap" guards, no Theme):
  ```rust
  #[test] fn revealed_segments_carry_no_modifiers() { /* **bold** with caret inside: every Revealed run has mods == 0 */ }
  #[test] fn hr_rule_is_as_wide_as_the_width_given() { /* "---", cursor off row, width 12 -> one Rule run of 12 '─' */ }
  #[test] fn force_raw_is_code_text_with_tabs_expanded() { /* "\tx" at TAB_STOP */ }
  #[test] fn bold_text_is_element_bold_with_bold_mask() { /* hidden markers => Sigil/Plain? assert the text run is Role::Element(Bold), mods has MOD_BOLD */ }
  #[test] fn for_style_is_injective_on_distinct_styles() { /* all 13x2 keys; Role::for_style(Some(HeadingH1), false) != ...(true); Bold sigil flag ignored: for_style(Some(Bold), true) == for_style(Some(Bold), false) */ }
  ```
  Fill the bodies using the spanner's existing tests as a guide (they already build `ParsedLine::parse(..)` and call the render helpers); mirror the 11 `Modifier`-asserting tests in `markdown_style.rs` (`strikethrough_renders_with_crossed_out_modifier`, `bold_without_cursor_hides_markers`, `italic_link_is_italic`, …) as role/mods assertions in `runs.rs` **without deleting the originals**.
- [ ] **Step 7: Verify** — same command block as Task 1 Step 5 (plus names: the after-list must equal before **plus** the new tests, nothing removed). The 48 `markdown_style` tests and 10 spanner tests pass unchanged; all 51 snapshots unchanged.

---

### Task 3: Overlays and the code-box pass work on runs

**Files:**
- Create: `tui/src/logic/editor/overlay.rs`
- Modify: `tui/src/logic/editor/mod.rs`, `tui/src/logic/editor/markdown/runs.rs`, `tui/src/components/text_editor/view.rs`, `tui/src/components/text_editor/mod.rs`, `tui/tests/editor_overlay_cells.rs`

**Interfaces:**
- Consumes (Task 2): `Role`, `Run`.
- Produces:
  ```rust
  // logic::editor::overlay
  #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
  pub enum OverlayKind { TaskBox, TaskDone, Needle, Match, Selection, CurrentMatch, Preview, PreviewCurrent } // declaration order = stacking order, as today
  impl OverlayKind { pub const ALL: [OverlayKind; 8]; }
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct Overlay { /* fields exactly as view.rs today: row, start/end logical cols, kind */ }
  impl Overlay { pub fn new(/* unchanged */) -> Self }
  #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
  pub struct OverlaySet(u8);
  impl OverlaySet {
      pub fn insert(&mut self, kind: OverlayKind);
      pub fn contains(self, kind: OverlayKind) -> bool;
      pub fn iter(self) -> impl Iterator<Item = OverlayKind>;   // ascending OverlayKind order
  }
  // logic::editor::markdown::runs — Run gains two fields:
  pub struct Run { pub text: String, pub role: Role, pub mods: u8, pub code_box: bool, pub overlays: OverlaySet }
  pub fn box_runs(runs: Vec<Run>, box_width: u16) -> Vec<Run>;
  pub fn mark_overlay(runs: Vec<Run>, cols: std::ops::Range<usize>, kind: OverlayKind) -> Vec<Run>;
  ```
  TUI (in `view.rs`, replacing `OverlayKind::restyle`/`cursor_fg`/`apply_code_box`/`restyle_over_range` call sites): `fn overlay_style(kind: OverlayKind, theme: &Theme, style: Style) -> Style` (the six `restyle` arms verbatim), `fn run_style(run: &Run, theme: &Theme) -> Style`.

- [ ] **Step 1: Failing tests first (logic).**
  ```rust
  #[test] fn overlay_set_iterates_in_kind_order_and_dedups() {
      let mut s = OverlaySet::default();
      s.insert(OverlayKind::Selection); s.insert(OverlayKind::TaskBox); s.insert(OverlayKind::Selection);
      assert_eq!(s.iter().collect::<Vec<_>>(), vec![OverlayKind::TaskBox, OverlayKind::Selection]);
  }
  #[test] fn mark_overlay_splits_runs_at_the_column_boundaries() { /* runs ["hello ", "world"], mark cols 3..8 Match => "hel","lo ","wor" (+ "ld") with Match on the middle two only */ }
  #[test] fn mark_overlay_counts_wide_clusters_as_two_cells() { /* "a😀b" mark 1..3 covers exactly the emoji */ }
  #[test] fn box_runs_pads_to_width_with_a_background_only_pad_run() { /* [Plain "ab"] box_width 6 => runs all code_box=true, then CodeBoxPad "    " code_box=true */ }
  #[test] fn box_runs_measures_emoji_clusters_at_full_width() { /* mirrors apply_code_box_measures_emoji_cluster_at_full_width */ }
  ```
  Mirror the three existing Span-level tests (`selection_highlight_respects_emoji_cluster_width`, `apply_code_box_sets_bg_and_pads_to_width`, `apply_code_box_measures_emoji_cluster_at_full_width`) — port their fixtures, assert on `Run` fields instead of `Span.style`. Run → FAIL (types missing).
- [ ] **Step 2: Move `Overlay`/`OverlayKind`** (verbatim, minus `restyle` and `cursor_fg`) from `view.rs` to `logic/editor/overlay.rs`; add `OverlaySet`. Repoint importers (`text_editor/mod.rs`, `tests/editor_overlay_cells.rs` → `kimun_notes::logic::editor::overlay::{Overlay, OverlayKind}`). No re-export from `view.rs`.
- [ ] **Step 3: Port the passes to `runs.rs`.** `box_runs` = `apply_code_box`'s logic (width accounting with `cluster_width_at` and tab stops; pad when `width < box_width`) with `.bg(code_bg)` replaced by `code_box = true` and the pad span replaced by a `CodeBoxPad` run (`code_box: true`, `mods: 0`, `overlays: default`). `mark_overlay` = `restyle_over_range`'s splitting (cluster-aware via `byte_offset_for_display_width` / `string_display_width`; allocating owned prefix/mid/suffix runs) with the restyle replaced by `overlays.insert(kind)` on the middle part. Keep each function's width model exactly as in the originals (the inventory notes they differ: tab-stop-aware vs plain display width). Move `byte_offset_for_display_width` with them.
- [ ] **Step 4: Rewire `render` in `view.rs`.** Per visible line: `runs = render_runs(..)` (no theme) → `if let Some(bw) = code_box_width[row] { runs = box_runs(runs, bw) }` → for each matching overlay, sorted by kind, with the existing rendered-column computation (`effective_start_col`, `gutter_off`, zero-width `PreviewCurrent` widened to 1 cell): `runs = mark_overlay(runs, start..end, kind)` → `Line::from(runs.iter().map(|r| Span::styled(r.text.clone(), run_style(r, theme))))` where
  ```rust
  fn run_style(run: &Run, theme: &Theme) -> Style {
      let mut s = role_style(run.role, theme).add_modifier(mask_to_modifier(run.mods));
      if run.code_box { s = s.bg(code_bg(theme)); }       // the exact color apply_code_box used
      for kind in run.overlays.iter() { s = overlay_style(kind, theme, s); }
      s
  }
  ```
  For a `CodeBoxPad` run `role_style` is `Style::default()` and the code-box background gives exactly the old pad style (bg only, no fg). Delete `apply_code_box`, `restyle_over_range` and the Span-level tests that were ported in Step 1. `render_with` in `spanner.rs` remains for the existing 58 markdown tests (they do not go through `render`).
- [ ] **Step 5: Verify** — Task 1 Step 5 block. **The 51 snapshots and 4 overlay-cell tests must pass untouched.** Names: previous list + the new tests − the three ported Span-level tests (removed on purpose: say so in the report with their replacement names); everything else identical.

---

### Task 4: Frame producer; `Rect` out of `update`

**Files:**
- Modify: `tui/src/components/text_editor/view.rs`; `tui/src/logic/editor/mod.rs` (new `frame.rs`)
- Create: `tui/src/logic/editor/frame.rs`

**Interfaces:**
- Consumes (Tasks 2–3): `Run`, overlays, `box_runs`, `mark_overlay`.
- Produces:
  ```rust
  // logic::editor::frame
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct FrameRow { pub logical_row: usize, pub first: bool, pub runs: Vec<Run> }
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct EditorFrame {
      pub rows: Vec<FrameRow>,
      /// Pane-relative cursor cell (col, row), `None` when unfocused, empty, or off-screen.
      pub cursor: Option<(u16, u16)>,
  }
  // on MarkdownEditorView (still in view.rs this task)
  pub fn frame(&self, width: u16, focused: bool) -> EditorFrame;
  pub fn update_sized(&mut self, snapshot: &EditorSnapshot, width: u16, height: u16);
  // unchanged public surface:
  pub fn update(&mut self, snapshot: &EditorSnapshot, rect: Rect);   // = update_sized(snapshot, rect.width, rect.height)
  pub fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, focused: bool, cursor_shape: Option<CursorShape>);
  ```

- [ ] **Step 1: Failing logic-level test.** In `view.rs` tests (they move in Task 5), add
  ```rust
  #[test]
  fn frame_has_one_row_per_visible_visual_line_and_a_pane_relative_cursor() {
      let mut v = make_view_for_lines(&["alpha", "beta"]);   // helper at view.rs ~2312; adapt to the real helper signature
      // cursor at (1, 2): row "beta" col 2, focused
      let f = v.frame(40, true);
      assert_eq!(f.rows.len(), 2);
      assert_eq!(f.rows[1].runs.iter().map(|r| r.text.as_str()).collect::<String>(), "beta");
      assert_eq!(f.cursor, Some((2, 1)));
      assert_eq!(v.frame(40, false).cursor, None);
  }
  ```
  Run → FAIL (`frame` missing).
- [ ] **Step 2: Extract `frame()`.** Move `render`'s per-row pipeline (window materialisation through `Line` construction, minus the final `Paragraph`/Style mapping) and the cursor-cell computation (`rendered_cursor_col_with` + viewport math, *without* adding `rect.x/rect.y`) into `frame(width, focused)`. The window of owned row strings stays a local `Vec<String>`; runs own their text (decision 3), so the frame needs no borrows. `render` becomes: `let frame = self.frame(rect.width, focused);` → build `Vec<Line>` with `run_style` → the same `Paragraph::new(Text::from(lines)).style(theme.base_style())` → if `frame.cursor` is `Some((c, r))`: `f.set_cursor_position(rect.x + c, rect.y + r)`, `self.last_cursor_screen = Some((rect.x + c, rect.y + r))` → the unchanged cursor-shape `execute!` block. The `width` passed to `frame` is `rect.width` (the HR rule width; see Review Focus 2).
- [ ] **Step 3: `update_sized`.** Rename the body of `update` to `update_sized(snapshot, width, height)` (uses only `rect.width`/`.height` today); `update(snapshot, rect)` delegates. Callers do not change.
- [ ] **Step 4: Verify** — Task 1 block. Snapshots untouched; `frame_has_one_row…` passes; benches still compile (they call `update(.., Rect)`).

---

### Task 5: `EditorDisplay` moves into the Logic layer

**Files:**
- Create: `tui/src/logic/editor/display.rs`
- Modify: `tui/src/components/text_editor/view.rs` (becomes the thin TUI wrapper), `tui/src/logic/editor/mod.rs`, `tui/src/components/text_editor/mod.rs`, benches and integration tests (imports)

**Interfaces:**
- Consumes (Tasks 1–4): `reveal`, `text_match`, `widener_metrics`, `Run`/overlays, `frame.rs`.
- Produces:
  ```rust
  // logic::editor::display
  pub struct EditorDisplay { /* the 26 LOGIC fields of today's MarkdownEditorView (inventory §1), unchanged */ }
  impl EditorDisplay {
      pub fn new() -> Self;
      pub fn update_sized(&mut self, snapshot: &EditorSnapshot, width: u16, height: u16);
      pub fn frame(&self, width: u16, focused: bool) -> EditorFrame;
      // + every currently-pub method of MarkdownEditorView except update(Rect)/render, unchanged:
      // set_overlays, set_needles, note_damage, note_bulk_edit, clear_visual_goal, move_cursor_visually,
      // scroll_by, follow_cursor, click_at_screen, take_pending_full_parse, install_full_parse,
      // take_pending_full_layout, install_full_layout, last_parse_was_incremental,
      // parsed_buffer_kinds, parsed_buffer_lines, row_hints (free fn), ...
  }
  pub enum CursorShape { Bar, Block }      // moved from view.rs (pure)
  // TUI, components::text_editor::view
  pub struct MarkdownEditorView { inner: EditorDisplay, applied_cursor_style: Option<CursorShape>, pub last_cursor_screen: Option<(u16, u16)> }
  impl Deref for MarkdownEditorView { type Target = EditorDisplay; /* + DerefMut */ }
  impl MarkdownEditorView {
      pub fn new() -> Self;
      pub fn update(&mut self, snapshot: &EditorSnapshot, rect: Rect);
      pub fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, focused: bool, cursor_shape: Option<CursorShape>);
  }
  ```
  `ParseState`, `TextChangeKind`, `PendingLayout`, `PendingLayoutJob`, `SplicePath`, `RenderedCacheRebuild`, `try_incremental_parse` and all private helpers move with the struct.

- [ ] **Step 1: Pre-flight** (must all print nothing, else BLOCKED and report): `grep -n 'ratatui\|crossterm\|Theme\|crate::components' tui/src/components/text_editor/view.rs` outside the render/paint/wrapper code you expect to remain (list what remains in the report); the `Rect`-taking `update` is already a wrapper from Task 4.
- [ ] **Step 2: Move.** Cut the struct, its supporting types, `impl` blocks and free fns (everything except `render`, `overlay_style`, `run_style`, the cursor-shape `execute!` handling, `applied_cursor_style`, `last_cursor_screen`) into `display.rs`, renaming `MarkdownEditorView` → `EditorDisplay` in the moved code. `#[derive(Clone)]` stays. The `pub` fields `layout`, `text_snapshot`, `cursor_snapshot` stay `pub` this task (tests read them) — narrowing is a follow-up.
- [ ] **Step 3: The TUI wrapper.** `view.rs` keeps only: the wrapper struct above, `new()` (builds `EditorDisplay::new()`), `update(snapshot, rect)` (calls `update_sized`), `render(...)` (calls `self.frame(..)` from `Deref`, paints, sets `last_cursor_screen`/cursor shape), `overlay_style`, `run_style`, and the 2 TestBackend tests. `components/text_editor/mod.rs` keeps calling the same method names through `Deref`. `parse_state`-style internals are no longer visible from the TUI: if `mod.rs` reaches into a field, make a tiny `pub` accessor on `EditorDisplay` and report it.
- [ ] **Step 4: Move the tests.** The ~69 pure-data tests and the `widener_soak` module move to `display.rs` (they read private fields); replace `Rect`-based helpers (`rect()`, `update_view`, `make_view_for_lines`) with `(width, height)` and `update_sized`. The three tests that touch ratatui output stay in `view.rs`: `code_box_background_reaches_rendered_cells`, `render_does_not_panic_on_stale_cursor_past_line_count`, plus the new painter test below. Names unchanged (module path changes only).
- [ ] **Step 5: A painter test that pins the new seam.** In `view.rs` tests: render a one-line buffer containing an overlay and a code box through `MarkdownEditorView::render` on a `TestBackend` and assert the cell styles equal `run_style` of the frame's runs (guards against the painter drifting from the frame).
- [ ] **Step 6: Repoint** `components/text_editor/mod.rs`, `tests/editor_render_snapshots.rs`, `tests/editor_overlay_cells.rs`, `tests/incremental_property.rs`, `benches/editor_parse.rs` imports of moved items (`ParsedBuffer`, `Overlay`, `OverlayKind`, `CursorShape` → logic paths; `MarkdownEditorView` stays in `components::text_editor::view`).
- [ ] **Step 7: Verify** — Task 1 block, plus `grep -rn 'Theme\|Style\b\|ratatui\|crossterm' tui/src/logic/editor/{display,frame,overlay}.rs tui/src/logic/editor/markdown/runs.rs | grep -v '^[^:]*:[0-9]*: *//'` prints nothing, and `grep -rn 'crate::components' tui/src/logic` prints nothing. `cargo test -p kimun-notes --lib` total unchanged (2453 + net new tests from Tasks 2–5; state the exact number in the report).

---

### Task 6: Record the vocabulary and run every gate

**Files:**
- Modify: `CONTEXT.md`, `design/adr/0049-the-gui-is-a-sibling-frontend-over-shared-modules.md`

- [ ] **Step 1: CONTEXT.md** — add to `### GUI` (after **Renderer**), in the repo's format and tone:
  ```md
  **Editor display**:
  The editor's drawing state in the **Logic layer** (`EditorDisplay`): parse state, wrap layout, viewport and scroll, per-row caches, overlays as data. Given a width and a height it produces an **Editor frame**; it never sees a terminal or a theme.
  _Avoid_: view (collides with **drawer view**), editor view, render state.

  **Editor frame**:
  What the editor shows right now, without any styling decision: the visible rows, each a sequence of **runs** (text, a semantic role, bold/italic/strike modifiers, whether it sits in a code box, which overlays cover it), plus the cursor cell relative to the pane. A **Renderer** maps roles to its own colours and paints it.
  _Avoid_: screen buffer, render output, styled lines.
  ```
- [ ] **Step 2: ADR-0049** — under Decision §4 add one sentence: markdown spans carry semantic `Role`s in owned `Run`s and the editor's per-frame output is an `EditorFrame`; the TUI painter maps `Role → Style`. Under Consequences add: per-frame allocations are one `String` per run (owned text, accepted); `EditorDisplay` is where the future GUI's Edit surface gets layout, caret cell and hit-testing; the find bar and autocomplete core are decoupled later, just before the milestones that need them; `click_to_logical_u16`'s gutter-inset fallback is a known separate bug.
- [ ] **Step 3: Gates** — run the full gate set in Global Constraints, in order, after the cold-lint `touch`. Expected: every command exits 0; `cargo nextest run` reports **3762 + net-new passed, 22 skipped**; no `*.snap.new` anywhere; `kimun-gui` 4 passed. Delete `.superpowers/m0c1-*` scratch files.

---

## Self-review

- **Spec coverage:** decision 1 (M0c-1 = view + spanner to runs; find bar and autocomplete deferred) → Tasks 1–5, Goal and "Decisions already taken"; decision 2 (view as its own logic type that Editor and the nvim arm both hold) → Task 5 produces `EditorDisplay` as a standalone type — the later carve (M0c-2) decides ownership; decision 3 (owned text) → `Run.text: String`; decision 4 (bug separate) → noted in header and ADR consequence; decision 5 (names) → `EditorDisplay`/`EditorFrame`, CONTEXT terms in Task 6.
- **Placeholders:** Task 2 Step 6 and Task 3 Step 1 list test names with one-line intents and point at the existing tests to port rather than inventing fixture code I cannot see; every behaviour they pin is spelled out in the intent line. The moved code itself is "verbatim cut" with name anchors for the same reason as M0b.
- **Type consistency:** `Role`, `Run` (3 fields in Task 2, 5 in Task 3 — Task 3 lists the added fields), `OverlayKind`/`OverlaySet`, `box_runs`/`mark_overlay`, `EditorFrame`/`FrameRow`, `update_sized`, `EditorDisplay` are named identically wherever they recur. `render_with` keeps its signature throughout, so the 58 existing spanner/markdown_style tests and the snapshot test's `MarkdownSpanner::…` calls need no edits.
- **Review Focus coverage:** 1 → every task's verify step; 2 → Task 2 Step 6, Task 3 Steps 1/4, Task 4 Step 2; 3 → Task 2 Steps 1 and 6; 4 → Task 3 Step 1; 5 → Task 5 Step 7; 6 → Task 5 Steps 3 and 6.
