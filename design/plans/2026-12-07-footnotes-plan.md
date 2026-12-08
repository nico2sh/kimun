# Footnotes in the editor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Both apps draw a footnote marker as its label, open a footnote peek on a follow, and jump between a marker and its definition.

**Architecture:** Core gets a footnote module: line scanners for a marker and a definition, a label key, and a whole-note model. The shared editor parser tags markers and definition labels with two new element kinds through the existing sigil and Reveal machinery. A broken marker gets a new overlay kind. The display derives it on every frame for the visible rows, from a set of defined labels. So far rows redraw without a re-parse. The follow logic and the peek content live in the shared logic layer. Each app draws its own peek.

**Tech Stack:** Rust, `kimun_core`, and `kimun-notes`, which is the `tui` crate with the shared logic layer. Also ratatui for the terminal app, GPUI with gpui-kit for the desktop app, and pulldown-cmark 0.13 with its options unchanged.

**Spec:** `design/specs/2026-12-07-footnotes-design.md`, with its amendment of 2026-12-07. ADR: `design/adr/0075-footnotes-render-in-the-editor-with-a-peek.md`. Glossary: Footnote, Footnote peek, Follow target in `CONTEXT.md`.

## Global Constraints

- Work on a branch named `footnotes`, made from `main` before Task 1. The user makes every commit. No task commits.
- If the tests of a task pass and these gates are green, the task is done. Run clippy and the tests through `rtk proxy`, and read the tail of the output:
  - `cargo fmt --all -- --check` (run it again last)
  - `rtk proxy cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo check --profile bench --workspace --all-targets`
  - `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`
  - `python3 .github/scripts/check-host-fs.py`
  - `bash .github/scripts/check-logic-layer.sh`
  - `python3 .github/scripts/check-design-records.py`
  - Re-read `.github/workflows/check.yml` for any gate added since.
- Run the terminal tests with `rtk proxy cargo test -p kimun-notes --lib <filter>`. Run the desktop tests with `rtk proxy cargo test -p kimun-gui --bin kimun-gui <filter>`. Never `--lib` for the desktop crate.
- Code in `tui/src/logic/` has no ratatui types and no GPUI types.
- Core keeps pulldown-cmark options as they are. The editor parser keeps `PARSER_OPTIONS = Options::ENABLE_STRIKETHROUGH`.
- The nvim backend gets no footnote styling, no footnote follow and no peek.
- Labels match by `footnote_label_key`: trim, collapse every whitespace run to one space, lowercase.
- Peek sizes: at most 60 columns wide in the terminal app, border included. The desktop peek is 60 editor cells wide (60 × `CellMetrics::width()`, as the autocomplete popup measures). At most 10 inner rows in both apps, the "Go to definition" row included.
- Peek copy, exact: the row reads `Go to definition`. A broken marker reads ``No definition for `[^label]` `` with the label as written.
- Link menu items, exact labels: `Peek footnote`, `Go to definition`, `Go to reference`, `Copy label`. No menu letters, like every other Link menu item.
- `Copy label` copies the marker as written in syntax, `[^label]`, and flashes the existing `LABEL_COPIED` text.
- User-facing text follows the simple-english style: short sentences, no contractions, no em-dashes.

## Review Focus

- A one-word definition, `[^woz]: Wozniak`. Pulldown-cmark reads it as a link reference definition: the line emits no text and `[^woz]` turns into a link. The definition line must still draw, and the marker must be a footnote, not a link. Test in Task 2.
- A label in another case or spacing, `[^Woz  Mem]` with `[^woz mem]:`. The marker is not broken and the peek finds the definition. Tests in Task 1 and Task 3.
- Text in the middle of typing: `[^`, `[^wo`, `[^]`, `[^ ]`. None of them is a marker, and nothing turns red. Also `[^x](url)` stays a link. Test in Task 1.
- A large note on the async full parse path. Until the real parse lands, no marker draws as broken. After it lands, broken markers show without another edit. Test in Task 3.
- A facet view chunk whose marker has its definition in another chunk, or in a chunk the facets hide. The marker draws in the link color, and the peek shows the definition. Test in Task 8.

---

## File Structure

- `core/src/note/footnotes.rs` (create): label key, line scanners, the whole-note model `Footnotes`. Exported through `kimun_core::note::scan`.
- `core/src/note/content_extractor.rs` (modify): make `code_char_ranges` and `frontmatter_end_byte` visible to `footnotes.rs` (`pub(in crate::note)`).
- `tui/src/logic/editor/markdown/mod.rs`, `detect.rs`, `parsed_buffer.rs` (modify): two element kinds and their detection.
- `tui/src/logic/editor/overlay.rs`, `display.rs` (modify): the `BrokenFootnote` overlay, the defined-label set, the facet override.
- `tui/src/logic/editor/claim.rs`, `editor.rs` (modify): footnote follow targets, the trail, the jumps.
- `tui/src/logic/editor/footnote.rs` (create): peek content, sizes and copy, shared by both apps.
- `tui/src/components/text_editor/markdown_style.rs`, `view.rs` (modify): terminal colors.
- `tui/src/components/text_editor/footnote_peek.rs` (create): the terminal peek state and drawing.
- `tui/src/components/text_editor/mod.rs`, `tui/src/app_screen/editor.rs`, `tui/src/logic/doc_meta.rs` (modify): terminal key, mouse and follow wiring, footer hints.
- `gui/src/theme.rs` (modify): desktop colors.
- `gui/src/workspace/footnote_peek.rs` (create): `FootnotePeekView` and the workspace methods that open, place, route keys to and close the peek.
- `gui/src/workspace/footnote_peek_tests.rs` (create): desktop peek tests.
- `gui/src/editor_view.rs`, `gui/src/editor_view/pointer.rs`, `read_only.rs` (modify): emit footnote follows with an anchor.
- `gui/src/workspace/follow.rs`, `link_menu.rs`, `link_menu_tests.rs`, `facet.rs`, `facet_group.rs`, `facet/chunks.rs`, `facet_tests.rs` (modify): desktop follow, Link menu and facet wiring.
- `docs/content/using-kimun/tui.md`, `docs/content/using-kimun/desktop-app.md` (modify): user docs.

## Task 1: Core footnote model

**Files:**
- Create: `core/src/note/footnotes.rs` (tests in a `#[cfg(test)] mod tests` at its end)
- Modify: `core/src/note/mod.rs` (add `mod footnotes;` and re-export in `pub mod scan`), `core/src/note/content_extractor.rs` (visibility only)

**Interfaces:**
- Consumes: `frontmatter_lines`, `frontmatter_end_byte`, `code_char_ranges` (the same zones `ExclusionZones` uses).
- Produces, all re-exported from `kimun_core::note::scan`:
  - `pub fn footnote_label_key(label: &str) -> String`
  - `pub struct FootnoteSpan { pub start: usize, pub end: usize, pub label: std::ops::Range<usize>, pub key: String }`. Char columns in one line. For a marker, `start..end` covers `[^label]`. For a definition, it covers `[^label]:`. `label` covers the label text only.
  - `pub fn footnote_marker_spans(line: &str) -> Vec<FootnoteSpan>`
  - `pub fn footnote_definition_span(line: &str) -> Option<FootnoteSpan>`
  - `pub struct FootnoteMarker { pub line: usize, pub span: FootnoteSpan }`
  - `pub struct FootnoteDefinition { pub line: usize, pub span: FootnoteSpan, pub text_col: usize, pub lines: std::ops::Range<usize>, pub text: String }`. `text_col` is the char column where the definition text starts on `line`. `lines` runs from `line` through the last continuation line. `text` is the definition text with the continuation indent removed, lines joined by `\n`.
  - `pub struct Footnotes` with `pub fn of(text: &str) -> Self`, `markers(&self) -> &[FootnoteMarker]`, `definitions(&self) -> &[FootnoteDefinition]`, `definition(&self, key: &str) -> Option<&FootnoteDefinition>` (the first one), `first_marker(&self, key: &str) -> Option<&FootnoteMarker>`, `marker_at(&self, line: usize, col: usize) -> Option<&FootnoteMarker>`, `definition_at(&self, line: usize, col: usize) -> Option<&FootnoteDefinition>` (col inside `span`), `defined_keys(&self) -> std::collections::BTreeSet<String>`.

