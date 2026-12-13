# 0086. One core rule reads a line's container prefix

Date: 2026-12-13

## Status

Accepted on 2026-12-13. This is candidate 1 of the architecture review of 2026-12-13 on how the code reads Markdown elements. It replaces decision 5 of ADR 0085 for the quote prefix of `task_marker_cols`. Plan: `design/plans/2026-12-13-container-prefix-plan.md`.

## Context

A container prefix is the quote markers (`>`) and list markers in front of a line's content. CommonMark calls quotes and list items container blocks. ADR 0085 gave the list marker one core rule, `kimun_core::note::list_marker`. That rule stops at the `>`, so each caller reads the quote part of the prefix again with its own rule.

Four places read the quote part by hand:

1. The guard post-pass in `tui/src/logic/editor/markdown/parsed_buffer.rs`. It counts the `>` in the leading run of `>`, spaces and tabs, and sets `LineConstructKind::Blockquote(depth)`. Only the incremental parse widener reads that kind. The drawn quote depth comes from pulldown-cmark and does not change.
2. `quote_prefix_end` in `tui/src/logic/editor/markdown/cell_plan.rs`. It hides the run of `>`, spaces and tabs before a quoted list item off the caret row.
3. `task_marker_cols` in `tui/src/logic/editor/editor.rs`. It skips the run of `>` and whitespace, then calls `line_list_marker` on the rest.
4. `strip_block_markers` in `core/src/note/content_extractor.rs`. It loops over `>` and list markers with `trim_start` between them.

The copies disagree:

- Each copy treats all spaces after `>` as part of the quote. CommonMark gives the quote marker only one optional space. The other spaces are the indent of the next container or the content.
- `task_marker_cols` counts tab stops from the text after the `>`, not from the line start. The ADR 0085 amendment records this as a known limit.
- Copies 1 and 2 stop at the first character that is not `>` or whitespace. Copy 4 reads through list markers. So `> - > a` has one quote before its content in the guard and two in copy 4. Each answer is right for its own question, but the code does not say which question each copy asks.
- From a reading of the code, `quote_prefix_end` also hides the indent of a nested quoted item. So `>   - b` under `> - a` draws flush against the quote gutter. The plan starts with a test that confirms this.

The quote fixes of the ADR 0085 build had to change copies 2 and 3 one at a time. The final review of that build found two bugs in this gap.

Two walks in `core/src/note/walk.rs` (`rebuild_code_span` and `source_text`) also skip a run of `>`, spaces and tabs. They strip the prefix of a continuation line inside a range that pulldown-cmark already gave. If such a line starts with `>`, that `>` opens a quote and ends the range. So the simple run is correct there.

## Decision

1. One core module, `kimun_core::note::container_prefix`, reads the container prefix of one line. `list_marker` keeps its interface. The new module calls the marker rule of `list_marker` at a byte offset inside the full line, so columns count from the line start.
2. The rule is line-local. It reads the line as written, with no context from the lines above. It does not decide indented code or a lazy continuation line, because those need the lines above. A caller that has a parse uses the parse for those facts.
3. The rule accepts any indent before each container, as `line_list_marker` does. A nested item with an indent of 4 columns, such as `    - [ ] child`, is common. Only the lines above tell it apart from indented code.
4. A quote marker is the `>` and at most one column after it. A tab after `>` belongs to the quote range in bytes. Its other columns count toward the next container in columns. The other spaces belong to the indent of the next container or to the content.
5. The rule reads every container on the line, in any mix, such as `> - > 1. a`. It has no fixed depth limit.
6. The interface is one function, `container_prefix(line)`, which returns a small value. The value walks the line again on request and allocates nothing. It answers with the containers in order (a quote range, or an item with its `ListMarker`) and with the content start. A caller that needs a quote depth counts the quote containers that it wants.
7. These four places call the rule: the guard post-pass, `quote_prefix_end`, `task_marker_cols` and `strip_block_markers`. The two walks in `walk.rs` keep their run.
8. `quote_prefix_end` hides the quote ranges before the first list item, and no more. The indent after the last quote marker stays visible.
9. Tests:
   - A new case table lives in `core/tests/fixtures/container_prefix_cases.rs`. Each case has a line, its containers, its content start and a reach. The reach is standalone or needs a parent.
   - A standalone case has every indent below 4 columns. An oracle test parses it as a one-line document with pulldown-cmark. The start of each `BlockQuote` and `Item` and the start of the content must equal the rule.
   - A case that needs a parent has an indent of 4 columns or more. The table pins its values by hand, and the oracle skips it.
   - One agreement test for each of the four places reads the table.

## Considered options

- Grow `list_marker.rs` to read quotes too. Rejected: it mixes two concepts, and seven callers of the marker rule do not need quotes.
- Take the prefix from pulldown-cmark ranges, as `item_list_marker` does. Rejected: `task_marker_cols` and `strip_block_markers` have no parse.
- An indent limit of 3 columns for each container, so that the rule can report indented code. Rejected: a line alone cannot tell a nested item from indented code. The limit breaks the task click on nested tasks with a 4-space indent, and `heading_display_text` on `    # Nested`.
- Include the two walks in `walk.rs`. Rejected: they read continuation lines inside a parsed range, which is a different question, and their run is correct there.

## Consequences

- Visible changes, each one tested by the plan:
  - On a quoted task whose gap holds a tab, such as `> - \t[ ] a`, the toggle counts tab stops from the line start. The old click target, which toggled nothing, goes away. This closes the first known limit of the ADR 0085 amendment.
  - Take a quoted list item with more than one space after the `>`, such as `>  - a`. Off the caret row, it keeps the extra columns as indent, as an unquoted ` - a` does.
  - A nested quoted list item keeps its indent off the caret row.
  - A task box after an item, a quote and another item, such as `> - > 1. [x] a`, toggles. Before, the click found no box.
- The guard post-pass counts only the quotes before the first list item, as it does now. Its results do not change. The soak test covers it.
- `heading_display_text` gives the same results, because the rule accepts any indent.
- The guard post-pass runs on each plain or blank row of each parse. The plan has a performance gate for the editor parse.

## Amendment, 2026-12-13: mixed nesting on one row

Known limit: off the caret row, a row draws one quote gutter and one list marker. So `> - > - > - a` draws as three bars, one bullet and `a`. All quote markers become bars on the left, the first list marker draws as the bullet, and the inner markers stay hidden. `- > - a` also draws its bar left of the bullet, though the quote sits inside the item. The caret row shows the source. A drawing with bars between the bullets needs a change to the row gutter that both editors use, and the case is rare. Test: `a_row_with_mixed_nesting_draws_one_gutter_and_one_bullet`.
