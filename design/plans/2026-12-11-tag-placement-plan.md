# Tag placement: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: one core rule decides where a `#name` in note text counts as a tag. The index, the editor highlight, the autocomplete vetoes and the image embed finder all use that rule.

Architecture: a core fold, `TagPlacement`, reads the pulldown events that each caller already produces and answers with the tag spans and the exclusion zones. The index walk feeds it the events of the whole body. The editor feeds it the events of its window parse. `ExclusionZones::from_text` parses once and feeds it, and autocomplete keeps its per-revision cache. The walk, after two footnote fixes, is the reference.

Tech stack: Rust, `pulldown-cmark` (one workspace version for core and the TUI), `regex`, criterion benches.

Source of the decisions: the owner's decisions of 2026-12-11, recorded in ADR 0082 by Task 1. Read before you start: `design/adr/0079-the-note-parse-is-its-own-module-and-answers-with-one-parse-change.md`, `design/adr/0081-a-tag-name-is-one-core-rule-and-tags-have-no-hierarchy.md`, `design/adr/0078-one-row-look-store-decides-which-rows-to-lay-out-again.md`, and the Label entry in `CONTEXT.md`.

## Global constraints

- The index walk is the reference. The editor and autocomplete change to match it.
- Wikilinks, Markdown links and footnotes keep their shared core scanners (`wikilink_matches`, `md_link_matches`, `footnote_marker_spans`, `footnote_definition_span`).
- Keep the parser configurations as they are: the walk uses `Options::empty()`, the editor uses `PARSER_OPTIONS` (`ENABLE_STRIKETHROUGH | ENABLE_TABLES`), and Ask uses `ASK_PARSER_OPTIONS`. The fold gives the same tags under `Options::empty()` and under `PARSER_OPTIONS`.
- No second pulldown pass per keystroke in the editor.
- Autocomplete keeps the rule of `tui/src/logic/autocomplete/trigger.rs:101-106`: a keystroke with no `#` or `[[` opener never pays for a full-buffer scan.
- Index `VERSION` stays `"0.21"`. It is unreleased, so no new bump.
- Visible changes are allowed. Each one is named in the case table of Task 2 and listed in the final report.
- The owner commits. Do not commit. After each task, stop at its commit point and hand off to the reviewer.
- Test commands: core `cargo test -p kimun_core`, TUI `cargo test -p kimun-notes --lib`, GUI `cargo test -p kimun-gui --bin kimun-gui`. Never `--lib` for the GUI. A random GUI test fails in about one of three full runs under load: run it again before you debug it.

## Performance gate

- Editor (ADR 0078, ADR 0079): no keystroke or frame bench in `tui/benches/editor_parse.rs` gets more than 5% slower, `reference_link_insert_5000_lines` included. Save a criterion baseline before Task 5 changes any code: `cargo bench -p kimun-notes --bench editor_parse -- --save-baseline before-placement`. Compare after Task 5 and after Task 7 with `--baseline before-placement`.
- The display oracle, both fuzz variants, `KIMUN_FUZZ_SEEDS=500` and the soak stay green after Task 5 and after Task 7.
- Core: `bench_label_matches` and `bench_extract_labels` in `core/benches/indexing.rs` are no more than 5% slower than `main`. Make a `main` worktree in your scratch folder with its own `CARGO_TARGET_DIR`, because a shared target folder ran a stale binary before. Run `cargo bench -p kimun_core --bench indexing -- label` in both trees and compare the mean times. Do this after Task 4 and after Task 7. Put the table in your report.

## Review focus

