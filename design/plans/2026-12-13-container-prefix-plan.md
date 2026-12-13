# Container prefix rule: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: one core rule reads the container prefix of a line. The container prefix is the quote markers and list markers in front of the line's content. Four places use the rule. A shared case table keeps them in step.

Architecture: a core module, `kimun_core::note::container_prefix`, reads one line as written. It yields the containers in order and the content start. It calls the marker rule of `kimun_core::note::list_marker` at a byte offset in the full line, so columns count from the line start. One case table in `core/tests/fixtures/container_prefix_cases.rs` feeds an oracle test against pulldown-cmark and one agreement test for each place.

Tech stack: Rust, `pulldown-cmark`, criterion benches.

Source of the decisions: `design/adr/0086-one-core-rule-reads-a-lines-container-prefix.md`. Read it before you start. Also read `design/adr/0085-one-core-rule-reads-a-list-items-marker.md` and its amendments, because this plan builds on the list marker rule and its case table pattern.

## Before you start

- The owner accepted ADR 0086 on 2026-12-13.
- ADR 0085 is built and committed on the base branch (`25aa1bfe` on `nico2sh/render-issues`).
- The glossary entry Container prefix is already in `CONTEXT.md`.

## Global constraints

- pulldown-cmark is the reference for standalone cases. If the rule and pulldown-cmark disagree on a standalone case, the rule is wrong.
- The rule is line-local (ADR 0086, decision 2). It accepts any indent before each container (decision 3). Do not add an indent limit.
- `list_marker` keeps its public interface. `item_list_marker` and `line_list_marker` keep their results. The list marker case table and its tests stay as they are.
- The two runs in `core/src/note/walk.rs` (`rebuild_code_span` and `source_text`) stay as they are.
- The index does not change. Index `VERSION` stays as it is.
- Visible changes are allowed only as ADR 0086 lists them. Each one has a test, and the final report names it.
- The owner commits. Do not commit. After each task, stop at its commit point and hand off to the reviewer.
- Test commands: core `cargo test -p kimun_core`, TUI `cargo test -p kimun-notes --lib`, GUI `cargo test -p kimun-gui --bin kimun-gui`. Never `--lib` for the GUI. A random GUI test fails in about one of three full runs under load. Run it again before you debug it.

## Performance gate

- Editor (ADR 0078, ADR 0079): no keystroke or frame bench in `tui/benches/editor_parse.rs` gets more than 5% slower. Before Task 3 changes any TUI code, save a baseline: `cargo bench -p kimun-notes --bench editor_parse -- --save-baseline before-container-prefix`. After Task 5 and in Task 6, compare with `--baseline before-container-prefix`. Put the table in your report.
- The display oracle and both fuzz variants with `KIMUN_FUZZ_SEEDS=500` stay green after Task 5 and in Task 6. The widener soak stays green too. It is in `tui/src/logic/editor/note_parse/soak.rs` and in `widener_soak` in `tui/src/logic/editor/display.rs`.

## Review focus

1. A tab after `>`. The quote range holds the tab byte. The other columns of the tab count toward the next container in columns. `>\t- a` has its marker at byte 2, column 4, and its content at byte 4.
2. The indent of an item after a quote. In `container_prefix`, the indent of an item runs from the end of the previous container to the marker. `line_list_marker` and `item_list_marker` keep an empty indent inside a quote. Both are correct for their own interface. Make sure that the doc comments say so.
3. A wide gap. `-     code` has a 1-column gap (ADR 0085, decision 3). pulldown-cmark starts the code block after all the spaces. When the next event is a code block, the oracle skips the content check.
4. A bare marker. `-` has an empty gap, and its content start is the line end.

---

### Task 1: The case table, the core rule and the oracle test

Files:
- Create: `core/tests/fixtures/container_prefix_cases.rs`
- Create: `core/src/note/container_prefix.rs`
- Modify: `core/src/note/list_marker.rs` (a crate-internal entry for a marker at a byte offset, with the indent start given)
- Modify: `core/src/note/mod.rs` (declare the module, and export it in `pub mod scan` next to `list_marker`)