Syntax rules that the tests pin:
- A label is one or more characters, with no `[`, `]`, or line break, and not all whitespace.
- A marker is `[^label]`, not preceded by `\` or `!`, and not followed by `(`. A definition start at the line start is not a marker.
- A definition is `[^label]:` after at most 3 spaces of indent at the line start.
- A continuation line is indented by 4 or more spaces, or by a tab. If the next non-blank line is a continuation line, the blank lines before it belong to the definition. A non-indented line or another definition ends it.
- Lines split on `\n`, and a trailing `\r` is dropped, as `frontmatter_lines` counts them.
- `Footnotes::of` skips markers and definitions whose start byte is in the front matter or in a code zone (fenced, indented, inline).

- [ ] **Step 0: Create the branch**

Run: `git switch -c footnotes`. Expected: `Switched to a new branch 'footnotes'`, with the spec, ADR and `CONTEXT.md` changes still in the working tree.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn label_key_folds_case_and_spaces() {
    assert_eq!(footnote_label_key("  Woz \t Mem "), "woz mem");
}

#[test]
fn marker_spans_hide_nothing_but_find_the_label() {
    let spans = footnote_marker_spans("see [^wozniak-supermemo] for more");
    assert_eq!(spans.len(), 1);
    assert_eq!((spans[0].start, spans[0].end), (4, 24));
    assert_eq!(spans[0].label, 6..23);
    assert_eq!(spans[0].key, "wozniak-supermemo");
}

#[test]
fn half_typed_and_link_shapes_are_not_markers() {
    for line in ["[^", "a [^wo", "a [^]", "a [^ ]", "a [^x](https://e.org)", "a \\[^x]", "a ![^x]"] {
        assert!(footnote_marker_spans(line).is_empty(), "{line:?}");
    }
}

#[test]
fn a_definition_start_is_not_a_marker() {
    assert!(footnote_marker_spans("[^woz]: Wozniak").is_empty());
    let def = footnote_definition_span("   [^Woz]: Wozniak").unwrap();
    assert_eq!((def.start, def.end), (3, 10));
    assert_eq!(def.key, "woz");
    assert!(footnote_definition_span("    [^woz]: indented code").is_none());
}

#[test]
fn the_model_pairs_markers_with_the_first_definition() {
    let text = "a [^Woz  Mem] b [^nope]\n\n[^woz mem]: Wozniak\n    more text\n\n    and more\nplain\n\n[^woz mem]: second\n";
    let f = Footnotes::of(text);
    assert_eq!(f.markers().len(), 2);
    let def = f.definition("woz mem").unwrap();
    assert_eq!(def.line, 2);
    assert_eq!(def.lines, 2..6);
    assert_eq!(def.text, "Wozniak\nmore text\n\nand more");
    assert_eq!(def.text_col, 12);
    assert!(f.definition("nope").is_none());
    assert_eq!(f.defined_keys().into_iter().collect::<Vec<_>>(), ["woz mem"]);
    assert_eq!(f.first_marker("woz mem").unwrap().line, 0);
    assert_eq!(f.marker_at(0, 5).unwrap().span.key, "woz mem");
    assert!(f.definition_at(2, 3).is_some());
}

#[test]
fn code_and_front_matter_hold_no_footnotes() {
    let text = "---\nnote: [^fm]\n---\n`[^code]` x\n\n```\n[^fence]: x\n```\n\n    [^indented]\n";
    let f = Footnotes::of(text);
    assert!(f.markers().is_empty());
    assert!(f.definitions().is_empty());
}

#[test]
fn crlf_lines_count_like_lf() {
    let f = Footnotes::of("a [^x]\r\n\r\n[^x]: def\r\n");
    assert_eq!(f.definition("x").unwrap().line, 2);
    assert_eq!(f.definition("x").unwrap().text, "def");
}
```

- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-core footnotes`. Expected: compile errors for the missing items.

- [ ] **Step 3: Implement the module**

Write the scanners as plain char walks, not a pulldown-cmark parse, so the editor parser and the model share one syntax. `Footnotes::of` walks the lines, runs both scanners on each, and drops a span whose start byte is before `frontmatter_end_byte(text)` or inside a `code_char_ranges(text)` zone.

- [ ] **Step 4: Run the tests and see them pass**

Run: `rtk proxy cargo test -p kimun-core footnotes`. Expected: all pass. Then run the gates.

## Task 2: The parser tags markers and definition labels

**Files:**
- Modify: `tui/src/logic/editor/markdown/mod.rs` (`ElementKind`), `detect.rs` (`detect_footnotes`), `parsed_buffer.rs` (call it, extend the label overlap guard), `tui/src/components/text_editor/markdown_style.rs` (`role_style`), `gui/src/theme.rs` (`role_style`)
- Test: `tui/src/logic/editor/markdown/mod.rs` tests, `tui/src/logic/editor/markdown/runs.rs` tests

**Interfaces:**
- Consumes: `footnote_marker_spans`, `footnote_definition_span` from Task 1.
- Produces:
  - `ElementKind::FootnoteMarker` and `ElementKind::FootnoteDefinition`.
  - `pub(crate) fn detect_footnotes(line: &str, in_code_block: bool, content_vis: &mut [bool], elements: &mut Vec<Element>)` in `detect.rs`.

Rules for `detect_footnotes`:
- If `in_code_block` is true, it does nothing. Pass `line_in_code_block[row]`.
- It skips a span that overlaps an `InlineCode` element.
- It removes any `Link` element that covers a marker span. If the slice holds a one-word definition, pulldown-cmark makes such a shortcut link.
- For a marker, it hides `[^` and `]` and shows the label.
- For a definition, it hides `[^`, `]` and `:` and shows the label. If every char after the `:` is hidden, it shows them all. That is the link reference definition case.
- Call it in the per-line post-pass before `detect_wikilinks`. Add both kinds to the overlap guard of the `#label` scan.
- Both apps draw both kinds in `theme.link_color()`, with no underline. The terminal app uses `markdown_style.rs`, and the desktop app uses `gui/src/theme.rs`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_marker_shows_only_its_label() {
    let line = "see [^woz] for more";
    let p = ParsedLine::parse(line);
    let e = p.elements.iter().find(|e| e.kind == ElementKind::FootnoteMarker).unwrap();
    assert_eq!((e.start_char, e.end_char), (4, 10));
    let shown: String = line.chars().zip(&p.content_vis).filter(|(_, v)| **v).map(|(c, _)| c).collect();
    assert_eq!(shown, "see woz for more");
}

#[test]
fn a_definition_label_hides_brackets_and_colon() {
    let line = "[^woz]: Wozniak, *Supermemo*";
    let p = ParsedLine::parse(line);
    assert!(p.elements.iter().any(|e| e.kind == ElementKind::FootnoteDefinition && e.end_char == 7));
    assert!(p.elements.iter().any(|e| e.kind == ElementKind::Italic));
    assert!(!p.content_vis[0] && !p.content_vis[1] && !p.content_vis[5] && !p.content_vis[6]);
}

#[test]
fn a_one_word_definition_still_draws_and_its_marker_is_no_link() {
    let buf = ParsedBuffer::parse_lines(&["a [^woz] b".into(), String::new(), "[^woz]: Wozniak".into()]);
    assert!(buf.lines[0].elements.iter().all(|e| e.kind != ElementKind::Link));
    assert!(buf.lines[0].elements.iter().any(|e| e.kind == ElementKind::FootnoteMarker));
    assert!(buf.lines[2].content_vis[8..].iter().all(|v| *v), "definition text visible");
}

#[test]
fn footnotes_in_code_stay_plain() {
    let buf = ParsedBuffer::parse_lines(&["`[^a]`".into(), "```".into(), "[^b]: x".into(), "```".into()]);
    for line in &buf.lines {
        assert!(line.elements.iter().all(|e| !matches!(e.kind, ElementKind::FootnoteMarker | ElementKind::FootnoteDefinition)));
    }
}
```

In `runs.rs` tests, add `a_marker_reveals_raw_under_the_cursor`. Call `render_runs` on `"see [^woz] x"` once with `cursor_col: Some(6)` and once with `None`. With the cursor, the joined run text must contain `[^woz]`. Without it, the text must be `see woz x`, and a run with `Role::Element(ElementKind::FootnoteMarker)` must hold `woz`.

- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-notes --lib markdown`. Expected: compile errors for the new kinds.

- [ ] **Step 3: Implement the kinds, the detector, and the two `role_style` arms**

Fix every non-exhaustive `match` on `ElementKind` that the compiler reports.

- [ ] **Step 4: Run the tests and see them pass**

Run: `rtk proxy cargo test -p kimun-notes --lib markdown`, then the whole `--lib` suite, then `rtk proxy cargo test -p kimun-gui --bin kimun-gui`. Expected: all pass, including every existing styling test. Then run the gates.

## Task 3: Broken markers and the defined-label set

This task answers the spec's open question on far rows. The parse result never holds the broken state, so no far row needs a re-parse. The display keeps a set of defined label keys. After each change of the parse state, it rebuilds the set. On every frame, `derive_content_overlays` derives a `BrokenFootnote` overlay for the visible rows. Overlays are rebuilt on every `update_sized`, and the desktop row cache hashes them, so both apps redraw a row whose color changed.

**Files:**
- Modify: `tui/src/logic/editor/overlay.rs`, `tui/src/logic/editor/display.rs`, `tui/src/components/text_editor/view.rs` (`overlay_style`), `gui/src/theme.rs` (`run_style`)
- Test: `tui/src/logic/editor/display.rs` tests

**Interfaces:**
- Consumes: `ElementKind::FootnoteMarker`, `ElementKind::FootnoteDefinition`, `footnote_label_key`.
- Produces:
  - `OverlayKind::BrokenFootnote`, first in stacking order (index 0). Shift the other indexes and update `ALL`.
  - `EditorDisplay::footnote_defined(&self, key: &str) -> bool`.
  - `EditorDisplay::set_footnote_keys(&mut self, keys: Option<std::collections::BTreeSet<String>>)`. `Some` replaces the display's own set. The facet view uses it in Task 8. `None` returns to the own set.

Rules:
- The display rebuilds its own set after every parse or splice in `update_sized`, and in `install_full_parse`. It walks the `FootnoteDefinition` elements of all rows, skips front matter rows, and keys each label with `footnote_label_key`.
- While the parse state is the placeholder, `footnote_defined` answers true, so nothing turns red before the real parse lands.
- In `derive_content_overlays`, a `FootnoteMarker` whose key is not defined gets `BrokenFootnote` over the whole element, with the same skips as `FollowTarget`: not under the caret, not on a force-raw row, not on a row revealed whole. Both footnote kinds also get the `FollowTarget` overlay.
- The terminal app paints `BrokenFootnote` as fg `theme.red`. The desktop app paints it as fg `error(theme)`.

- [ ] **Step 1: Write the failing tests**

Model the tests on the existing display tests that call `update_sized` and read `frame()` runs.
- `a_marker_turns_red_when_its_definition_goes_and_back_when_it_returns`. Use the text `"a [^x] b\n\n[^x]: def"`. The cursor is on row 2. After the first frame, no run on row 0 carries `BrokenFootnote`. Delete row 2 through the incremental path. Now the run that holds `x` on row 0 carries `BrokenFootnote`. Type `[^x]: def` back. The overlay is gone. Row 0 is never in the re-parsed range, so this tests the far-row case.
- `a_label_in_another_case_is_defined`. `"a [^X  Y] b\n\n[^x y]: def"` gives no `BrokenFootnote`.
- `no_marker_is_broken_before_the_full_parse_lands`. Install a placeholder parse state, as the large-buffer path does. Expect no `BrokenFootnote`. Then call `install_full_parse` with the real buffer. A marker with no definition is now broken, with no edit in between.
- `the_facet_override_decides_definedness`. Use the text `"a [^x] b"` and `set_footnote_keys(Some(["x".into()].into()))`. No overlay. With `Some(empty)`, the marker is broken.

- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-notes --lib display`. Expected: compile errors.

- [ ] **Step 3: Implement the overlay kind, the set, the override, and the two painter arms**

- [ ] **Step 4: Run the tests and see them pass**

Run the `--lib` suite and the desktop suite. Expected: all pass. Then run the gates.

## Task 4: Follow targets, peek content, and jumps in the shared logic

**Files:**
- Create: `tui/src/logic/editor/footnote.rs` (register it in `tui/src/logic/editor/mod.rs`)
- Modify: `tui/src/logic/editor/claim.rs`, `tui/src/logic/editor/editor.rs`
- Test: `tui/src/logic/editor/footnote.rs` tests, `tui/src/logic/editor/editor.rs` tests

**Interfaces:**
- Consumes: `Footnotes`, `footnote_label_key` (Task 1), `EditorDisplay::footnote_defined` (Task 3).
- Produces:
  - In `FollowTarget`:
    - `FootnoteMarker { label: String, row: usize, col: usize, defined: bool }`
    - `FootnoteDefinition { label: String, row: usize, col: usize }`
    - `label` is as written, without `[^`, `]` and `:`. `row` and `col` are the span start in the text of the editor that made the target. `defined` comes from `EditorDisplay::footnote_defined`, so a facet chunk answers for the whole note.
  - In `footnote.rs`:
    - `pub const PEEK_MAX_COLS: u16 = 60;`
    - `pub const PEEK_MAX_ROWS: u16 = 10;`
    - `pub const GO_TO_DEFINITION: &str = "Go to definition";`
    - `pub fn missing_message(label: &str) -> String`, which returns ``No definition for `[^{label}]` ``.
    - `pub enum PeekContent { Definition { label: String, text: String, line: usize, col: usize }, Missing { label: String } }`.
    - `impl PeekContent { pub fn for_label(note_text: &str, label: &str) -> Self; pub fn label(&self) -> &str }`. `line` and `col` give where the definition text starts.
  - On `Editor`:
    - `follow_target_at_cursor` and `follow_target_at_screen` check footnotes first, through `Footnotes::of(text)`.
    - `pub fn footnote_peek(&self, label: &str) -> PeekContent`
    - `pub fn jump_to_footnote_definition(&mut self, label: &str, from: (usize, usize)) -> bool`. It records the trail from `from` and moves the cursor to the definition text start. It scrolls the cursor into view, as `find_bar.rs` does with `CursorMove::Jump` and `display.follow_cursor()`.
    - `pub fn jump_to_footnote_reference(&mut self, label: &str) -> bool`. If the trail key matches and `marker_at` still finds a marker with that key at the trail position, it uses the trail. Otherwise it uses `first_marker`. If no marker exists, it returns false. The cursor goes to the marker start.
    - `pub fn forget_footnote_trail(&mut self)`.

Trail rule (spec rule 22): only `jump_to_footnote_definition` replaces the trail. If an app follows a link or a label, it calls `forget_footnote_trail` first. Opening a peek does not touch the trail.

`follow_target_in_line` stays unaware of footnotes, because the nvim backend uses it.

- [ ] **Step 1: Write the failing tests**

In `editor.rs` tests, use `make_editor`, `set_text` and `place_cursor_at_col`:
- `the_cursor_on_a_marker_follows_a_footnote`. Use `"a [^Woz] b\n\n[^woz]: def"` with the cursor at (0, 4). Expect `FootnoteMarker { label: "Woz", row: 0, col: 2, defined: true }`.
- `the_cursor_on_a_definition_label_follows_back`. The cursor at (2, 3) gives `FootnoteDefinition { label: "woz", row: 2, col: 0 }`.
- `a_marker_in_inline_code_follows_nothing`.
- `jump_to_definition_then_back_returns_to_the_marker_the_user_came_from`. Use `"[^a] x [^a]\n\n[^a]: def"`. Jump from (0, 7). The cursor is at (2, 6). Jump back. The cursor is at (0, 7).
- `jump_back_without_a_trail_goes_to_the_first_marker`. The cursor is at (0, 0).
- `jump_back_after_the_marker_is_gone_falls_back_to_the_first_marker`. Jump from (0, 7). Delete the second marker. Jump back. The cursor is at (0, 0).
- `forget_footnote_trail_drops_the_remembered_marker`.
- `jump_back_from_an_unused_definition_does_nothing`. It returns false, and the cursor does not move.

In `footnote.rs` tests:
- `peek_content_for_a_broken_label_is_missing`. Check that `missing_message("x")` equals ``"No definition for `[^x]`"``.
- `peek_content_holds_the_whole_definition_text`. Use continuation lines.

- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-notes --lib footnote`. Expected: compile errors.

- [ ] **Step 3: Implement**

Add the arms that the compiler asks for in the existing `match` on `FollowTarget`. For now, a follow on a footnote does nothing in `app_screen/editor.rs`, `gui/src/workspace/follow.rs`, `gui/src/editor_view/pointer.rs`, `gui/src/workspace/facet_group.rs` and `link_menu.rs`. Tasks 5 to 8 replace these arms. In `LinkMenuContext::of`, a footnote gives `class: None` until Task 7.

- [ ] **Step 4: Run the tests and see them pass**

Run both suites. Expected: all pass. Then run the gates.

## Task 5: The terminal peek

**Files:**
- Create: `tui/src/components/text_editor/footnote_peek.rs`
- Modify: `tui/src/components/text_editor/mod.rs`, `tui/src/app_screen/editor.rs`, `tui/src/logic/doc_meta.rs`
- Test: `tui/src/components/text_editor/mod.rs` tests, `tui/src/app_screen/editor.rs` tests, `tui/src/logic/doc_meta.rs` tests

**Interfaces:**
- Consumes: `FollowTarget` footnote variants, `PeekContent`, `PEEK_MAX_COLS`, `PEEK_MAX_ROWS`, `GO_TO_DEFINITION`, `missing_message`, and the `Editor` jumps from Task 4.
- Produces:
  - `pub(crate) struct FootnotePeek` in `footnote_peek.rs`. It holds the `PeekContent` and the marker position `(row, col)`. It also holds the editor revision at open time, the drawn rect, and the rect of the "Go to definition" row. The body is a logic `Editor` (`Editor::new(false)`) with the definition text. It is sized and drawn through the same frame path and `paint_frame` as the main editor, so it keeps the inline styling. It scrolls with `display.scroll_by`.
  - `TextEditorComponent::open_footnote_peek(&mut self, content: PeekContent, marker: (usize, usize))`, `close_footnote_peek(&mut self)`, `footnote_peek_open(&self) -> bool`, `footnote_peek_jump(&mut self) -> bool`.

Decisions:
- No new `EditorClaim`. Esc, Page Up and Page Down already reach the component as `EditorIntent::Panel`. The follow shortcut reaches the executor as `EditorIntent::FollowLink`. Every other key must act as usual, and no claim is needed for that.
- `handle_input` checks the peek before the autocomplete popup. On a key:
  - Esc closes the peek and is consumed.
  - Page Up and Page Down scroll the body by its height and are consumed.
  - Any other key closes the peek and goes on through the normal path.
- Mouse input:
  - A left press on the "Go to definition" row jumps.
  - A left press on a link or a tag in the body closes the peek and sends `AppMessage::FollowLink` or `AppMessage::FollowLabel`. Find it with `display.text_at_screen` and `follow_target_in_line` on the body line.
  - Any other press inside the peek is consumed.
  - A press outside the peek or a wheel scroll closes it, and the event then acts as usual.
  - `close_autocomplete`, which runs on focus loss, also closes the peek.
- If the cursor is no longer on the marker or the revision differs from the stored one, `render` closes the peek. A cursor move or an external reload then closes it. Draw it after the autocomplete block:
  - The anchor is `painter.last_cursor_screen`.
  - The placement math matches `components/autocomplete/popup.rs`. The peek goes below the anchor. If there is no room below, it goes above. It is clamped to the right edge.
  - Draw `Clear` and `clickable::occlude`, then a bordered block of at most `PEEK_MAX_COLS` columns. The inner height is the body rows plus the action row, at most `PEEK_MAX_ROWS`.
  - The action row draws `GO_TO_DEFINITION` with `Theme::action()`, and `clickable::register` gives it hover. A `Missing` peek draws `missing_message` and has no action row.
- The executor at `app_screen/editor.rs` (`EditorIntent::FollowLink`, `follow_link_at_cursor`):
  - If the peek is open, `FollowLink` jumps to the definition. It does not open the peek again.
  - On a `FootnoteMarker`, it builds `PeekContent` with `editor.footnote_peek(label)` and opens the peek.
  - On a `FootnoteDefinition`, it calls `jump_to_footnote_reference`.
  - On a link or a label, it calls `forget_footnote_trail` first.
  - A mouse follow keeps its current shape: the cursor is placed, then the follow runs.
- A right-click keeps opening the note menu (spec rule 10). It needs no change.
- Footer hints: in `doc_meta.rs` `link_segment`, a marker gives `→ [^label] · footnote` and a definition label gives `→ [^label] · back to reference`. The hint near `mod.rs:1449` gives `peek footnote` and `go to reference`.

- [ ] **Step 1: Write the failing tests**

Model them on `clicking_an_autocomplete_suggestion_inserts_it` and `wheel_scroll_closes_the_autocomplete_popup`:
- `follow_on_a_marker_opens_the_peek_below_it`. Use a TestBackend. The buffer shows `def text`, and the box is at most 60 columns wide.
- `the_peek_opens_above_the_marker_near_the_bottom_edge`.
- `a_long_definition_scrolls_with_page_down_and_page_up`. Use 30 continuation lines. After Page Down, the first body line is a later line. After Page Up, the first line is back.
- `esc_closes_the_peek_and_nothing_else`. The vim engine stays in insert mode, and the text does not change.
- `a_typed_key_closes_the_peek_and_types`. Press `z`. The peek is closed, and the buffer holds `z` at the cursor.
- `follow_shortcut_in_the_peek_jumps_to_the_definition`. Go through the screen executor, as the tests near `app_screen/editor.rs:5168` do.
- `a_click_on_go_to_definition_jumps`.
- `a_click_on_a_link_in_the_peek_follows_it`. Expect `AppMessage::FollowLink` on the channel.
- `a_broken_marker_peek_says_no_definition_and_has_no_go_row`.
- `a_press_outside_and_a_wheel_scroll_close_the_peek`.
- `follow_on_a_definition_label_jumps_back_to_the_marker`.
- `footer_hint_names_a_footnote`, in `doc_meta.rs`.

- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-notes --lib peek`. Expected: failures or compile errors.

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run the tests and see them pass**

Run the whole `--lib` suite and `rtk proxy cargo test -p kimun-notes --test app_loop_test`. Expected: all pass. Then run the gates.

## Task 6: The desktop peek in the editor

**Files:**
- Create: `gui/src/workspace/footnote_peek.rs`, `gui/src/workspace/footnote_peek_tests.rs`
- Modify: `gui/src/editor_view.rs` (`EditorEvent`), `gui/src/editor_view/pointer.rs`, `gui/src/editor_view/editor_element.rs` (record the caret bounds), `gui/src/workspace/follow.rs`, `gui/src/workspace.rs` (field, render, root capture handlers, the hooks that call `forget_link_menu_of`)

**Interfaces:**
- Consumes: Task 4 items, `autocomplete::place`, `CellMetrics`, `EditorView::new_read_only`.
- Produces:
  - `EditorEvent::FootnoteFollow { target: FollowTarget, anchor: Bounds<Pixels> }`. If the target is a footnote, the editor view emits it from `follow_at_caret` instead of the app message. The anchor is the bounds of the cell under the press.
  - `EditorView::caret_bounds(&self) -> Option<Bounds<Pixels>>`. The editor element records the caret cell bounds, in window coordinates, in each prepaint. It reuses the bounds it already computes for `PopupRequest`. The `FollowLink` chord uses it as the anchor.
  - `pub(crate) struct FootnotePeekView` (a GPUI entity). It holds the `PeekContent` and a body `Entity<EditorView>` made with `EditorView::new_read_only(text)`. The body is capped at `PEEK_MAX_ROWS - 1` editor lines and scrolls in a container. The view has a "Go to definition" row. It emits `FootnotePeekEvent::GoToDefinition` and `FootnotePeekEvent::Follow(FollowTarget)`, which it forwards from the body's `ReadOnlyFollow`.
  - `Workspace` field `footnote_peek: Option<OpenFootnotePeek>`. The struct holds `group: GroupId`, `note: VaultPath`, `view: Entity<FootnotePeekView>`, `anchor: Bounds<Pixels>`, `source: PeekSource`, `revision: u64` and the painted `bounds: Option<Bounds<Pixels>>`. `PeekSource` is `Editor { marker: (usize, usize) }` or `Facet { member: VaultPath }`.
  - `Workspace::open_footnote_peek(group, note, content, anchor, source, cx)`, `close_footnote_peek(cx)`, `footnote_peek_jump(window, cx) -> bool`, `render_footnote_peek(...)`.

Decisions:
- The workspace holds the peek, as it holds the Link menu. So at most one peek is open in the window, and the group close and note change hooks that call `forget_link_menu_of` also close it.
- Draw the peek with `deferred(anchored().position(...))` at `POPUP_PRIORITY`. Use `popover_style` and `autocomplete::place` for below or above. The width is `CellMetrics::width() * 60`. Do not use the occluding dismiss layer of `menu_overlay`, because presses outside must still act. Do not move focus. The editor keeps the keyboard.
- The workspace root gets `capture_key_down` and `capture_any_mouse_down` handlers, plus a scroll-wheel capture. They act only while a peek is open:
  - Esc closes the peek and stops propagation.
  - Page Up and Page Down scroll the body and stop propagation.
  - The `FollowLink` chord passes through, and `follow_at_cursor` sees the open peek and jumps.
  - Any other key closes the peek and propagates.
  - A press outside `bounds` closes the peek and propagates.
  - A wheel scroll closes the peek and propagates.
- If the group's editor revision differs from `revision`, or the caret is no longer on the marker, `render` closes the peek.
- `follow_at_cursor` follows these rules:
  - With a peek open in the active group, it jumps.
  - On a `FootnoteMarker`, it opens the peek at `caret_bounds`.
  - On a `FootnoteDefinition`, it calls `jump_to_footnote_reference`.
  - On a link or a label, it calls `forget_footnote_trail` first.
- A `FootnotePeekEvent::Follow` closes the peek and calls `follow_link_from(note, target, kind, OpenAt::Here, cx)` or `follow_label`.

- [ ] **Step 1: Write the failing tests**

Use the `ui_tests.rs` helpers (`open`, `cell_center`) and the `link_menu_tests.rs` window helpers:
- `a_double_click_on_a_marker_opens_the_peek_with_the_definition`
- `a_ctrl_click_and_the_follow_chord_open_the_peek`
- `a_single_click_on_a_marker_only_moves_the_caret`
- `the_peek_is_sixty_cells_wide_at_most_and_ten_lines_high_at_most`
- `the_peek_opens_above_the_marker_near_the_bottom_edge`
- `esc_closes_the_peek_and_page_down_scrolls_it`
- `a_typed_key_closes_the_peek_and_reaches_the_editor`
- `the_follow_chord_in_the_peek_jumps_to_the_definition`
- `a_click_on_go_to_definition_jumps_and_a_follow_on_the_label_jumps_back`
- `a_click_on_a_link_in_the_peek_follows_it`
- `a_press_outside_a_wheel_scroll_and_a_group_close_close_the_peek`
- `only_one_peek_is_open_in_the_window`. Open a peek in each of two split groups.
- `a_broken_marker_peek_says_no_definition`

- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-gui --bin kimun-gui footnote_peek`. Expected: compile errors.

- [ ] **Step 3: Implement**

Read the gpui-kit and gpui-kit-design-guides skills before you write the view.

- [ ] **Step 4: Run the tests and see them pass**

Run the whole desktop suite. If one random test fails, run it again before you debug. A known flake exists under load. Then run the gates.

## Task 7: Footnote items in the desktop Link menu

**Files:**
- Modify: `gui/src/workspace/link_menu.rs`, `gui/src/editor_view/pointer.rs` (`target_under` already returns footnote targets after Task 4)
- Test: `gui/src/workspace/link_menu_tests.rs`

**Interfaces:**
- Consumes: Task 4 targets, Task 6 `open_footnote_peek`, `Editor::jump_to_footnote_definition`, `Editor::jump_to_footnote_reference`.
- Produces:
  - `LinkItem::PeekFootnote`, `LinkItem::GoToDefinition`, `LinkItem::GoToReference`, with the exact labels from Global Constraints. The element ids are `link-menu-peek-footnote`, `link-menu-go-to-definition` and `link-menu-go-to-reference`. `CopyLabel` is reused.
  - `LinkMenuContext` gets `footnote: Option<FootnoteMenu>`, with `enum FootnoteMenu { Marker, BrokenMarker, Definition }`. `LinkMenuContext::of` fills it from the target. If `defined` is false, the value is `BrokenMarker`.

Items, in this order:
- Marker: `PeekFootnote`, `GoToDefinition`, `CopyLabel`.
- Broken marker: `PeekFootnote`, `CopyLabel`.
- Definition: `GoToReference`, `CopyLabel`.

The facet view keeps the same items (spec rule 28). The facet `retain` drops only `Open`.

How each pick runs in `run_link_menu_pick` in an editor:
- `PeekFootnote` opens the peek. The anchor is the menu's `at` point with the height of one line.
- `GoToDefinition` calls `jump_to_footnote_definition(label, (row, col))`.
- `GoToReference` calls `jump_to_footnote_reference`.
- `CopyLabel` copies `[^label]`.

Task 8 routes facet picks.

- [ ] **Step 1: Write the failing tests**

- `link_menu_items_for_a_footnote_marker`, `..._for_a_broken_marker`, `..._for_a_definition_label`, and `..._in_a_facet_view`. These are pure model tests, like `link_menu_items_for_a_note_link`.
- `right_click_on_a_marker_opens_the_link_menu_with_peek_footnote`. It is a window test, like `right_click_on_a_link_opens_the_link_menu_and_not_the_note_menu`.
- `peek_footnote_from_the_link_menu_opens_the_peek`.
- `go_to_definition_and_go_to_reference_move_the_caret`.
- `copy_label_copies_the_marker_syntax`. The clipboard holds `[^woz]`.

- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-gui --bin kimun-gui link_menu`.

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run the tests and see them pass**

Run the whole desktop suite. Then run the gates.

## Task 8: Footnotes in the desktop facet view

**Files:**
- Modify: `gui/src/editor_view.rs` (`ReadOnlyFollow` gets an anchor), `gui/src/editor_view/read_only.rs`, `gui/src/editor_view/pointer.rs`, `gui/src/workspace/facet.rs`, `gui/src/workspace/facet/chunks.rs`, `gui/src/workspace/facet_group.rs`, `gui/src/workspace/link_menu.rs`, `gui/src/workspace/footnote_peek.rs`
- Test: `gui/src/workspace/facet_tests.rs`

**Interfaces:**
- Consumes: `EditorDisplay::set_footnote_keys` (Task 3), `Footnotes::of`, `PeekContent::for_label`, Task 6 `open_footnote_peek` with `PeekSource::Facet`, `FacetEvent::OpenNote`, `open_note_at_line`.
- Produces:
  - `EditorEvent::ReadOnlyFollow { target: FollowTarget, at: Point<Pixels> }`. `at` is the press position. Update the existing emitters and the handler in `facet/chunks.rs`.
  - `EditorView::set_footnote_keys(&mut self, keys: Option<BTreeSet<String>>, cx)`. It forwards to the display.
  - `FacetEvent::FootnotePeek { note: VaultPath, content: PeekContent, at: Point<Pixels> }`.

Rules:
- When a chunk is built or its text is set, the facet view calls `set_footnote_keys(Some(Footnotes::of(&member.text).defined_keys()))`. Markers then color by the whole note (spec rule 25).
- `FacetView::follow(i, target)` handles footnotes before it emits `Follow`:
  - A marker emits `FacetEvent::FootnotePeek`, with the content from the member's whole text (spec rule 26).
  - A definition label emits `FacetEvent::OpenNote { note, line }`, where `line` is the first marker line in the whole text. With no marker, nothing happens (spec rule 29).
- `facet_group.rs` handles `FootnotePeek`. It opens the workspace peek with `PeekSource::Facet { member }`. The anchor is `at` with the height of one line.
- In a facet peek, "Go to definition" and the follow chord call `open_note_at_line(note, definition line)` and close the peek (spec rule 27).
- A Link menu pick in a facet view:
  - `PeekFootnote` opens the facet peek, as a follow does.
  - `GoToDefinition` opens the note at the definition line.
  - `GoToReference` opens the note at the first marker line.
  - The lines come from the member text of `pick.from`.
- Closing (spec rule 30): Esc, a press outside, a wheel scroll and other keys work through the Task 6 root handlers. In addition, `FacetEvent::PicksChanged` closes a facet peek.

- [ ] **Step 1: Write the failing tests**

Use the `facet_tests.rs` helpers `open`, `cell` and `press`:
- `a_marker_whose_definition_is_in_another_chunk_is_not_red`. Its runs carry no `BrokenFootnote`.
- `a_single_click_on_a_marker_opens_a_peek_with_the_whole_note_definition`. Use a definition in a chunk the picks hide.
- `go_to_definition_in_a_facet_peek_opens_the_note_at_the_definition_line`
- `a_click_on_a_definition_label_opens_the_note_at_the_first_marker`
- `a_definition_no_marker_uses_does_nothing_on_a_click`
- `esc_a_scroll_and_a_picks_change_close_the_facet_peek`
- `page_down_scrolls_the_facet_peek`
- `a_key_closes_the_facet_peek_and_acts_in_the_facet_view`
- `the_facet_link_menu_shows_the_footnote_items_and_go_to_reference_opens_the_note`

- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-gui --bin kimun-gui facet`.

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run the tests and see them pass**

Run the whole desktop suite. Then run the gates.

## Task 9: User docs and the hand check

**Files:**
- Modify: `docs/content/using-kimun/tui.md`, `docs/content/using-kimun/desktop-app.md`

- [ ] **Step 1: Write the docs**

Each page gets a short Footnotes section. It says how a marker looks and that a broken marker shows in red. It names the follow gestures that open the peek and the jump back from a definition label. It names the peek keys: Esc, Page Up, Page Down and the follow shortcut. The desktop page also names the Link menu items and the facet view behavior. Follow the simple-english style.

- [ ] **Step 2: Build the docs**

Run: `cd docs && zola build -o /tmp/claude-zola --force`. Expected: the build succeeds.

- [ ] **Step 3: Prepare the hand check for the user**

List the hand check steps for the user. Do them on a real wiki page in both apps:
- a marker, a broken marker, and a one-word definition
- a peek near the bottom edge
- a long definition that scrolls
- typing while the peek is open
- the jump to the definition and back
- the Link menu items
- a facet view peek

The user runs this check. The release note is the user's.

---

## Amendment, 2026-12-07: markers show a superscript number

**Goal:** A footnote marker draws as a superscript number, such as `hand¹`, in both apps. A definition line and the peek show the same number.

**Architecture:** The display gives each label key a number in the pass that already collects the defined keys. It stamps each row's markers and definition labels with their number, in a new `ParsedLine` field. The number draws on some characters of the hidden span, one digit on each character. So the wrap mask, cursor columns, click mapping and overlays count the width of the number with no new code. A far row whose drawn width changes forces a full rebuild of the masks and the layout.

**Spec:** the section "Amendment, 2026-12-07: markers show a superscript number" in `design/specs/2026-12-07-footnotes-design.md`. ADR: the amendment of the same name in `design/adr/0075-footnotes-render-in-the-editor-with-a-peek.md`. Glossary: Footnote in `CONTEXT.md`.

The Global Constraints above apply. Tasks 1 to 9 are built, reviewed and committed (`716c67b9`, `90bfbe4e`). The branch is `footnotes`. The user makes every commit.

### Planner decisions

These decisions fill the gaps that the spec amendment leaves. Each one is recorded again in the spec amendment of the same date.

- How a number draws. The image placeholder path injects text that the wrap mask does not count. The wrap counts only the source characters that are visible (`RowHints::visible`). A number drawn the same way gets a wrong wrap. Instead, the number takes the place of some characters of the span. Each digit draws on one source character that is ASCII graphic. That character and the digit are both one cell wide. These characters are called slots. The slots are the first such characters of the span, in order. `[`, `^` and `]` always qualify, so a number of up to three digits always fits. An ASCII label gives more slots.
- A number with more digits than the span has slots does not draw. The span keeps the label look of Tasks 1 to 9. This needs a note with at least 1000 labels.
- A numbered definition with no whitespace after `[^label]:` takes one more slot, which draws a space. If whitespace follows already, no slot draws a space. An empty definition, `[^x]:` alone, draws only the number.
- The stamp does not change `content_vis`. The splice check of the incremental parse compares `content_vis` with a fresh parse (`display.rs`, the heuristic path). A changed `content_vis` fails that check after every edit near a marker.
- The desktop app needs no new code for a digit that the editor font lacks. `row_paint::layout_row` marks a one-cell cluster as a grid piece. `shape_row` shapes a grid piece with the advance forced to one cell, also in a fallback face. Task 13 pins this with a test.
- The peek heading draws in the sigil color of each app (`Role::Sigil`), the number and the label alike.
- The numbers in the peek come from the core model, as the peek definition does. The editor numbers come from the editor parse. The two differ only for a marker in an HTML block. The defined keys differ in the same case (see the `footnote_keys` doc comment in `display.rs`).

### Review Focus for this amendment

- A marker added above other markers. Every number after it goes up by one, also on rows far from the edit, with no further edit. Test in Task 12.
- The tenth label. Its number has two digits, so each row that holds it gets one cell wider. The wrap and the click mapping must match, also on far rows. Tests in Task 11 and Task 12.
- A definition that no marker uses. It keeps the label look. When a marker for it is typed, the definition turns to a number on the next frame. Test in Task 12.
- The cursor moves onto a marker and off it. The raw text shows on the marker and the number comes back after it. Click mapping on a row with numbers lands on the right character. Test in Task 11.
- A facet chunk that shows the third marker of a note but not the first two. It shows `³`, as the editor does. Test in Task 13.

### File Structure for this amendment

- `core/src/note/footnotes.rs` (modify): `FootnoteIndex`, `Footnotes::index`, `Footnotes::number`.
- `tui/src/logic/editor/footnote.rs` (modify): `superscript_number`, the peek heading.
- `tui/src/logic/editor/markdown/mod.rs` (modify): `FootnoteNumber`, the stamp field and its methods on `ParsedLine`.
- `tui/src/logic/editor/markdown/reveal.rs`, `runs.rs` (modify): visibility through the stamp, digits in place of slots.
- `tui/src/logic/editor/display.rs`, `editor.rs` (modify): the numbering pass, the override, far-row rebuilds.
- `tui/src/components/text_editor/footnote_peek.rs`, `gui/src/workspace/footnote_peek.rs` (modify): the heading row.
- `gui/src/workspace/facet/chunks.rs`, the chunk wrapper of `set_footnote_keys` (modify): pass the whole-note index.
- `gui/src/row_paint.rs` (modify): one test.
- `docs/content/using-kimun/tui.md`, `docs/content/using-kimun/desktop-app.md` (modify): the marker look.

## Task 10: Footnote numbers in core

**Files:**
- Modify: `core/src/note/footnotes.rs`, and its export through `kimun_core::note::scan`
- Test: `core/src/note/footnotes.rs` tests

**Interfaces:**
- Consumes: `Footnotes`, `footnote_label_key`.
- Produces:
  - `pub struct FootnoteIndex { pub defined: BTreeSet<String>, pub numbers: BTreeMap<String, usize> }`, with `Debug, Clone, Default, PartialEq, Eq`. Keys are label keys. Numbers start at 1.
  - `Footnotes::index(&self) -> FootnoteIndex`. `defined` equals `defined_keys()`.
  - `Footnotes::number(&self, key: &str) -> Option<usize>`. It keys `key` with `footnote_label_key` first, as `definition` does.

Rules: each distinct key of `markers()` gets the next number, in document order (line, then column). A definition never makes a number. Markers in code and front matter are not in `markers()`, so they count for nothing.

- [ ] **Step 1: Write the failing tests**
  - `numbers_follow_the_first_marker_of_each_label`. `"b [^b] a [^a] b [^B]\n\n[^a]: x\n[^b]: y"` gives `b` → 1, `a` → 2.
  - `a_broken_marker_gets_a_number`. `"x [^gone]"` gives `gone` → 1, and `defined` is empty.
  - `a_definition_with_no_marker_has_no_number`. `"[^x]: alone"` gives `number("x") == None`.
  - `markers_in_code_and_front_matter_get_no_number`. Front matter `refs: "[^f]"`, then `` `[^c]` `` and `[^t]` in the body. Only `t` → 1.
  - `number_matches_any_case_and_spacing`. With `[^Woz  Mem]` in the text, `number("woz mem") == Some(1)`.
- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun_core footnotes`. Expected: compile errors.

- [ ] **Step 3: Implement `FootnoteIndex`, `index` and `number`**
- [ ] **Step 4: Run the tests and see them pass**

Run the same command. Expected: all pass. Then run the gates.

## Task 11: The stamp draws digits in the markdown layer

This task works on one `ParsedLine` at a time. Task 12 decides the numbers.

**Files:**
- Modify: `tui/src/logic/editor/footnote.rs`, `tui/src/logic/editor/markdown/mod.rs`, `reveal.rs`, `runs.rs`
- Test: the tests of the same files

**Interfaces:**
- Consumes: `ElementKind::FootnoteMarker`, `ElementKind::FootnoteDefinition`.
- Produces:
  - `pub fn superscript_number(n: usize) -> String` in `footnote.rs`. Digits map to `⁰¹²³⁴⁵⁶⁷⁸⁹`.
  - `pub struct FootnoteNumber { pub start_char: usize, pub end_char: usize, pub glyphs: Vec<(usize, char)> }` in `markdown/mod.rs`, with `Debug, Clone, PartialEq, Eq`. The range is the element range. `glyphs` holds each slot position and the character it draws, in position order.
  - `ParsedLine::set_footnote_numbers(&mut self, line: &str, numbers: &[(usize, usize)]) -> bool`. Each pair is an element start and its number. It replaces the stamp. If the stamp changed, it returns true. A pair whose start is no footnote element, or whose number does not fit the slots, gives no stamp.
  - `ParsedLine::footnote_numbers(&self) -> &[FootnoteNumber]`.
  - `ParsedLine::shows_content(&self, pos: usize) -> bool`. Inside a stamped range it is true only on a slot. Elsewhere it is `content_vis[pos]`.
  - `ParsedLine::glyph_at(&self, pos: usize) -> Option<char>`. The stamped character on a slot, else `None`.

Rules:
- `set_footnote_numbers` chooses slots as the planner decisions say: the first ASCII graphic characters of the element range, one per digit. A `FootnoteDefinition` followed by a character that is not whitespace takes one more slot, with `' '`.
- Every place that reads `content_vis[pos]` for the drawn state reads `shows_content(pos)` in its place. That is `visible_positions_raw`, `rendered_cursor_col_with`, `rendered_col_with_reveal`, the click mapping in `reveal.rs`, and `render_runs`. The expanded-element, reveal-whole and force-raw rules stay as they are, so the raw text shows under the caret.
- `render_runs` emits `glyph_at(pos)` in place of the source cluster on a slot. The digit keeps the role of its element. So a marker is the link color, and the `BrokenFootnote` overlay turns it red.
- The stamp is never part of the incremental parse check. A fresh parse has no stamp.

- [ ] **Step 1: Write the failing tests**
  - `superscript_number_maps_each_digit`. `superscript_number(1) == "¹"`, `superscript_number(10) == "¹⁰"`, `superscript_number(907) == "⁹⁰⁷"`.
  - `a_stamped_marker_draws_its_number`. `"by hand[^woz]."`, stamp `[(7, 1)]`, caret on another row. The joined run text is `"by hand¹."`. The `¹` run has the `FootnoteMarker` role.
  - `a_two_digit_number_takes_two_cells`. The same line with number 12 draws `"by hand¹²."`. `visible_positions_with` has exactly two true positions in `7..13`.
  - `the_caret_on_a_stamped_marker_shows_the_raw_text`. Caret at column 9. The runs draw `[^woz]`.
  - `a_click_after_a_number_lands_on_the_next_character`. Map the rendered column of `.` back. It gives the char index of `.`, 13.
  - `a_numbered_definition_draws_number_space_text`. `"[^woz]: Steve"` stamped 1 draws `"¹ Steve"`. `"[^woz]:Steve"` stamped 1 also draws `"¹ Steve"`.
  - `a_number_too_long_for_its_slots_keeps_the_label`. `"[^é]"` has three slots: `[`, `^` and `]`. Stamped 1234, it gets no stamp and draws `"é"`. The call returns false.
  - `set_footnote_numbers_reports_a_change`. The same stamp twice returns true, then false.
- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-notes --lib markdown`. Expected: compile errors.

- [ ] **Step 3: Implement the stamp, the two lookups, and the reads through `shows_content`**
- [ ] **Step 4: Run the tests and see them pass**

Run the whole `--lib` suite. Expected: all pass, the old footnote tests too. Then run the gates.

## Task 12: The display numbers every row

**Files:**
- Modify: `tui/src/logic/editor/display.rs`, `tui/src/logic/editor/editor.rs`
- Test: `tui/src/logic/editor/display.rs` tests

**Interfaces:**
- Consumes: `FootnoteIndex` (Task 10), `ParsedLine::set_footnote_numbers` (Task 11).
- Produces:
  - `EditorDisplay::set_footnote_index(&mut self, index: Option<FootnoteIndex>)`. It replaces `set_footnote_keys`. `Some` replaces the display's own keys and numbers. `None` returns to them.
  - `EditorDisplay::footnote_index_overridden(&self) -> bool`. It replaces `footnote_keys_overridden`.
  - `EditorDisplay::footnote_number(&self, key: &str) -> Option<usize>`.
  - `footnote_defined` keeps its signature and reads the index.

Rules:
- Rename `rebuild_footnote_keys` to `rebuild_footnote_index`. It keeps its two call sites, after each parse or splice in `update_sized` and in `install_full_parse`. In the same walk over the rows, it gives each new marker key the next number. The order is row, then element start. It skips the front matter rows, as now.
- After the index, it stamps every row that has a footnote element. It clears the stamp of every row that had one. If an override is set, the numbers come from the override.
- A stamp that changed on a row outside the parsed range of this update sets `last_text_change = TextChangeKind::Full`. That rebuilds every mask and the layout, as a front matter change does now. A digit can change with no change of width, such as `³` to `⁴`. That needs no full rebuild, but a full rebuild is also correct. The desktop row cache hashes the runs, so the row redraws either way.
- `set_footnote_index` stamps again. If a stamp changed, it does the same full rebuild.
- While the parse state is the placeholder, no row is stamped. The rows keep the label look until the real parse lands.
- `editor.rs` (`follow_target_at`) reads `footnote_index_overridden` in place of `footnote_keys_overridden`.

- [ ] **Step 1: Write the failing tests**

Model them on the Task 3 tests, which call `update_sized` and read `frame()` runs.
- `markers_are_numbered_in_order_of_first_use`. `"a[^x] b[^y] c[^x]\n\n[^x]: 1\n[^y]: 2"` draws row 0 as `a¹ b² c¹`, row 2 as `¹ 1`, and row 3 as `² 2`.
- `a_marker_typed_above_renumbers_a_far_row`. Text: `"top\n"`, then 40 filler rows, then `"end[^b]"`. The caret is on row 0. Type `[^a]` on row 0 through the incremental path. The last row now draws `end²`.
- `the_tenth_label_rewraps_a_far_row`. Row 0 holds the markers `[^a]` to `[^h]`. Then come 40 filler rows. The last row is `[^i]` and text, so that it draws exactly the width with `⁹`. Type `[^z]` at the start of row 0. The last row now draws `¹⁰` and takes two visual lines.
- `a_definition_gains_its_number_when_a_marker_appears`. `"x\n\n[^d]: def"` draws `d def`. Type `[^d]` on row 0. Row 2 draws `¹ def`.
- `the_facet_override_numbers_a_chunk`. Text `"see [^c]"`, override numbers `c` → 3. The row draws `see ³`.
- `no_row_is_numbered_before_the_full_parse_lands`. With the placeholder parse, a marker draws its label. After `install_full_parse`, it draws its number with no edit.
- Update the Task 3 test `the_facet_override_decides_definedness` to `set_footnote_index`.
- Some tests from Tasks 3 to 8 find a marker by its drawn label. Examples are the run that holds `x` and the screen cell of `woz`. Those markers now draw a number. Change each such test to find the number, and keep what it asserts. Do not delete a test to make the suite pass.
- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-notes --lib display`. Expected: compile errors.

- [ ] **Step 3: Implement the numbering pass, the stamps, the override and the full rebuild**
- [ ] **Step 4: Run the tests and see them pass**

Run the `--lib` suite. Then run the desktop suite, because it calls the renamed methods. Expected: all pass. Then run the gates.

## Task 13: The peek heading, the facet numbers, the desktop cells and the docs

**Files:**
- Modify: `tui/src/logic/editor/footnote.rs`, `tui/src/components/text_editor/footnote_peek.rs`, `gui/src/workspace/footnote_peek.rs`, `gui/src/workspace/facet/chunks.rs`, the chunk wrapper of `set_footnote_keys`, `gui/src/row_paint.rs`, `docs/content/using-kimun/tui.md`, `docs/content/using-kimun/desktop-app.md`
- Test: `footnote.rs` tests, `tui/src/components/text_editor/footnote_peek.rs` tests, `gui/src/workspace/footnote_peek_tests.rs`, the facet tests, `gui/src/row_paint.rs` tests

**Interfaces:**
- Consumes: `Footnotes::number`, `Footnotes::index` (Task 10), `superscript_number` (Task 11), `set_footnote_index` (Task 12).
- Produces:
  - `PeekContent::Definition` and `PeekContent::Missing` each get `number: Option<usize>`. `PeekContent::of` fills it from `Footnotes::number`.
  - `PeekContent::heading(&self) -> String`. With a number it is the superscript number, a space and the label as written, such as `¹ woz`. With no number it is the label alone.
  - The chunk wrapper is renamed `set_footnote_index(Option<FootnoteIndex>, cx)`. If the index is unchanged, it does nothing, as now.

Rules:
- Both peeks draw the heading as their first inner row, in the sigil color. The definition or the missing message follows it, then the "Go to definition" row. The heading counts toward the 10 rows, so the definition gets at most 8 rows. In the desktop app, the definition height becomes `PEEK_MAX_ROWS - 2` lines. Update the module doc comment that says the row count.
- The heading is not part of a scroll. Page Up and Page Down scroll the definition only.
- `sync_footnote_keys` in `chunks.rs` becomes `sync_footnote_index`. It hands each chunk `Footnotes::of(&member.text).index()`.

- [ ] **Step 1: Write the failing tests**
  - `peek_heading_shows_the_number_and_the_label`. In `footnote.rs`: `PeekContent::for_label("a [^x] [^Woz]\n\n[^woz]: W", "Woz").heading() == "² Woz"`. A missing label in `"[^gone]"` gives `"¹ gone"`.
  - In the terminal peek tests: `the_peek_shows_the_heading_above_the_definition`. The first inner row reads `¹ woz`. Update `the_peek_is_never_taller_than_ten_rows` so the definition shows 8 rows.
  - In `footnote_peek_tests.rs`: `the_desktop_peek_shows_the_heading`, and update the height test the same way.
  - In the facet tests: `a_chunk_shows_the_whole_note_number`. The third label of a note sits in a chunk without the first two. Its runs draw `³`.
  - In `row_paint.rs`: `superscript_digits_sit_one_per_cell`. `layout_row` on one run `"a¹²"` gives a single piece at col 0, 3 cells wide, with `grid == true`.
  - Update the old tests that build `PeekContent` by hand (`woz()` in `footnote_peek_tests.rs`, `link_menu_tests.rs`) with the new field.
- [ ] **Step 2: Run the tests and see them fail**

Run: `rtk proxy cargo test -p kimun-notes --lib footnote` and `rtk proxy cargo test -p kimun-gui --bin kimun-gui footnote`. Expected: compile errors.

- [ ] **Step 3: Implement the heading in both peeks and the facet index**
- [ ] **Step 4: Update the docs**

In the Footnotes section of each page, say that a marker shows a superscript number. Say that the numbers follow the order of first use. Say that the definition shows the same number, and that the peek shows the number and the label. Follow the simple-english style.

- [ ] **Step 5: Run the tests and the docs build and see them pass**

Run both whole suites. Run `cd docs && zola build -o /tmp/claude-zola --force`. Expected: all pass, and the build succeeds. Then run the gates.

- [ ] **Step 6: Prepare the hand check for the user**

List these steps for the user, in both apps:
- A note with three markers and two definitions. Look at the numbers on the markers and the definitions.
- Add a marker above the others and look at a far row.
- Move the cursor across a marker.
- Open a peek and read its heading.
- In the desktop app, use an editor font with no superscript digits. Look at the cell alignment.
- Open a facet view that hides the first marker.