1. Frontmatter that changes the parse of the body. A frontmatter line `<div>` opens an HTML block in the editor parse. That block can run into the body. The walk does not parse the frontmatter, so it does not see the block. The plan accepts this difference. Task 1 records it in the ADR as a known limit. Task 5 pins it with a test, so a later change shows it.
2. Typing a fence that makes or breaks a frontmatter block. Rows far from the edit move between frontmatter and body, so their Label elements must change. If the block moves, Task 5 takes the full-parse path. Task 5 tests it.
3. A non-footnote link reference definition, such as `[r]: #anchor`. The walk drops it, but the editor highlights it today and the zones allow it. It is in the case table of Task 2.
4. A tag split across two text events, such as `#a&amp;b` or `#tag\` at a hard break. The fold counts only a match that lies wholly inside one text event, as the walk does. Task 4 tests that the fold gives the walk's answer for both forms.
5. A cursor right after an escaped `#` (`\#ta`) in the editor and the query box. No popup opens. Task 3 tests it.

---

### Task 1: ADR 0082 and the glossary entry

Files:
- Create: `design/adr/0082-one-core-rule-decides-where-a-tag-counts.md`
- Modify: `CONTEXT.md` (section Note content, next to Label at line 765)

- [ ] Step 1: Write the ADR in the format of ADR 0081 (Status, Context, Decision, Considered options, Consequences). Status: accepted on 2026-12-11, candidate 1 of the architecture review of 2026-12-11. Context: the three paths and the disagreement table from the probe (copy the table from the leader handoff, and add the row for `[r]: #anchor`). Decision: the owner's decisions 1 to 11, in plain words. Add two implementation decisions that this plan makes:
  - The escape rule (`\#x`) lives in `is_tag_at_word_boundary`, next to the `&` rule. So the trigger, `label_matches` and the walk read it from one place.
  - A link reference definition that is not a footnote definition is a link zone.
  Consequences: the visible changes from the case table, the editor frontmatter limit of Review focus item 1, and that ADR 0081 stays as it is.
- [ ] Step 2: Add this entry to `CONTEXT.md`, right after Label:

```markdown
**Tag placement**:
The core rule that decides where a `#name` in note text counts as a tag: in prose, and not in code, HTML, a link, a wikilink, a link reference definition, a footnote marker or frontmatter, and not after a backslash. The index walk, the editor highlight, the autocomplete and the image embed finder use it. It is separate from the tag-name rule, which decides what a name holds (ADR 0081).
_Avoid_: hashtag exclusion, exclusion zones (one output of the rule, not the rule).
```

- [ ] Step 3: Run `python3 .github/scripts/check-design-records.py` (or the design-records gate that `.github/workflows/check.yml` names). Expected: no findings.
- [ ] Step 4: Commit point. Stop and hand off to the reviewer.

### Task 2: The parity test over the probe cases

Files:
- Create: `core/tests/fixtures/tag_placement_cases.rs` (the case table, included by both crates)
- Create: `tui/src/logic/editor/markdown/tag_placement_parity.rs` (`#[cfg(test)]`, declared in `tui/src/logic/editor/markdown/mod.rs`)

Interfaces:
- Produces: the case table, a Rust expression of type `&[(&str, &[&str])]`: the note text and the expected tag names, sorted. Core tests read it with `include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tag_placement_cases.rs"))`, and TUI tests with `include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../core/tests/fixtures/tag_placement_cases.rs"))`.

The case table. The comment on a row names a visible change and the path it changes for.