Interfaces:
- Produces:

```rust
/// One container in a line's container prefix. Byte ranges in the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Container {
    /// The `>` and at most one column after it. A tab after `>` is in
    /// the range, though only one of its columns belongs to the quote.
    Quote(Range<usize>),
    /// A list item. Its indent runs from the end of the previous
    /// container to the marker.
    Item(ListMarker),
}

/// The container prefix of one line (ADR 0086). Line-local: it does not
/// know the lines above, so it cannot tell indented code or a lazy
/// continuation line. It walks the line again on each call and
/// allocates nothing.
#[derive(Debug, Clone, Copy)]
pub struct ContainerPrefix<'a> { /* the line */ }

/// The container prefix of `line`. `line` holds no `\n`.
pub fn container_prefix(line: &str) -> ContainerPrefix<'_>;

impl<'a> ContainerPrefix<'a> {
    /// The containers, outermost first.
    pub fn containers(&self) -> impl Iterator<Item = Container> + 'a;
    /// The byte where the content starts: the end of the last container,
    /// or the end of the indent of a line with no container.
    pub fn content_start(&self) -> usize;
}
```

- Produces: the case table. It is a Rust expression of type `&[(&str, bool, &[(char, usize)], usize)]`. Each row holds four values: the line, the reach (`true` = standalone), the containers as `('q', byte of the >)` or `('i', byte of the marker start)`, and the content start. Core tests read it with `include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/container_prefix_cases.rs"))`. TUI tests read it with `include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../core/tests/fixtures/container_prefix_cases.rs"))`.

- [ ] Step 1: Write the case table. Start with these cases. Add each case that a later task finds.

```rust
// The container prefix cases (ADR 0086): a line, its reach (true =
// standalone, so pulldown-cmark is the oracle), its containers as
// ('q', byte of the `>`) or ('i', byte of the marker), and its content
// start. Included by the core tests and the TUI agreement tests.
&[
    ("plain", true, &[], 0),
    ("", true, &[], 0),
    ("#tag", true, &[], 0),
    ("-a", true, &[], 0),
    ("> a", true, &[('q', 0)], 2),
    (">a", true, &[('q', 0)], 1),
    ("> ", true, &[('q', 0)], 2),
    ("> > a", true, &[('q', 0), ('q', 2)], 4),
    (">> a", true, &[('q', 0), ('q', 1)], 3),
    (">-a", true, &[('q', 0)], 1),
    ("> - a", true, &[('q', 0), ('i', 2)], 4),
    (">   - b", true, &[('q', 0), ('i', 4)], 6),
    (">\t- a", true, &[('q', 0), ('i', 2)], 4),
    ("> -\ta", true, &[('q', 0), ('i', 2)], 4),
    ("> 1) a", true, &[('q', 0), ('i', 2)], 5),
    ("- > a", true, &[('i', 0), ('q', 2)], 4),
    ("> - > 1. a", true, &[('q', 0), ('i', 2), ('q', 4), ('i', 6)], 9),
    ("  - a", true, &[('i', 2)], 4),
    ("- # Sub", true, &[('i', 0)], 2),
    ("-", true, &[('i', 0)], 1),
    ("-     code", true, &[('i', 0)], 2),
    ("> - [ ] t", true, &[('q', 0), ('i', 2)], 4),
    (">\t- [ ] t", true, &[('q', 0), ('i', 2)], 4),
    ("> - > 1. [x] a", true, &[('q', 0), ('i', 2), ('q', 4), ('i', 6)], 9),
    ("    - [ ] child", false, &[('i', 4)], 6),
    ("    > a", false, &[('q', 4)], 6),
    (">     > x", false, &[('q', 0), ('q', 6)], 8),
    (">     - b", false, &[('q', 0), ('i', 6)], 8),
]
```

