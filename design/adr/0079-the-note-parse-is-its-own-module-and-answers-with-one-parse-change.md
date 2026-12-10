# 0079. The note parse is its own module and answers with one parse change

Date: 2026-12-09

## Status

Accepted on 2026-12-09. This is candidate 3 of the render architecture review of 2026-12-09. It is an internal refactor with no visible change, so it has no spec.

## Context

About 650 lines of `tui/src/logic/editor/display.rs` only parse the note. They hold these parts:

- `ParseState`, which is a real parse or a placeholder parse.
- Gate 1 of `update_sized`.
- `try_incremental_parse`, about 365 lines. It has guards for a change in the line count, for no damage and for risky old row kinds. It also has guards for the opener shape, the lazy depth and blank rows that change. It has a strict widener tier with a heuristic fallback, a check of the rows below the splice and a heuristic check.
- The debug compare with a full parse.
- `take_pending_full_parse` and `install_full_parse`.
- `note_damage`, `note_bulk_edit` and `note_swapped_snapshot`.
- `fence_ranges`, the search for the front matter, and the rebuild of the `Footnotes` model.
- `TextChangeKind`, `last_parse_was_incremental`, `SplicePath` and `full_rebuild_pending`.

`tui/src/logic/editor/parse_incremental.rs` holds only pure helpers: the damage diff, the widener tiers and range helpers.

The display reads three parse signals in a fixed order: `last_text_change`, `last_parse_was_incremental` and `full_rebuild_pending`. Nothing enforces that order. A test of the parse must build a whole display. About 13 display tests check only the parse, and `tui/tests/incremental_property.rs` drives the parse through `MarkdownEditorView`.

The plan `design/plans/2026-12-09-view-stamps-plan.md` closes with three known limits of the incremental parse. They have one root. The reset boundaries model only the block state, and the strict path checks nothing outside the range it parses again. Link reference definitions reach across the whole note.

## Decision

1. One module, `tui/src/logic/editor/note_parse.rs`, holds the type `NoteParse`. It owns everything that a fresh parse of the text gives again:
   - The parse state with its placeholder, its own copy of the previous text, and the generation.
   - The damage, the bulk edit flag and the swapped snapshot flag.
   - Every guard and every check of the incremental parse, and the splice diagnostics.
   - The install of a background parse.
   - `fence_ranges`, the front matter rows and the `Footnotes` model.
   - The one large-note threshold. The row-look store imports it from this module.
2. An update of `NoteParse` returns one parse change, `ParseChange`, with three cases:
   - `Nothing`: the parse did not change.
   - `Rows`: some rows were parsed again. It carries that range and the edit.
   - `All`: the whole parse changed. It carries the edit. If the change in the line count is known, it carries that too.

   A front matter block that moved gives `All`. `install_full_parse` returns whether it installed the background parse. The display turns the answer into candidates for the row-look store (ADR 0078) and into `follow_edit` for the view stamps. After an install, the display does its own view work. `TextChangeKind`, `last_parse_was_incremental` and `full_rebuild_pending` are no longer signals that the display reads in order.
3. These stay in the display: the footnote number stamps, the tables, the row looks, the layout and the frame. The widths of the code box and the front matter box, and the front matter reveal, also stay.
4. `widen_to_safe` stays as the fallback tier. Only its doc note changes, because the note about removing it is out of date. Its removal is a later decision, made with metrics.
5. The tests follow the seam:
   - The tests that check only the parse move into the module and run without a display.
   - `incremental_property.rs` drives the module directly.
   - The soak test splits in two: a parse soak, and a view soak with the oracle.
   - The three limits of the parser become named parse tests marked `#[ignore]`. This move does not fix them.
   - `investigate_list_fence_indented_code_interaction` only prints. It gets an assert, or it is deleted.
   - The doc of `note_bulk_edit`, which sits on the wrong item, moves to its function.
   - The process-wide widener metrics stay.
6. The refactor changes nothing that the user sees. Consequence 7 gives the one exception.

## Considered options

- Leave the parse in the display and move only helpers into `parse_incremental.rs`. Rejected. The display still holds the parse state and reads the signals in an order that nothing enforces. A parse test still needs a whole display.
- One module for the parse and the row looks together. Rejected. The row-look store (ADR 0078) already has its own seam and its own oracle. The parse answers what the text means, and the store answers how each row draws. One module joins two reasons to change.
- Fix the three limits of the parser in the same move. Rejected. A move that also changes behavior is hard to review, and a failing gate then has two possible causes. The named ignored tests keep the limits in view for a later fix.

## Consequences

