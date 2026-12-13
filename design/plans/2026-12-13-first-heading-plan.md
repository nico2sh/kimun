# First heading rule: implementation plan

> For agentic workers: use superpowers:executing-plans to carry out this plan. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: the ingest title, the duplicate check and the clip title find the first heading with core's `note_headings`. The three frontend line readers go.

Source of the decisions: `design/adr/0088-one-core-rule-finds-a-notes-first-heading.md`.

## Global constraints

- Core gets no new function (ADR 0088, decision 3).
- Visible changes are allowed only as ADR 0088 lists them. Each one has a test.
- The `agent` module names no `crate::` item outside itself.
- The owner commits. Do not commit.
- Test commands: TUI `cargo test -p kimun-notes --lib`, GUI `cargo test -p kimun-gui --bin kimun-gui`.

### Task 1: The ingest title

Files:
- Modify: `tui/src/ask/ingest.rs` (`heading_or` and its tests)

- [x] Step 1: Add tests first, next to `heading_or_skips_toml_frontmatter_and_a_byte_order_mark`. Each text below gives the title shown:
  - `#tag line`, then `# Real`: `Real`
  - a fence that holds `# code`, then `# Real`: `Real`
  - `    # indented`, a blank line, then `# Real`: `Real`
  - `####### seven`, then `# Real`: `Real`
  - `# Title ##`: `Title`
  - `# **Bold** [[t|Alias]]`: `Bold Alias`
  - `Setext` over `=====`: `Setext`
  - `- # in list`, then `# Real`: `in list`
  - a text with no heading: the fallback
- [x] Step 2: Run the tests. Expected: they fail on every row except the last one.
- [x] Step 3: `heading_or` takes the text of the first item of `kimun_core::note::note_headings(text)`, else the fallback.
- [x] Step 4: Run the tests. The existing front matter and byte-order-mark test must still pass.

### Task 2: The duplicate check

Files:
- Modify: `tui/src/agent/tools/runner.rs` (`first_heading`, `unchecked_create` and the tests)

- [x] Step 1: Add a test first. A create from a source, with the duplicate check on, has a text whose first line is `#beekeeping`, then `# Hive notes`. A search for `hive notes` counts as the check, and a search for `beekeeping` does not count through the heading.
- [x] Step 2: Run the test. Expected: it fails.
- [x] Step 3: Delete `first_heading`. `unchecked_create` takes the text of the first item of `kimun_core::note::note_headings(text)`.
- [x] Step 4: Run the runner tests.

### Task 3: The clip title

Files:
- Modify: `tui/src/clip/extract.rs` (`first_heading` and the tests)

- [x] Step 1: Add tests first, next to `markdown_takes_its_title_from_the_first_heading`:
  - `- # in list`, then `# Real`: `in list`
  - `    # indented`, a blank line, then `# Real`: `Real`
  - `# Title #`: `Title`
  - `# **Bold** words`: `Bold words`
  - `Setext` over `=====`: `Setext`
  - `Sub` over `-----`, then `# Real`: `Real`
- [x] Step 2: Run the tests. Expected: they fail on every row except the indented row and the last row.
- [x] Step 3: `first_heading` passes the first 200 lines of the text to `note_headings`. It takes the first heading of level 1 and cleans its text with `clean_title`.
- [x] Step 4: Run the clip tests. The existing tests must still pass, which includes the level-1 rule of `## Not it`.

### Task 4: Checks and review

- [x] Step 1: Run the core, TUI and GUI test commands, clippy with `-D warnings`, fmt and `.github/scripts/check-design-records.py`.
- [x] Step 2: Search the frontends for a line that starts with `#` read as a heading. Expected: no hit outside `snippet` in `runner.rs`, which removes `#` marks for a one-line preview and reads no heading.
- [x] Step 3: Ask for one review of the whole change. Report each visible change with its test.
