# List marker rule: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: one core rule reads the marker of a list item. The facet view blocks, the Ask revise match, the editor parse and the four line readers use that rule. Shared tests keep them in step.

Architecture: a core module, `kimun_core::note::list_marker`, answers with the indent, marker and gap ranges of an item. Places with a parsed item call `item_list_marker`. Places that read one line call `line_list_marker`. One case table in `core/tests/fixtures/list_marker_cases.rs` feeds an oracle test against pulldown-cmark and one agreement test per place.

Tech stack: Rust, `pulldown-cmark` (one workspace version for core and the TUI), criterion benches.

Source of the decisions: `design/adr/0085-one-core-rule-reads-a-list-items-marker.md`. Read it before you start. Also read `design/adr/0082-one-core-rule-decides-where-a-tag-counts.md` for the pattern of a shared case table, and `design/adr/0079-the-note-parse-is-its-own-module-and-answers-with-one-parse-change.md` for the editor parse.

## Before you start

- The owner accepted ADR 0085 and its decisions 2, 3 and 4 on 2026-12-13.
- The two tab fixes on `nico2sh/render-issues` must be on the base branch. The first fix is in `parsed_buffer.rs`: the item that starts at a line break. The second fix is in `blocks.rs`: the block that starts at its marker. This plan replaces both fixes with calls to the rule. Their tests stay.

## Global constraints

- pulldown-cmark is the reference, as decision 2 of the ADR says. If the rule and pulldown-cmark disagree on a case, the rule is wrong.
- Keep the parser configurations as they are: the walk uses `Options::empty()`, the editor uses `PARSER_OPTIONS` and Ask uses `ASK_PARSER_OPTIONS`. The oracle test runs under `Options::empty()` and under `PARSER_OPTIONS`.
- No second pulldown pass per keystroke in the editor.
- Each place keeps the rules that are its own. `is_list_marker` keeps its indent limit and its "has content" rule. `task_marker_cols` keeps its quote prefix. Smart Enter keeps the dedent of an empty item.
- The index does not change. Index `VERSION` stays as it is.
- Visible changes are allowed only as the ADR lists them. Each one has a test, and the final report names it.
- The owner commits. Do not commit. After each task, stop at its commit point and hand off to the reviewer.
- Test commands: core `cargo test -p kimun_core`, TUI `cargo test -p kimun-notes --lib`, GUI `cargo test -p kimun-gui --bin kimun-gui`. Never `--lib` for the GUI. A random GUI test fails in about one of three full runs under load. Run it again before you debug it.

## Performance gate

- Editor (ADR 0078, ADR 0079): no keystroke or frame bench in `tui/benches/editor_parse.rs` gets more than 5% slower. Before Task 4 changes any code, save a baseline: `cargo bench -p kimun-notes --bench editor_parse -- --save-baseline before-list-marker`. After Task 4 and after Task 6, compare with `--baseline before-list-marker`. Put the table in your report.
- The display oracle, both fuzz variants, `KIMUN_FUZZ_SEEDS=500` and the soak stay green after Task 4 and after Task 6.

## Review focus

1. Columns inside a quote. In `> -\ta`, the tab stop depends on the column of the tab in the line. The rule counts columns from the start of the line. The oracle test has quote cases. If pulldown-cmark counts in another way, stop and report it.
2. A gap of 5 columns or more. `-     code` has a 1-column gap, and the rest is indented code inside the item. Make sure that `item_prefix` and the editor sigil follow this.
3. An empty item: `-` at the end of a line, and `- ` with only spaces after it. The rule returns a marker with an empty or whitespace gap. `is_list_marker` keeps its own rule that a marker with no content is a paragraph.
4. CRLF. The gap never holds the `\r`. The case table has a CRLF note.
5. The editor's synthetic parent (`needs_synthetic_list_parent` in `tui/src/logic/editor/markdown/mod.rs`). If a single indented line needs a fake parent list for the parse, this function says so. It must use the same marker rule as the parse.

---

### Task 1: The glossary entry

Files:
- Modify: `CONTEXT.md` (section Note content)

- [ ] Step 1: Add this entry to `CONTEXT.md`, in the Note content section:

