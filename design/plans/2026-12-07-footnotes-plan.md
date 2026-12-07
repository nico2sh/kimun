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