1. The display no longer parses. It sends edits to `NoteParse` and acts on one `ParseChange`. It cannot read a parse signal in the wrong order, because no such signals remain.
2. A parse test needs no display, no layout and no width.
3. The test seam for the parse is the module itself, with `incremental_property.rs` and the parse soak. The view keeps the fresh-view oracle and the view soak.
4. The gates of ADR 0078 hold: the oracle, both fuzz variants, `KIMUN_FUZZ_SEEDS=500`, the soak and the desktop suite. No bench is more than 5% slower than the `tables` branch.
5. Out of scope: the fix of the three parser limits, the removal of `widen_to_safe`, and every part of the display listed in decision 3.
6. ADR 0041, ADR 0076, ADR 0077 and ADR 0078 still hold. The parse change feeds the candidates of the row-look store.
7. If a visible change makes the editor faster, easier to use or more correct, it is allowed. No other visible change is allowed. Each one is named in an amendment to this ADR, covered by a test, and reported at its commit point. None is named yet.

## Amendment, 2026-12-10: a partial parse resolves references against the note's definitions

The user decided this on 2026-12-10. It fixes one of the parser limits that consequence 5 left out of scope. The follow-up section of `design/plans/2026-12-09-note-parse-plan.md` describes the limit.

### Context

A partial parse reads only the rows of its window. A link reference definition outside the window does not exist for it. So a keystroke on the row of a reference, or on another row of its paragraph, can draw the reference as plain text. The reverse also happens. An edit of a definition does the same to references far from it. The wrong look stays until the next full parse, which comes with the next change in the row count, such as Enter. No text is lost. The limit with a repeated footnote label has the same root: the partial parse does not see a `[^label]:` definition outside its window.

### Decision

1. `NoteParse` keeps the set of definition labels of the whole note. A partial parse resolves the references in its window against that set, through the broken-link callback of pulldown-cmark. So a reference draws as it does in a full parse.
2. An edit that adds, removes or renames a definition label falls back to a full parse. The parse finds such an edit when the definitions of its window differ from the note's definitions on the same rows. pulldown-cmark keeps only the first definition of a label. So a window that defines a label a second time also falls back to a full parse.
3. The fix also closes the limit with a repeated footnote label. The parser options do not turn on footnotes, so `[^1]:` is a plain link reference definition for pulldown-cmark, and it takes the same path. The test `a_repeated_footnote_label_parses_as_a_full_parse_does` exists in `note_parse/tests.rs` and in `display/fuzz_tests.rs`, and both lost their `#[ignore]` mark. The 11 fuzz seeds of this limit left the skip list. The limit with the lazy depth has a different cause and stays out of scope. Its seed 414 stays on the skip list.

### Considered options

- The reviewer's guard: a full parse whenever the note has a definition and the window holds a `[`. Rejected. In a long note with reference links, most keystrokes then fall back to a full parse.

### Consequences

- A new bench, `reference_link_insert_5000_lines` in `tui/benches/editor_parse.rs`, types in a long note with reference links. The test `typing_among_many_reference_links_splices` guards the same speed: a keystroke in such a note stays a partial parse. The gates of consequence 4 still hold.
- This is a visible change under consequence 7, because it makes the editor more correct. A reference now keeps the look of a full parse while the user types near it or edits its definition.
- The tests that cover the fix:
  - In `tui/src/logic/editor/note_parse/tests.rs`: `typing_on_a_reference_row_resolves_it_against_a_far_definition`, `typing_on_the_next_row_of_a_reference_paragraph_resolves_it_against_a_far_definition`, `a_definition_added_far_from_its_reference_parses_as_a_full_parse_does`, `a_definition_removed_far_from_its_reference_parses_as_a_full_parse_does` and `a_definition_renamed_far_from_its_reference_parses_as_a_full_parse_does`.
  - In `tui/src/logic/editor/display.rs`, module `parse_change_tests`: `typing_on_a_reference_with_a_far_definition_matches_a_fresh_view`.
  - These tests lost their `#[ignore]` mark: `a_link_reference_definition_changes_a_far_row_as_a_full_parse_does` in `note_parse/tests.rs`, and both copies of `a_repeated_footnote_label_parses_as_a_full_parse_does` (decision 3).
- One known gap stays, and it is not fixed. The parse matches labels in lowercase, but pulldown-cmark uses full Unicode case folding. So a reference `[STRASSE]` with the definition `[straße]: url` outside the window draws as plain text until the next full parse. That was also the behavior before the fix. The case is rare, and no text is lost. On 2026-12-10, the user decided to skip it, because it is rare and its result is the behavior from before the fix.