```markdown
**List marker**:
The start of a list item: its indent, its bullet (`-`, `*`, `+`) or number (`1.`, `1)`), and the gap of spaces or tabs before the text. One core rule reads it (ADR 0085). The facet view, the Ask revise match, the editor and smart Enter all use that rule.
_Avoid_: sigil (the editor's word for the hidden or muted part of a row, which also covers headings and quotes).
```

- [ ] Step 2: Run `python3 .github/scripts/check-design-records.py`. Expected: no findings.
- [ ] Step 3: Commit point. Stop and hand off to the reviewer.

### Task 2: The case table, the core rule and the oracle test

Files:
- Create: `core/tests/fixtures/list_marker_cases.rs`
- Create: `core/src/note/list_marker.rs`
- Modify: `core/src/note/mod.rs` (declare the module, and export it in `pub mod scan`)

Interfaces:
- Produces:

```rust
/// What starts a list item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkerKind {
    /// `-`, `*` or `+`.
    Bullet(char),
    /// 1 to 9 digits and `.` or `)`.
    Number { delimiter: char },
}

/// The marker of one list item. Byte ranges in the text that the caller
/// passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListMarker {
    /// The spaces and tabs before the marker on its line. Empty inside a
    /// quote, where `>` comes before the marker.
    pub indent: Range<usize>,
    /// The bullet, or the digits and the delimiter.
    pub marker: Range<usize>,
    /// The spaces and tabs from the marker to the content column (ADR 0085,
    /// decision 3). Never holds `\r` or `\n`.
    pub gap: Range<usize>,
    pub kind: MarkerKind,
}

/// The marker of the item that pulldown-cmark reports at `item`. The range
/// can start inside the indent or at the line break before the item.
pub fn item_list_marker(text: &str, item: Range<usize>) -> Option<ListMarker>;

/// The marker at the start of `line`, after its indent. `line` holds no
/// `\n`. `None` if the line does not start with a marker.
pub fn line_list_marker(line: &str) -> Option<ListMarker>;
```

- Produces: the case table, a Rust expression of type `&[(&str, &[(&str, &str)])]`. Each case holds a note text. It also holds the marker text and the gap text of each list item, in order. Core tests read it with `include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/list_marker_cases.rs"))`. TUI tests read it with `include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../core/tests/fixtures/list_marker_cases.rs"))`.

- [ ] Step 1: Write the case table. Start with these cases. Add each case that a later task finds.

```rust
// The list marker cases (ADR 0085): a note text and, for each list item in
// order, its marker and its gap. pulldown-cmark is the reference. Included
// by the core tests and the TUI agreement tests with `include!`.
&[
    ("- a\n", &[("-", " ")]),
    ("* a\n+ b\n", &[("*", " "), ("+", " ")]),
    ("1. a\n2. b\n", &[("1.", " "), ("2.", " ")]),
    ("1) a\n", &[("1)", " ")]),
    ("-\ta\n", &[("-", "\t")]),
    ("1.\ta\n", &[("1.", "\t")]),
    ("-   a\n", &[("-", "   ")]),
    ("-     code\n", &[("-", " ")]),
    ("- a\n  - b\n    - c\n", &[("-", " "), ("-", " "), ("-", " ")]),
    ("- a\n    - b\n        - c\n", &[("-", " "), ("-", " "), ("-", " ")]),
    ("- a\n\t- b\n\t\t- c\n\t- d\n", &[("-", " "), ("-", " "), ("-", " "), ("-", " ")]),
    ("- a\n  \t- b\n", &[("-", " "), ("-", " ")]),
    ("-\n- b\n", &[("-", ""), ("-", " ")]),
    ("- a\r\n- b\r\n", &[("-", " "), ("-", " ")]),
    ("> - a\n> - b\n", &[("-", " "), ("-", " ")]),
    ("> -\ta\n", &[("-", "\t")]),
    ("---\nt: x\n---\n- a\n", &[("-", " ")]),
    ("1. a\n   - b\n", &[("1.", " "), ("-", " ")]),
    ("123456789. a\n", &[("123456789.", " ")]),
    ("- [ ] task\n", &[("-", " ")]),
]
```