```rust
&[
    ("<div>\n#htmlblock\n</div>\n", &[]),                 // editor
    ("a <span title=\"x\">#inlinehtml</span> b", &["inlinehtml"]),
    ("a <a href=\"#frag\">x</a>", &[]),                   // editor
    ("[#reflink][r]\n\n[r]: http://x\n", &[]),            // zones
    ("[r]: #anchor\n", &[]),                              // editor, zones
    ("[#spaced](my note.md)", &[]),                       // editor
    ("[t](http://x.com/#dest)", &[]),
    ("[[#wiki]]", &[]),
    ("![[pic.png#emb]]", &[]),
    ("[^1]: #footdef", &["footdef"]),                     // walk
    ("see [^#fn] x", &[]),                                // walk, zones
    ("# #inheading", &["inheading"]),
    ("<https://x.com/#autolink>", &[]),                   // zones
    ("https://x.com/#bareurl", &["bareurl"]),
    ("---\ntitle: #fm\n---\nbody", &[]),                  // editor
    ("```\n#fenced\n```", &[]),
    ("para\n\n    #indented\n", &[]),
    ("`#inline`", &[]),
    ("| a | #cell |\n|---|---|\n| #c2 | b |", &["c2", "cell"]),
    ("~~#strike~~ *#em*", &["em", "strike"]),
    ("> #quote", &["quote"]),
    ("- #item", &["item"]),
    ("text &#tag; x", &[]),
    ("a\\#escaped b", &[]),                               // walk, editor, zones
    ("a\\\\#literal b", &["literal"]),
    ("[x](<my #dest.md>)", &[]),
    ("**#tag_with_underscore** #a_b_c", &["a_b_c", "tag_with_underscore"]),
]
```

The three answers the test compares, each sorted:
- walk: `kimun_core::note::extract_labels(text)`.
- zones: `scan::label_matches(text)` filtered by `!ExclusionZones::from_text(text).contains(m.byte_start + 1)`, names only.
- editor: the `ElementKind::Label` elements of `ParsedBuffer::parse_lines` over `text.split('\n')`, each element's text without its `#`. Use the frontmatter-aware entry that Task 5 adds once it exists. Until then, use `parse_lines`.

- [ ] Step 1: Write the case table and three tests in the parity file: `the_walk_places_tags_by_the_reference`, `the_zones_place_tags_by_the_reference` and `the_editor_places_tags_by_the_reference`. Each loops over the cases and collects every mismatch into one message, with the case text, the expected list and the actual list.
- [ ] Step 2: Run `cargo test -p kimun-notes --lib tag_placement_parity`. Expected: all three fail, with the mismatches of the probe table. Put the three failure lists in your report.
- [ ] Step 3: Mark each test `#[ignore = "passes after Task N of design/plans/2026-12-11-tag-placement-plan.md"]`, with N = 3 for the walk, 5 for the editor, 6 for the zones. The task that makes a test pass removes its `ignore`.
- [ ] Step 4: Run `cargo test -p kimun-notes --lib`. Expected: pass.
- [ ] Step 5: Commit point. Stop and hand off to the reviewer.

### Task 3: The walk footnote fixes and the escape rule