- [ ] Step 2: Write the tests in `container_prefix.rs` first.
  - Table test: for each row, `containers()` and `content_start()` equal the row. This covers both reaches.
  - Oracle test: for each standalone row, parse the line as a document with pulldown-cmark, under `Options::empty()` and under the editor's options (`ENABLE_STRIKETHROUGH | ENABLE_TABLES`). Collect each `Start(Tag::BlockQuote)` and `Start(Tag::Item)` in order. For a quote, skip spaces and tabs from the range start to the `>`. For an item, call `item_list_marker` and take `marker.start`. The kinds and bytes must equal the row. The start of the first event after the last container start must equal the content start. If that event is a code block, or if the container has no event inside it, skip this content check.
  Run them. They fail, because the module has no code yet.
- [ ] Step 3: Write the rule.
  - Loop from byte 0, and skip spaces and tabs.
  - If the next byte is `>`, yield a quote. The quote range is the `>`, plus the next byte when that byte is a space or a tab.
  - Else, if the list marker rule finds a marker at that byte, yield an item. Continue after its gap.
  - Else, stop.
  - With no container, the content start is the end of the leading spaces and tabs. Else, it is the end of the last container.
  - For the item, add a crate-internal entry to `list_marker.rs`. It reads a marker at a byte offset of the full line, and the indent starts at a given byte. Columns count from the line start, as `marker_at` does now.
  - Do not change `line_list_marker` or `item_list_marker`.
- [ ] Step 4: Run `cargo test -p kimun_core container_prefix list_marker`. Expected: all pass. If a standalone case disagrees with pulldown-cmark, fix the rule and not the case. Report each case that you changed.
- [ ] Step 5: Run `cargo clippy -p kimun_core --all-targets -- -D warnings` and `cargo fmt --all -- --check`.
- [ ] Step 6: Commit point. Stop and hand off to the reviewer.

### Task 2: `strip_block_markers` in core

Files:
- Modify: `core/src/note/content_extractor.rs` (`strip_block_markers`)

- [ ] Step 1: Add the agreement test first. For each row of the table, `strip_block_markers(line)` equals `line[content_start..].trim_start()`. The final `trim_start` is the function's own rule: `heading_display_text` drops leading blanks on purpose. Run it. Write down each failure. It is a drift to fix in Step 2.
- [ ] Step 2: `strip_block_markers` calls `container_prefix(line).content_start()`, then applies `trim_start` to the rest.
- [ ] Step 3: Run `cargo test -p kimun_core`. Expected: all pass, also the `heading_display_text` tests (`"    # Nested"`, `"- # Sub"`, `"> # Note"`).
- [ ] Step 4: Run clippy and fmt as in Task 1.
- [ ] Step 5: Commit point. Stop and hand off to the reviewer.

### Task 3: The task toggle

Files:
- Modify: `tui/src/logic/editor/editor.rs` (`task_marker_cols`)
- Create: `tui/src/logic/editor/markdown/container_prefix_agreement.rs` (`#[cfg(test)]`, declared in `tui/src/logic/editor/markdown/mod.rs`)

- [ ] Step 1: Save the bench baseline from the Performance gate.
- [ ] Step 2: Add the agreement test first. A task row is a row of the table that meets two conditions: its last container is an item, and its text at the content start begins with `[ ]`, `[x]` or `[X]`. For a task row, `task_marker_cols(line)` gives the char columns `c..c + 3`. Here `c` is the char count of `line[..content_start]`. For every other row, it gives `None`. Keep the existing tests of `task_marker_cols`, and keep `    - [ ] child` working: a nested task with a 4-space indent must toggle.
- [ ] Step 3: `task_marker_cols` takes the content start from `container_prefix`. It requires that the last container is an item with a gap that is not empty. Then it reads the box as it does now. The local skip of `>` and whitespace goes away.
- [ ] Step 4: Run the TUI test command. Expected: all pass.
- [ ] Step 5: Run clippy (`cargo clippy -p kimun-notes --all-targets -- -D warnings`) and fmt.
- [ ] Step 6: Commit point. Stop and hand off to the reviewer.