- [ ] Step 2: Write the oracle test in `list_marker.rs` first. For each case, parse the text with pulldown-cmark under `Options::empty()` and under the editor's options (`ENABLE_STRIKETHROUGH | ENABLE_TABLES`). Skip the frontmatter with `walk::body_start`, as `blocks.rs` does. For each `Start(Tag::Item)`, call `item_list_marker`. Check two facts:
  - The marker and gap texts equal the row of the table.
  - The gap end equals the start of the next event in the item. That event is text, inline code, an inline start or a block start. An empty item has no such event, so skip the check for it.
  The test fails, because the module has no code yet.
- [ ] Step 3: Add a grid test next to it. Build notes from every combination of these parts, as a parent item and one child item:
  - parent indent: none, `> `
  - child indent: 2 spaces, 4 spaces, tab, 2 spaces and a tab
  - marker: `-`, `*`, `+`, `1.`, `1)`
  - gap: 1 space, 3 spaces, 5 spaces, tab
  Check the same two facts as in Step 2, against pulldown-cmark only. Skip a combination where pulldown-cmark reads no child item.
- [ ] Step 4: Write `line_list_marker` and `item_list_marker`. `item_list_marker` skips the whitespace and line breaks at the start of the item range. Then it calls the line rule on the rest of that line. The indent runs back from the marker to the line start or to the first other character. Count the gap in columns from the line start, with tab stops of 4. The gap ends at the content column of ADR 0085, decision 3.
- [ ] Step 5: Run `cargo test -p kimun_core list_marker`. Expected: all pass. If a case disagrees with pulldown-cmark, fix the rule and not the case. Report each case that you changed.
- [ ] Step 6: Run `cargo clippy -p kimun_core --all-targets -- -D warnings` and `cargo fmt --all -- --check`.
- [ ] Step 7: Commit point. Stop and hand off to the reviewer.

### Task 3: The core places

Files:
- Modify: `core/src/note/blocks.rs` (the `Start(Tag::Item)` arm)
- Modify: `core/src/note/rendered_match.rs` (`item_prefix`)
- Modify: `core/src/note/content_extractor.rs` (`strip_block_markers`)

- [ ] Step 1: Add the agreement tests first.
  - In `blocks.rs`: for each case, the list item blocks start at the marker that the table gives. The block text starts with the marker text.
  - In `rendered_match.rs`: for each case, each line of the indexed text maps back to its raw line, as `the_rendered_match_follows_the_indexer_on_list_items` does now. If the table does not hold that test's notes yet, move them into the table.
  - In `content_extractor.rs`: for each case, `strip_block_markers` on each item line gives the text after the gap.
  Run them. They pass or fail. Write down each failure: it is a drift to fix in Step 2.
- [ ] Step 2: Change the three places to call the rule.
  - `blocks.rs`: the item range starts at `marker.start`. The tab fix from `nico2sh/render-issues` goes away.
  - `rendered_match.rs`: `item_prefix` takes `item_list_marker`. The indent piece uses `indent`, the `*` piece uses `marker` and the space piece uses `gap`.
  - `content_extractor.rs`: the list arm of `strip_block_markers` calls `line_list_marker`. The `>` arm stays.
- [ ] Step 3: Run `cargo test -p kimun_core`. Expected: all pass, the tests from `nico2sh/render-issues` too (`a_tab_indented_item_starts_at_its_marker`, `a_tab_indented_item_chunk_starts_on_its_own_line`).
- [ ] Step 4: Run clippy and fmt as in Task 2.
- [ ] Step 5: Commit point. Stop and hand off to the reviewer.

### Task 4: The editor parse

Files:
- Modify: `tui/src/logic/editor/markdown/parsed_buffer.rs` (the `Start(Tag::Item)` arm)
- Modify: `tui/src/logic/editor/markdown/mod.rs` (`needs_synthetic_list_parent`, `list_marker_len`, `leading_ws_byte_len`)
- Create: `tui/src/logic/editor/markdown/list_marker_agreement.rs` (`#[cfg(test)]`, declared in `mod.rs`)