Files:
- Modify: `core/src/note/content_extractor.rs` (`is_tag_at_word_boundary`)
- Modify: `core/src/note/walk.rs` (`walk`, near lines 797-805 and the tag filter after the event loop)
- Modify: `tui/src/logic/editor/markdown/tag_placement_parity.rs` (remove the walk test's `ignore`)
- Test: `core/src/note/content_extractor.rs` tests, `core/src/note/walk.rs` tests, `tui/src/logic/autocomplete/trigger.rs` tests

Behavior:
- `is_tag_at_word_boundary(text, hash, name_end)`: if an odd run of backslashes ends right before `hash`, it also returns false. `\#x` is not a tag, `\\#x` is. Update its doc comment.
- Walk, footnote marker: a candidate that lies inside a footnote marker span (`footnote_marker_spans` on the candidate's line) is not a tag. Run the marker scanner only on a line that holds `[^`.
- Walk, footnote definition: `Options::empty()` reads `[^1]: #footdef` as a link reference definition, so no text event holds it. Take each reference definition whose label starts with `^`. The candidates after its `]:` count as tags. Read the definitions from `into_offset_iter().reference_definitions()`, as the editor does. `walk::events` wraps the parser. Make it return the definitions next to the events.

- [ ] Step 1: Write the failing tests.

```rust
// content_extractor.rs tests
#[test]
fn an_escaped_hash_is_not_a_tag() {
    assert!(names("a\\#x b").is_empty());
    assert_eq!(names("a\\\\#x b"), ["x"]);
    assert!(!crate::note::scan::is_tag_at_word_boundary("\\#x", 1, 3));
}

// walk.rs tests
#[test]
fn a_tag_in_a_footnote_definition_counts() {
    assert_eq!(crate::note::extract_labels("[^1]: #footdef"), ["footdef"]);
    assert_eq!(crate::note::extract_labels("x\n\n[^n]: see #a\n"), ["a"]);
}

#[test]
fn a_footnote_marker_label_is_not_a_tag() {
    assert!(crate::note::extract_labels("see [^#fn] x").is_empty());
    assert_eq!(crate::note::extract_labels("see [^#fn] #real"), ["real"]);
}
```

In the trigger tests, add `escaped_hash_opens_no_popup`: `ctx("a \\#ta", 6)` is `None`, and `ctx("a \\\\#ta", 7)` opens with the query `ta`.

- [ ] Step 2: Run `cargo test -p kimun_core` and `cargo test -p kimun-notes --lib autocomplete::trigger`. Expected: the new tests fail.
- [ ] Step 3: Make the three changes.
- [ ] Step 4: Remove the `ignore` of `the_walk_places_tags_by_the_reference`. Run `cargo test -p kimun_core` and `cargo test -p kimun-notes --lib`. Expected: pass, the walk parity test included. If `extraction_snapshot` changes, regenerate it with `UPDATE_SNAPSHOT=1` and list each changed note. Each change must be a footnote or an escaped `#`.
- [ ] Step 5: Commit point. Stop and hand off to the reviewer.

### Task 4: The tag placement fold in core, used by the walk

Files:
- Create: `core/src/note/tag_placement.rs`
- Modify: `core/src/note/walk.rs`. `TextBlocks`, `Wiki`, `TextBlock` and `escaped` become `pub(in crate::note)`, and the fold drives `TextBlocks`. `walk` reads its tags, wikilinks and found links from the fold. `prose_text` takes the fold's tags as its candidates and drops its own link check.
- Modify: `core/src/note/mod.rs` (declare the module, re-export the public items from `scan`)
- Modify: `core/src/note/content_extractor.rs` (`ExclusionZones` gets the fields the fold fills, see Interfaces)
- Test: `core/src/note/tag_placement.rs` tests

Interfaces:
- Produces, re-exported from `kimun_core::note::scan`:
  - `pub struct TagPlacement<'s>`.
  - `impl<'s> TagPlacement<'s> { pub fn new(src: &'s str, body_start: usize) -> Self; pub fn step(&mut self, event: &pulldown_cmark::Event<'_>, range: &Range<usize>); pub fn reference_definition(&mut self, label: &str, span: Range<usize>); pub fn finish(self) -> PlacedTags<'s>; }`. `src` is the text the event ranges index. No tag starts before `body_start`. `step` takes the events in order. `reference_definition` takes each definition the parser kept.
  - `pub struct PlacedTags<'s> { pub tags: Vec<LabelMatch<'s>>, pub zones: ExclusionZones }`. `tags` are in document order, with byte ranges in `src`. `zones` are in `src` coordinates, with `body_start` as the frontmatter end.
  - Crate-private, for the walk: `pub(in crate::note) fn with_link_offset(src: &'s str, offset: usize) -> Self`. `offset` is the byte of `src` in the note, the walk's `body_start`. The `WalkLink` ranges need it.
  - Crate-private, for the walk: an accessor on `PlacedTags` that gives the `TextBlocks` results (`Vec<Wiki>`, `Vec<WalkLink>`).
- `ExclusionZones` fields after this task:
  - `text_len` and `frontmatter_end`, as today.
  - `code`: code blocks, code spans, HTML blocks and inline HTML.
  - `links`: outermost pulldown links and images, found links, and non-footnote reference definitions.
  - `wikilinks` and `footnote_markers`.
- The checks: `contains` checks all of them. `contains_code_link_or_frontmatter` checks the frontmatter, `code` and `links`. `from_text` keeps its old body in this task. Task 6 switches it.

The rule. If all of these conditions are true, a match of `label_matches(src)` is a tag:
1. It starts at or after `body_start`.
2. It lies wholly inside one `Event::Text` range.
3. That text event is outside every code block and at link depth 0 (no open `Link` or `Image`).
4. It overlaps no wikilink and no found link. The fold drives the walk's `TextBlocks` for these, with the walk's `[[` and `](` shortcut.
5. It is not inside a footnote marker span.

A footnote definition body is the text after the `]:` of a reference definition whose label starts with `^`. No event holds it. The fold places tags in it by every rule above, the same as in the note. See the amendment of 2026-12-11 at the end of this plan. The escape rule is already in `label_matches` (Task 3).

- [ ] Step 1: Write the failing tests in `tag_placement.rs`. Add a test helper `fn placed(text: &str, options: Options) -> Vec<String>`. It parses `text` with `Parser::new_ext(text, options).into_offset_iter()`. It feeds every reference definition and every event to `TagPlacement::new(text, 0)`. It returns the sorted tag names.

```rust
const CASES: &[(&str, &[&str])] =
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tag_placement_cases.rs"));

#[test]
fn the_fold_places_tags_by_the_reference_under_both_option_sets() {
    let editor = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES;
    for (text, want) in CASES {
        if text.starts_with("---") { continue; } // the frontmatter case needs body_start
        assert_eq!(placed(text, Options::empty()), *want, "empty: {text:?}");
        assert_eq!(placed(text, editor), *want, "editor: {text:?}");
    }
}

#[test]
fn no_tag_starts_before_body_start() {
    let text = "---\ntitle: #fm\n---\n#body";
    // body_start = the byte after the closing fence line
    assert_eq!(names_with_body_start(text, 19), ["body"]);
}

#[test]
fn a_match_split_across_text_events_follows_the_walk() {
    // An entity and a hard break split text events. The walk is the
    // reference, so the fold gives what extract_labels gives.
    for text in ["#a&amp;b x", "x #tag\\\ny", "#a&#45;b"] {
        assert_eq!(placed(text, Options::empty()), crate::note::extract_labels(text), "{text:?}");
    }
}

#[test]
fn the_walk_and_the_fold_agree_on_the_corpus() {
    // For every note of core/tests/fixtures/walk and the example vault,
    // extract_labels(note) equals the fold's tags over the note's body.
}
```

Write the corpus test as real code with the `corpus()` reader of `core/tests/extraction_snapshot.rs` copied or shared.

- [ ] Step 2: Run `cargo test -p kimun_core tag_placement`. Expected: compile errors, because `TagPlacement` does not exist.
- [ ] Step 3: Write the fold. Then switch `walk` onto it. Feed the fold in the walk's first pass over the events, the pass that drives `TextBlocks` today. Take `candidates`, `wikis` and `found` from the result. The post-loop `tags.retain(.. found_ranges ..)` goes away, because rule 4 covers it. Sort the walk's tags by range at the end, because the footnote definition tags come last.
- [ ] Step 4: Run `cargo test -p kimun_core`. Expected: pass, with no change to `extraction_snapshot`. Any snapshot change here is a bug, because the walk was already the reference after Task 3.
- [ ] Step 5: Run the core performance gate. Expected: `bench_label_matches` and `bench_extract_labels` within 5% of `main`.
- [ ] Step 6: Commit point. Stop and hand off to the reviewer.

### Task 5: The editor parse moves onto the fold

Files:
- Modify: `tui/src/logic/editor/markdown/parsed_buffer.rs` (`parse_lines_resolving`, the per-line label pass at lines 664-698, the code-block tracking used only by that pass)
- Modify: `tui/src/logic/editor/note_parse.rs`, function `update`. It locates the frontmatter first and passes its end to the parse. A moved block takes the full-parse path.
- Modify, only to follow a signature change: `tui/src/logic/editor/jobs.rs:99`, `tui/src/logic/editor/display/oracle.rs` and the other `ParsedBuffer::parse` callers.
- Modify: `tui/src/logic/editor/markdown/tag_placement_parity.rs` (remove the editor test's `ignore`)

Interfaces:
- Consumes from Task 4: `TagPlacement::new`, `step`, `reference_definition`, `finish`, `PlacedTags::tags`.
- Produces:
  - `ParsedBuffer::parse_with_body(text: &Text, body_row: usize) -> ParsedBuffer`. `body_row` is the first row after the frontmatter block, 0 without one. No Label element lies on a row before it.
  - `ParsedBuffer::parse(text)` keeps its signature. It finds `body_row` with `FrontmatterRows::locate(text)` and calls `parse_with_body`. The oracle, the background job and the tests keep using it.
  - `ParsedBuffer::parse_range_resolving(text, range, known, body_row)` gains `body_row`. In the window, the fold's `body_start` is one of three values:
    - If `body_row >= range.end`: the joined length.
    - If `range.start < body_row < range.end`: the byte of row `body_row - range.start`.
    - If `body_row <= range.start`: 0.
  - `parse_lines` and `parse_lines_with` keep their signatures, with `body_row = 0`. Ask and the per-line spanner use them.

Behavior:
- In the event loop of `parse_lines_resolving`, the fold gets each event first. Feed `events.reference_definitions()` to it as well. After the loop, turn each tag of `finish()` into a Label element on its row, in char columns. Delete the per-line `label_matches` pass with its F2, F3 and F4 guards. If the label pass was the only reader of `code_block_byte_ranges` and `line_in_code_block`, delete them. `detect_footnotes` takes `line_in_code_block` today: keep what it needs.
- In `NoteParse::update`, call `FrontmatterRows::locate(text)` before the parse and pass `lines.end` as `body_row` to the full and the window parse. When the block moved (`block_moved`), drop the splice and take the full-parse path, because rows outside the window change between frontmatter and body. The large-note path keeps its placeholder and background job.

- [ ] Step 1: Write the failing tests in the `parsed_buffer.rs` tests:

```rust
#[test]
fn no_label_in_frontmatter_rows() {
    let text = Text::from("---\ntitle: #fm\n---\n#body");
    let labels = label_texts(&ParsedBuffer::parse(&text));
    assert_eq!(labels, ["#body"]);
}

#[test]
fn no_label_in_an_html_block_or_link_text_with_spaces() {
    assert!(label_texts(&parse("<div>\n#x\n</div>")).is_empty());
    assert!(label_texts(&parse("[#x](my note.md)")).is_empty());
}

#[test]
fn a_window_parse_gives_the_labels_of_a_full_parse() {
    // a note with frontmatter, an HTML block and tags; for each window
    // range on a reset boundary, the window's Label elements equal the
    // full parse's Label elements on the same rows.
}

#[test]
fn frontmatter_html_block_runs_into_the_body_in_the_editor() {
    // Review focus item 1: pin today's known limit.
    // "---\n<div>\n---\n#x\n" : the walk gives [], the editor gives the
    // same here only if pulldown ends the HTML block before `#x`.
    // Assert the editor's actual answer, and name the limit in a comment.
}
```

In the `note_parse` tests, add `typing_a_frontmatter_fence_reparses_the_rows_it_moves`. Start from `"title: #a\n---\n#b"` and insert `"---\n"` at row 0. After the update, the Label elements must equal those of `ParsedBuffer::parse` over the new text (`#b` only).

- [ ] Step 2: Run the performance baseline now, before any code change: `cargo bench -p kimun-notes --bench editor_parse -- --save-baseline before-placement`.
- [ ] Step 3: Run `cargo test -p kimun-notes --lib parsed_buffer note_parse`. Expected: the new tests fail.
- [ ] Step 4: Make the changes.
- [ ] Step 5: Remove the `ignore` of `the_editor_places_tags_by_the_reference`. Switch its editor answer to `ParsedBuffer::parse(&Text::from(text))`, so that the frontmatter case uses the frontmatter-aware entry.
- [ ] Step 6: Run `cargo test -p kimun-notes --lib`, `cargo test -p kimun-gui --bin kimun-gui`, and `KIMUN_FUZZ_SEEDS=500 cargo test -p kimun-notes --lib fuzz`. Run the soak and the oracle tests by the names that ADR 0079 and `tui/src/logic/editor/note_parse/soak.rs` give. Expected: all pass.
- [ ] Step 7: Run `cargo bench -p kimun-notes --bench editor_parse -- --baseline before-placement`. Expected: no keystroke or frame bench more than 5% slower. Put the table in your report.
- [ ] Step 8: Commit point. Stop and hand off to the reviewer.

### Task 6: `ExclusionZones`, the autocomplete vetoes and image embeds move onto the fold

Files:
- Modify: `core/src/note/content_extractor.rs` (`ExclusionZones::from_text`, `is_inside_exclusion_zone`, `is_inside_code_link_or_frontmatter`)
- Modify: `tui/src/logic/editor/markdown/tag_placement_parity.rs` (remove the zones test's `ignore`)
- Test: `core/src/note/content_extractor.rs` tests, `core/src/note/image_embed.rs` tests, `tui/src/logic/autocomplete/trigger.rs` and `engine.rs` tests

Interfaces:
- Consumes from Task 4: `TagPlacement`, `PlacedTags::zones`.
- Produces: no new API. `ExclusionZones::from_text(text)`, `contains` and `contains_code_link_or_frontmatter` keep their signatures. The autocomplete engine keeps its lazy per-revision cache unchanged. `all_image_embeds` keeps its call.

Behavior:
- `from_text(text)`: find the body start with `walk::body_start(text)`. Parse `text[body_start..]` once with the walk's `events` (`Options::empty()`) and its reference definitions. Feed the fold with `TagPlacement::new(body, 0)`. Shift the resulting zones by `body_start`, and set `frontmatter_end = body_start`.
- The free functions `is_inside_exclusion_zone` and `is_inside_code_link_or_frontmatter` stay thin wrappers over `from_text`.

Visible changes in this task, from the case table: no `#` popup in a reference link's text, in an autolink, in a footnote marker or in a link reference definition. The `[[` popup is vetoed in a link reference definition. A line inside a pulldown link no longer counts as an image embed line. Name each one in the report.

- [ ] Step 1: Write the failing tests:

```rust
// content_extractor.rs tests
#[test]
fn zones_cover_what_the_walk_drops() {
    let at = |text: &str, needle: &str| text.find(needle).unwrap() + 1;
    let z = |t: &str| ExclusionZones::from_text(t);
    let t = "[#r][r]\n\n[r]: http://x\n";
    assert!(z(t).contains(at(t, "#r")));
    let t = "<https://x.com/#a>";
    assert!(z(t).contains(at(t, "#a")));
    let t = "see [^#fn] x";
    assert!(z(t).contains(at(t, "#fn")));
    assert!(!z(t).contains_code_link_or_frontmatter(at(t, "#fn")));
    let t = "[r]: #anchor\n";
    assert!(z(t).contains_code_link_or_frontmatter(at(t, "#anchor")));
}
```

In `trigger.rs` tests, add `no_hashtag_popup_where_the_walk_drops_tags`: for `"[#re"` followed by `"][r]\n\n[r]: http://x"` with the cursor after `#re`, `detect_trigger` gives `None`. Do the same for the autolink `"<https://x.com/#au>"` with the cursor after `#au`.

In `image_embed.rs` tests, add `an_embed_line_in_an_html_block_is_no_embed` for `"<div>\n![x](a.png)\n</div>"`, and keep every existing embed test green.

- [ ] Step 2: Run `cargo test -p kimun_core content_extractor image_embed` and `cargo test -p kimun-notes --lib autocomplete`. Expected: the new tests fail.
- [ ] Step 3: Rewrite `from_text`.
- [ ] Step 4: Remove the `ignore` of `the_zones_place_tags_by_the_reference`. Run `cargo test -p kimun_core`, `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui --bin kimun-gui`. Expected: pass.
- [ ] Step 5: Commit point. Stop and hand off to the reviewer.

### Task 7: Remove the dead paths

Files:
- Modify: `core/src/note/content_extractor.rs`. Delete `code_char_ranges`, `md_link_char_ranges` and `md_wikilink_char_ranges`. If nothing else reads `frontmatter_end_byte`, delete it too. Update the doc comments that name them.
- Modify: `core/src/note/walk.rs` (delete what the fold replaced: the old candidate list, the found-range retain, any unused part of `LinkRecorder`'s link check in `prose_text`)
- Modify: `tui/src/logic/autocomplete/trigger.rs` (the comments that say the zones mirror the indexer by hand)
- Modify: `docs/content/using-kimun/search.md` (section Tags)

Keep `MD_LINK_RX` and `WIKILINK_RX`: `md_link_matches` and `wikilink_matches` use them, and those are the shared scanners. Only their use in the zones path goes.

- [ ] Step 1: Delete the dead code. Run `cargo build --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`. Expected: no dead-code warning and no error.
- [ ] Step 2: Add one sentence to the Tags section of `search.md`: "A `#name` in code, HTML, link text or a wikilink is not a tag, and neither is one written after a backslash (`\#name`)."
- [ ] Step 3: Run the full CI gate set from `.github/workflows/check.yml`: fmt, clippy on all three crates, the core, TUI and GUI tests, the design-records and agent-guidance scripts, the host-fs check and the docs build. Expected: green. Every test in `tag_placement_parity.rs` runs without `ignore` and passes.
- [ ] Step 4: Run both performance gates again (core against `main`, editor against `before-placement`), plus the fuzz at `KIMUN_FUZZ_SEEDS=500` and the soak. Expected: within 5%, and green.
- [ ] Step 5: Commit point. Hand off to the reviewer. The reviewer hands the final result to the leader. The final report lists every visible change by path, from the case table comments and from Task 6. It also gives this release note text. The owner adds it to the tag section of `release-notes/0.26.2.md` on PR #339:

```markdown
The editor, the search index and the tag suggestions now agree on where a tag counts. A `#name` in code, HTML, link text, a wikilink or frontmatter is not a tag, and neither is `\#name`. A tag in a footnote, such as `[^1]: #idea`, now counts.
```

## Amendment, 2026-12-11: every placement rule applies in a footnote body

Task 4 first said that only rule 1 and the word-boundary rule apply to a match in a footnote definition body. That is too narrow. In Task 3 the reviewer found that such a body gave tags in code, links, autolinks and wikilinks. The developer fixed the walk: it now walks each footnote body as a small note of its own (`events_and_footnote_bodies` and the footnote loop in `walk`, `core/src/note/walk.rs`).

The change to Task 4:

- When `TagPlacement::reference_definition` gets a label that starts with `^`, the fold places the tags of the body by every rule of Task 4. It parses only the body bytes with the walk's `events` (`Options::empty()`). It feeds them to a nested `TagPlacement`. Then it shifts the nested tags and zones by the body's start. This parse covers footnote bodies only, so it adds no full pass per keystroke.
- The nested zones join the fold's `ExclusionZones`. So in a footnote body, the `#` popup follows the same rules as in the note.
- The walk's own footnote loop goes away in Task 4, because the fold takes it over. The tags must stay the same, at the same bytes.
- The case table holds six footnote body rows that pin this: `` [^1]: `#code` ``, `[^1]: <https://x.com/#auto>`, `[^1]: [#lt](a.md)`, `[^1]: [[#wk]]`, `[^1]: ![#img](p.png)` and `[^1]: http://x "about #t"`. The test `the_fold_places_tags_by_the_reference_under_both_option_sets` covers them under both option sets, because the nested parse always uses the walk's options.
- Keep `a_footnote_body_follows_the_placement_rules_at_the_right_bytes` in `walk.rs` green. It checks the byte ranges.

ADR 0082 lists two known limits of footnote bodies: a repeated footnote label, and a body with more than one paragraph. Task 4 keeps both as they are.