### Task 4: The quote prefix in the cell plan

Files:
- Modify: `tui/src/logic/editor/markdown/cell_plan.rs` (`quote_prefix_end`, its tests)
- Modify: `tui/src/logic/editor/markdown/container_prefix_agreement.rs`

- [ ] Step 1: Write a test first for the nested quoted item. Parse `> - a\n>   - b` and plan row 1 off the caret. The drawn text must keep the 2-column indent before the bullet, as an unquoted `  - b` under `- a` does. Run it. Expected: it fails, because `quote_prefix_end` hides the indent too. If it passes, stop and report: ADR 0086 then names a visible change that does not exist.
- [ ] Step 2: Add the agreement test. For each row whose first container is a quote and that holds an item, parse the row and plan it off the caret. `quote_hidden_end` equals the end of the last quote range before the first item, counted in chars. For a row with no quote before its first item, such as `- > a` and `  - > a`, it equals 0.
- [ ] Step 3: `quote_prefix_end` takes the containers from `container_prefix`. It returns the end of the last `Quote` before the first `Item`, as a char count. It keeps its guard: 0 when the row has no quote depth or no list sigil in the parse.
- [ ] Step 4: Run the TUI test command. The existing quoted-item tests must pass: `a_quoted_list_item_draws_its_bullet_beside_the_gutter`, `a_quoted_list_item_keeps_its_quote_sigil_on_the_caret_row` and `an_indented_item_that_holds_a_quote_keeps_its_indent`. Run the render snapshots. If a snapshot changes, name it in the report.
- [ ] Step 5: Run `cargo test -p kimun-gui --bin kimun-gui`. The GUI editor reads this cell plan.
- [ ] Step 6: Run clippy and fmt.
- [ ] Step 7: Commit point. Stop and hand off to the reviewer.

### Task 5: The guard post-pass of the editor parse

Files:
- Modify: `tui/src/logic/editor/markdown/parsed_buffer.rs` (the blockquote depth post-pass)
- Modify: `tui/src/logic/editor/markdown/container_prefix_agreement.rs`

- [ ] Step 1: Add the agreement test first. If the depth count of the post-pass is not a function yet, move it into a small function in `parsed_buffer.rs`. For each row of the table, that function gives the number of quote containers before the first item. Run it against the current code. Expected: it passes. The post-pass result does not change (ADR 0086, Consequences).
- [ ] Step 2: The post-pass takes the depth from `container_prefix(line).containers()`, and counts the quotes until the first item.
- [ ] Step 3: Run the TUI test command, the display oracle, both fuzz variants with `KIMUN_FUZZ_SEEDS=500`, and the widener soak.
- [ ] Step 4: Run the bench comparison. Put the table in your report.
- [ ] Step 5: Run clippy and fmt.
- [ ] Step 6: Commit point. Stop and hand off to the reviewer.

### Task 6: Final check and report

- [ ] Step 1: Search for quote prefix code that this plan missed: `rg -n "'>'|b'>'|\"> \"|trim_start_matches\(\[?'>'" core tui gui`. For each hit outside `container_prefix.rs`, write in the report why it stays. These known hits stay:
  - The two runs in `core/src/note/walk.rs`.
  - `item_list_marker` in `list_marker.rs`, which skips a `>` in a pulldown range.
  - `first_sentence` in `core/src/wiki_answer.rs`, which reads model output.
  - `tui/src/clip/extract.rs`, which reads outside text.
- [ ] Step 2: If a known limit of ADR 0085 changed beyond what ADR 0086 says, add a new dated amendment section to ADR 0085. The pointer amendment that names ADR 0086 is already there.
- [ ] Step 3: Run the Performance gate a second time.
- [ ] Step 4: Run the full CI gate set that `.github/workflows/check.yml` names.
- [ ] Step 5: Write the report. List each visible change, each case added to the table, each drift found in Task 2 and the bench table.
- [ ] Step 6: Commit point. Stop and hand off to the owner.