- [ ] Step 1: Save the bench baseline from the Performance gate.
- [ ] Step 2: Write the agreement test. For each case, parse the lines with `ParsedBuffer::parse_lines`. Each row that holds an item marker has `list_sigil_end` equal to the char column of the gap end. Every other row has `None`. Add a test for each visible change of the ADR. `1) a`, `-\ta` and `1.\ta` get a sigil end. `-   a` gets a sigil end of 4. Run it. Expected: the visible change cases fail.
- [ ] Step 3: In the `Start(Tag::Item)` arm, call `item_list_marker(&joined, range)`. Take the row and the char column from `marker.start` and `gap.end`. The tab fix from `nico2sh/render-issues` goes away. Its test `buffer_parse_tab_indented_items_keep_their_sigil` stays.
- [ ] Step 4: `needs_synthetic_list_parent` calls `line_list_marker`. Keep `list_marker_len` and `leading_ws_byte_len` for now, because `markdown_edits.rs` still calls them. Task 5 removes those callers.
- [ ] Step 5: Look at the bullet in `tui/src/logic/editor/markdown/cell_plan.rs`. The bullet glyph draws for a marker of `-`, `*` or `+`. With a tab gap, the tab after the marker stays a tab. Add a cell plan test for `-\ta` off the caret line: it draws `•` and then the tab.
- [ ] Step 6: Run `cargo test -p kimun-notes --lib`. Expected: all pass. The Ask test `list_depth_follows_the_content_column` follows the editor. If an Ask case changes, write the new value and name it in the report.
- [ ] Step 7: Run the display oracle, both fuzz variants with `KIMUN_FUZZ_SEEDS=500`, and the soak. Run the bench comparison. Put the table in your report.
- [ ] Step 8: Run `cargo test -p kimun-gui --bin kimun-gui`. The GUI editor reads this parse.
- [ ] Step 9: Commit point. Stop and hand off to the reviewer.

### Task 5: The line readers in the editor

Files:
- Modify: `tui/src/logic/editor/markdown/block_opener.rs` (`is_list_marker`)
- Modify: `tui/src/logic/editor/markdown_edits.rs` (smart Enter, `increment_ordered_marker`)
- Modify: `tui/src/logic/editor/editor.rs` (`task_marker_cols`)

- [ ] Step 1: Add the tests first.
  - `is_list_marker`: for each case, each item line is a list marker line, unless the item is empty.
  - Smart Enter: Enter at the end of `1) a` inserts `2) `, and Enter at the end of `-\ta` inserts `-\t`. An empty `1) ` item dedents or clears, as an empty `1. ` item does now.
  - Task toggle: `-\t[ ] x` toggles to `-\t[x] x`.
  Run them. Expected: the smart Enter and task toggle cases fail.
- [ ] Step 2: `is_list_marker` calls `line_list_marker` and keeps its indent limit, its digit limit and its "has content" rule.
- [ ] Step 3: Smart Enter calls `line_list_marker`. The next prefix is the indent, the marker and the gap as the user typed them. `increment_ordered_marker` keeps the delimiter: `1)` gives `2)`.
- [ ] Step 4: `task_marker_cols` skips the quote markers, then calls `line_list_marker` on the rest. The box starts after the gap.
- [ ] Step 5: If nothing uses `list_marker_len` and `leading_ws_byte_len` now, remove them from `tui/src/logic/editor/markdown/mod.rs`.
- [ ] Step 6: Run the TUI and GUI test commands, clippy and fmt.
- [ ] Step 7: Commit point. Stop and hand off to the reviewer.

### Task 6: Final check and report

- [ ] Step 1: Search for list marker code that this plan missed: `rg -n "'-' \| '\*' \| '\+'|starts_with\(\"- \"\)|Tag::Item" core tui gui`. For each hit outside `list_marker.rs`, write in the report why it stays. Known hits that stay: `core/src/note/walk.rs` (reads `Tag::Item` for structure), `core/src/note/properties/yaml_formatter.rs` (YAML), `core/src/wiki.rs` and `tui/src/clip/extract.rs` (text that the app writes itself).
- [ ] Step 2: Run the Performance gate a second time.
- [ ] Step 3: Run the full CI gate set that `.github/workflows/check.yml` names.
- [ ] Step 4: Write the report. List each visible change, each case added to the table, each drift found in Task 3 and the bench table.
- [ ] Step 5: Commit point. Stop and hand off to the owner.
