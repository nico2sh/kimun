use super::*;
use crate::logic::editor::markdown::ElementKind;

#[test]
#[should_panic(expected = "splice on placeholder parse")]
fn splice_real_on_placeholder_is_rejected() {
    // The type makes the wrong-splice hazard unrepresentable on the
    // update path; this guards the `ParseState::splice_real` contract
    // directly so a future caller can't route a splice into a
    // placeholder without tripping the assert.
    let mut state = ParseState::Placeholder {
        buf: ParsedBuffer::placeholder_lines(&["x".to_string()]),
        generation: 1,
        spawned: false,
    };
    state.splice_real(0..1, ParsedBuffer::parse_lines(&["y".to_string()]));
}

fn text_of(lines: &[String]) -> Text {
    Text::from(lines.join("\n").as_str())
}

/// `count` paragraphs, each with a blank row after it.
fn paragraphs(count: usize) -> Vec<String> {
    (0..count)
        .flat_map(|i| [format!("paragraph {i}"), String::new()])
        .collect()
}

/// A note large enough for a placeholder parse.
fn large() -> Vec<String> {
    (0..LARGE_BUFFER_THRESHOLD + 5)
        .map(|i| format!("row {i}"))
        .collect()
}

/// Update `parse` with `lines` at `generation`, with the cursor on `row`,
/// clamped to the text as the display clamps it.
fn update(parse: &mut NoteParse, lines: &[String], row: usize, generation: u64) -> ParseChange {
    let row = row.min(lines.len().saturating_sub(1));
    parse.update(&text_of(lines), generation, row)
}

/// A parse updated once with `lines` at generation 1.
fn parsed(lines: &[String]) -> NoteParse {
    let mut parse = NoteParse::new();
    let _ = parse.update(&text_of(lines), 1, 0);
    parse
}

#[test]
fn the_first_update_answers_all() {
    let mut parse = NoteParse::new();
    let change = parse.update(&Text::from("one row"), 1, 0);
    assert_eq!(
        change,
        ParseChange::All {
            edit: None,
            line_delta: 0
        }
    );
    assert_eq!(parse.generation(), 1);
}

#[test]
fn the_same_generation_answers_nothing() {
    let lines = paragraphs(3);
    let mut parse = parsed(&lines);
    let before = parse.buf().kinds.clone();
    assert_eq!(parse.update(&text_of(&lines), 1, 0), ParseChange::Nothing);
    assert_eq!(parse.buf().kinds, before);
    assert_eq!(parse.buf().lines.len(), lines.len());
}

#[test]
fn a_keystroke_answers_the_rows_it_parsed_again() {
    let mut lines = paragraphs(15);
    let mut parse = parsed(&lines);
    parse.note_damage(10..11, 0);
    lines[10] = "paragraph 5x".into();
    let change = parse.update(&text_of(&lines), 2, 10);
    let ParseChange::Rows { parsed, edit } = change else {
        panic!("not a splice: {change:?}");
    };
    assert!(parsed.contains(&10), "{parsed:?}");
    assert_eq!(edit, Some(10..11));
    assert!(parse.last_was_incremental());
    parse.assert_matches_fresh("a keystroke");
}

#[test]
fn a_new_row_answers_all_with_the_edit_and_the_delta() {
    let mut lines = paragraphs(5);
    let mut parse = parsed(&lines);
    lines.insert(5, "a new row".into());
    parse.note_damage(4..6, 1);
    assert_eq!(
        parse.update(&text_of(&lines), 2, 5),
        ParseChange::All {
            edit: Some(4..6),
            line_delta: 1
        }
    );
    parse.assert_matches_fresh("a new row");
}

#[test]
fn a_report_past_the_end_is_not_the_edit() {
    let mut lines = vec!["a".to_string(), String::new(), "b".to_string()];
    let mut parse = parsed(&lines);
    parse.note_damage(0..99, 0);
    lines[2] = "bc".into();
    let change = parse.update(&text_of(&lines), 2, 2);
    assert_eq!(change.edit(), None, "{change:?}");
    parse.assert_matches_fresh("a report past the end");
}

#[test]
fn a_stale_install_returns_false_and_keeps_the_parse() {
    let mut lines = large();
    let text1 = text_of(&lines);
    let mut parse = NoteParse::new();
    let _ = parse.update(&text1, 1, 0);
    assert_eq!(parse.take_pending_full_parse(), Some(1));
    lines[3] = "# a heading".into();
    let text2 = text_of(&lines);
    let _ = parse.update(&text2, 2, 3);
    assert!(!parse.install_full_parse(1, ParsedBuffer::parse(&text1)));
    assert!(parse.is_placeholder());
    assert!(parse.install_full_parse(2, ParsedBuffer::parse(&text2)));
    assert!(!parse.is_placeholder());
    parse.assert_matches_fresh("the install of generation 2");
}

#[test]
fn a_swapped_snapshot_drops_the_reported_damage() {
    let mut lines = paragraphs(5);
    let mut parse = parsed(&lines);
    parse.note_damage(2..3, 0);
    parse.note_swapped_snapshot();
    assert_eq!(parse.pending_damage(), None);
    lines[6] = "paragraph 3, swapped".into();
    let change = parse.update(&text_of(&lines), 2, 0);
    let ParseChange::Rows { parsed, edit } = change else {
        panic!("not a splice: {change:?}");
    };
    assert!(parsed.contains(&6), "{parsed:?}");
    assert_eq!(edit, None);
    parse.assert_matches_fresh("a swapped snapshot");
}

#[test]
fn a_bulk_edit_on_a_placeholder_does_not_outlive_its_update() {
    let mut lines = large();
    let mut parse = NoteParse::new();
    let _ = parse.update(&text_of(&lines), 1, 0);
    assert!(parse.is_placeholder(), "precondition: a placeholder");
    parse.note_bulk_edit();
    lines[7] = "row 7, replaced".into();
    let text2 = text_of(&lines);
    let _ = parse.update(&text2, 2, 0);
    // The slow path that the flag selects finds the same rows as the hint
    // here, so the answer below cannot show a flag left set. Read it.
    assert!(
        !parse.bulk_edit_pending(),
        "the placeholder update consumes the flag"
    );
    assert!(parse.install_full_parse(2, ParsedBuffer::parse(&text2)));
    // The update after the install answers `All`, and clears its flag.
    let _ = parse.update(&text2, 2, 0);
    lines[500] = "row 500x".into();
    let change = parse.update(&text_of(&lines), 3, 500);
    let ParseChange::Rows { parsed, .. } = &change else {
        panic!("not a splice: {change:?}");
    };
    // The keystroke takes the cursor hint, with no reported damage, and
    // parses only a few rows around it.
    assert!(parsed.contains(&500) && parsed.len() < 10, "{parsed:?}");
    parse.assert_matches_fresh("a keystroke after the bulk edit");
}

fn rows(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| line.to_string()).collect()
}

const FRONT: [&str; 5] = ["---", "title: a", "tags: b", "---", "text"];

#[test]
fn a_fence_typed_in_a_spliced_edit_rebuilds_the_fence_ranges() {
    let mut lines = paragraphs(5);
    let mut parse = parsed(&lines);
    assert!(parse.fence_ranges().is_empty(), "precondition: no fence");
    parse.note_damage(4..5, 0);
    lines[4] = "```".into();
    let _ = parse.update(&text_of(&lines), 2, 4);
    let fresh = ParsedBuffer::parse(&text_of(&lines));
    assert_eq!(
        parse.fence_ranges(),
        crate::logic::editor::parse_incremental::fence_ranges_from_kinds(&fresh.kinds)
    );
    assert!(!parse.fence_ranges().is_empty());
}

#[test]
fn a_closed_front_matter_block_gives_its_rows_and_keys() {
    let parse = parsed(&rows(&FRONT));
    assert_eq!(
        parse.frontmatter(),
        Some(&FrontmatterRows {
            lines: 0..4,
            keys: vec!["title".to_string(), "tags".to_string()],
        })
    );
}

#[test]
fn a_front_matter_fence_broken_in_place_answers_all_with_the_edit() {
    let mut lines = rows(&FRONT);
    let mut parse = parsed(&lines);
    parse.note_damage(3..4, 0);
    lines[3] = "--x".into();
    assert_eq!(
        parse.update(&text_of(&lines), 2, 3),
        ParseChange::All {
            edit: Some(3..4),
            line_delta: 0
        }
    );
    assert_eq!(parse.frontmatter(), None);
}

#[test]
fn the_footnote_model_follows_each_update() {
    let mut lines = rows(&["a [^1] b", "", "[^1]: the note"]);
    let mut parse = parsed(&lines);
    parse.note_damage(0..1, 0);
    lines[0] = "a [^2] b".into();
    let _ = parse.update(&text_of(&lines), 2, 0);
    assert_eq!(parse.footnotes_revision(), Some(2));
    let fresh = parsed(&lines);
    assert_eq!(**parse.footnotes(), **fresh.footnotes());
    assert!(
        !parse.footnotes().is_defined("2"),
        "marker 2 has no definition"
    );
}

#[test]
fn a_placeholder_has_no_footnote_model() {
    let mut lines = large();
    lines[0] = "a [^x] marker".into();
    lines[2] = "[^x]: the note".into();
    let text = text_of(&lines);
    let mut parse = NoteParse::new();
    let _ = parse.update(&text, 1, 0);
    assert!(parse.is_placeholder(), "precondition: a placeholder");
    assert_eq!(parse.footnotes_revision(), None);
    assert!(parse.install_full_parse(1, ParsedBuffer::parse(&text)));
    assert_eq!(parse.footnotes_revision(), Some(1));
    assert!(parse.footnotes().is_defined("x"));
}

#[test]
fn a_front_matter_fence_typed_in_a_spliced_edit_answers_all_with_the_edit() {
    // `+++` is plain text to the markdown parser, but the block opens, and
    // rows far from the edit change their look and their Labels. So the
    // whole note is parsed again (adr/0082), and the answer keeps the edit.
    let mut lines = rows(&["+++", "title = 1", "+++x", "", "text"]);
    let mut parse = parsed(&lines);
    assert_eq!(parse.frontmatter(), None, "precondition: no closed block");
    parse.note_damage(2..3, 0);
    lines[2] = "+++".into();
    assert_eq!(
        parse.update(&text_of(&lines), 2, 2),
        ParseChange::All {
            edit: Some(2..3),
            line_delta: 0
        }
    );
    assert!(
        !parse.last_was_incremental(),
        "a moved block takes the full parse"
    );
    assert_eq!(parse.frontmatter().map(|b| b.lines.clone()), Some(0..3));
    parse.assert_matches_fresh("a toml fence typed in place");
}

#[test]
fn the_update_after_an_install_answers_all() {
    let lines = large();
    let text = text_of(&lines);
    let mut parse = NoteParse::new();
    let _ = parse.update(&text, 1, 0);
    assert!(parse.install_full_parse(1, ParsedBuffer::parse(&text)));
    assert_eq!(
        parse.update(&text, 1, 0),
        ParseChange::All {
            edit: None,
            line_delta: 0
        }
    );
    assert_eq!(parse.update(&text, 1, 0), ParseChange::Nothing);
}

#[test]
fn an_install_then_a_keystroke_answers_all_with_the_edit() {
    let mut lines = large();
    let text = text_of(&lines);
    let mut parse = NoteParse::new();
    let _ = parse.update(&text, 1, 0);
    assert!(parse.install_full_parse(1, ParsedBuffer::parse(&text)));
    parse.note_damage(500..501, 0);
    lines[500] = "row 500x".into();
    assert_eq!(
        parse.update(&text_of(&lines), 2, 500),
        ParseChange::All {
            edit: Some(500..501),
            line_delta: 0
        }
    );
    parse.assert_matches_fresh("a keystroke after an install");
}

// The parse-only tests that moved from the display (ADR 0079).

// Heuristic widener fires on an in-list content edit.
//
// Needs a buffer big enough that strict widener (which on a
// loose list with no interior reset boundaries expands to
// `[0, lines.len()]`) cap-trips, so the edit falls to
// widen_to_safe over the loose-list blanks. With
// MAX_INCREMENTAL_LINES=256 we use ~500 items.

fn make_loose_list(n_items: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(n_items * 2);
    for i in 0..n_items {
        out.push(format!("- item {i}"));
        if i + 1 < n_items {
            out.push(String::new());
        }
    }
    out
}

#[test]
fn reported_damage_agrees_with_the_diff_it_replaced() {
    // The engine tells the view which rows it changed, so the view no longer
    // compares the buffer against a copy of its previous self. The two must
    // reach the same answer, or "told" quietly means something else than
    // "found" and every parse after an edit is subtly wrong.
    // Blank lines between blocks, so widening stops at a paragraph boundary
    // rather than reaching the buffer's edges. Without them every damage range
    // widens to the whole buffer and this would pass whatever the report says,
    // proving nothing about it being read.
    let mut lines: Vec<String> = Vec::new();
    for block in 0..4 {
        lines.push(format!("block {block} first line"));
        lines.push(format!("block {block} second line"));
        lines.push(String::new());
    }
    let mut edited = lines.clone();
    edited[7].push_str(" more");

    let mut found = NoteParse::new();
    let _ = update(&mut found, &lines, 7, 1);
    let by_diff = found.try_incremental_parse(&text_of(&edited), 7, None, 0);

    let mut told = NoteParse::new();
    let _ = update(&mut told, &lines, 7, 1);
    let by_report = told.try_incremental_parse(&text_of(&edited), 7, Some(7..8), 0);

    assert!(by_diff.is_some(), "the diff finds this edit incrementally");
    let (diff_range, diff_slice, _) = by_diff.expect("checked");
    let (report_range, report_slice, _) = by_report.expect("the report must too");
    assert_eq!(diff_range, report_range, "widened ranges diverge");
    assert_eq!(diff_slice.kinds, report_slice.kinds, "parsed kinds diverge");
}

#[test]
fn a_report_past_the_end_of_the_buffer_falls_back_to_the_diff() {
    // A stale report — rows that no longer exist — must not be trusted. The
    // guard is what keeps a report from indexing outside the buffer.
    let lines = vec!["alpha".to_string(), "beta".to_string()];
    let mut edited = lines.clone();
    edited[1].push_str(" more");
    let mut v = NoteParse::new();
    let _ = update(&mut v, &lines, 1, 1);
    assert!(
        v.try_incremental_parse(&text_of(&edited), 1, Some(0..99), 0)
            .is_some(),
        "an out-of-range report falls back rather than panicking"
    );
}

#[test]
fn try_incremental_parse_falls_back_on_indented_code_flip() {
    // Regression: a Plain row flipping to IndentedCode (4 leading
    // spaces) can lazy-extend an indented-code block across the
    // following Plain rows in the full buffer. The widened slice
    // can't see that context. Guard must trip fallback.
    let mut v = NoteParse::new();
    let lines = vec!["alpha".to_string(), "beta".to_string(), "gamma".to_string()];
    let _ = update(&mut v, &lines, 0, 1);
    let new_lines = vec![
        "alpha".to_string(),
        "    beta".to_string(),
        "gamma".to_string(),
    ];
    // try_incremental_parse must return None (full-rebuild signal).
    assert!(
        v.try_incremental_parse(&text_of(&new_lines), 1, None, 0)
            .is_none(),
        "indented-code flip must force a full rebuild"
    );
}

/// V2 structural guard regression. Buffer `["    code", "",
/// "    more"]` has lazy_depth `[1, 1, 1]` (indented code
/// multi-chunk per CommonMark §4.4). An edit at row 1 (the blank
/// inside the block) must trigger fallback, even though the row
/// is itself Blank and would otherwise be a safe-looking
/// boundary candidate.
#[test]
fn try_incremental_parse_falls_back_when_damaged_row_is_inside_lazy_block() {
    let mut v = NoteParse::new();
    let lines = vec![
        "    code".to_string(),
        "".to_string(),
        "    more".to_string(),
    ];
    let _ = update(&mut v, &lines, 0, 1);
    assert_eq!(
        v.buf().lazy_depth,
        vec![1, 1, 1],
        "precondition: parsed_buffer.lazy_depth must mark all three rows as inside the block"
    );
    let new_lines = vec![
        "    code".to_string(),
        "x".to_string(),
        "    more".to_string(),
    ];
    assert!(
        v.try_incremental_parse(&text_of(&new_lines), 1, None, 0)
            .is_none(),
        "edit inside an open lazy-continuable block must force a full rebuild"
    );
}

#[test]
fn try_incremental_parse_falls_back_on_html_block_flip() {
    // Regression: a Plain row flipping to an HTML-block opener
    // (`<div>`) starts a block that lazy-extends through subsequent
    // Plain rows in the full buffer.
    let mut v = NoteParse::new();
    let lines = vec!["alpha".to_string(), "beta".to_string(), "gamma".to_string()];
    let _ = update(&mut v, &lines, 0, 1);
    let new_lines = vec![
        "alpha".to_string(),
        "<div>".to_string(),
        "gamma".to_string(),
    ];
    assert!(
        v.try_incremental_parse(&text_of(&new_lines), 1, None, 0)
            .is_none(),
        "HTML-block opener flip must force a full rebuild"
    );
}

#[test]
fn parsed_cache_populated_after_update() {
    let mut v = NoteParse::new();
    let lines = vec!["hello".to_string(), "**bold**".to_string()];
    let _ = update(&mut v, &lines, 0, 1);
    assert_eq!(v.buf().lines.len(), 2);
}

#[test]
fn typing_single_char_in_long_buffer_uses_incremental_path() {
    let mut v = NoteParse::new();
    let mut lines: Vec<String> = (0..1000).map(|i| format!("paragraph {i}")).collect();
    let _ = update(&mut v, &lines, 500, 1);
    // The 1000-line buffer takes the async-parse placeholder path on
    // first parse. Simulate the background task completing before the
    // edit so the next update splices against a real (non-placeholder)
    // buffer; the update deliberately refuses to incrementally splice the
    // all-`Plain` placeholder.
    let _ = v.install_full_parse(1, ParsedBuffer::parse_lines(&lines));

    // Single-char insert at row 500.
    lines[500].push('x');
    let _ = update(&mut v, &lines, 500, 2);

    // The spliced result must equal a fresh full parse.
    let fresh = ParsedBuffer::parse_lines(&lines);
    assert_eq!(v.buf().lines.len(), fresh.lines.len());
    assert_eq!(v.buf().kinds, fresh.kinds);
    // Regression: the heuristic widener splices a slice whose
    // local sentinel boundaries (slice rows 0 and len) are NOT
    // genuine reset boundaries of the merged buffer. splice must
    // not promote them — a 1000-line single-paragraph buffer has
    // reset boundaries only at [0, 1000].
    assert_eq!(
        v.buf().reset_boundaries,
        fresh.reset_boundaries,
        "heuristic splice must not introduce spurious reset boundaries"
    );
    // And the incremental path was actually taken.
    assert!(
        v.last_was_incremental(),
        "single-char paragraph edit should take incremental path"
    );
}

#[test]
fn edit_while_placeholder_active_refuses_incremental_and_rearms() {
    // Regression: a large-buffer edit installs an unstyled placeholder
    // (all-`Plain` kinds) pending a background full parse. If the next
    // edit lands before the parse completes, the update must NOT splice the
    // placeholder — its all-`Plain` kinds defeat the structural guards
    // and would lock in a wrong parse that install_full_parse then drops
    // as stale. The edit must re-install a placeholder + re-arm pending.
    let mut v = NoteParse::new();
    let mut lines: Vec<String> = (0..1000).map(|i| format!("paragraph {i}")).collect();
    let _ = update(&mut v, &lines, 0, 1);
    assert!(v.is_placeholder(), "first parse installs placeholder");
    assert_eq!(v.take_pending_full_parse(), Some(1));

    // Edit before the background parse resolves the placeholder.
    lines[0].push_str("```");
    let _ = update(&mut v, &lines, 0, 2);
    assert!(!v.last_was_incremental(), "must not splice the placeholder");
    assert!(v.is_placeholder(), "still placeholder pending parse");
    assert_eq!(
        v.take_pending_full_parse(),
        Some(2),
        "re-armed for new generation"
    );

    // Background parse for the latest generation completes.
    let _ = v.install_full_parse(2, ParsedBuffer::parse_lines(&lines));
    assert!(!v.is_placeholder(), "placeholder cleared on install");
    assert_eq!(v.buf().kinds, ParsedBuffer::parse_lines(&lines).kinds);
}

#[test]
fn fence_toggle_triggers_full_rebuild_fallback() {
    let mut v = NoteParse::new();
    // Use 700 lines so that an unclosed fence at row 350 widens to
    // end-of-buffer (~351 rows), exceeding the absolute cap (256).
    // Below the perf #9 LARGE_BUFFER_THRESHOLD (1000), so the
    // fallback runs synchronously and `parsed_buffer.kinds`
    // matches a fresh full parse immediately.
    let mut lines: Vec<String> = (0..700).map(|i| format!("paragraph {i}")).collect();
    let _ = update(&mut v, &lines, 350, 1);

    // Open a fence mid-buffer — structurally invasive, line count changes.
    lines.insert(350, "```".to_string());
    let _ = update(&mut v, &lines, 350, 2);

    let fresh = ParsedBuffer::parse_lines(&lines);
    assert_eq!(
        v.buf().kinds,
        fresh.kinds,
        "spliced kinds must equal fresh full parse"
    );
    // The unclosed fence at row 350 widens to end-of-buffer (~351 lines,
    // > 256 cap_abs), so the cap trips and the fallback fires.
    assert!(
        !v.last_was_incremental(),
        "fence toggle (unclosed fence, 700-line buffer) should fall back to full rebuild"
    );
    // Buffer < LARGE_BUFFER_THRESHOLD → sync fallback, no
    // pending-async signal.
    assert!(
        v.take_pending_full_parse().is_none(),
        "small-buffer fallback must NOT defer to async"
    );
}

#[test]
fn fence_toggle_on_large_buffer_defers_to_async_fallback() {
    // Regression for perf #9: above LARGE_BUFFER_THRESHOLD, the
    // fallback installs a placeholder ParsedBuffer + signals
    // pending instead of blocking the typing thread on
    // ParsedBuffer::parse. The owning component spawns the real
    // parse on tokio and calls install_full_parse when done.
    let mut v = NoteParse::new();
    let mut lines: Vec<String> = (0..1500).map(|i| format!("paragraph {i}")).collect();
    let _ = update(&mut v, &lines, 750, 1);

    // Force a fallback path on a large buffer.
    lines.insert(750, "```".to_string());
    let _ = update(&mut v, &lines, 750, 2);

    assert!(
        !v.last_was_incremental(),
        "fence toggle on 1500-line buffer should fall back"
    );
    let pending = v.take_pending_full_parse();
    assert!(
        pending.is_some(),
        "large-buffer fallback must signal pending async parse"
    );
    // Placeholder kinds: every row is Plain — no fence detection yet.
    assert!(
        v.buf().kinds.iter().all(|k| matches!(
            k,
            crate::logic::editor::parse_incremental::LineConstructKind::Plain
        )),
        "placeholder must classify every row as Plain"
    );
    assert_eq!(
        v.buf().lines.len(),
        lines.len(),
        "placeholder row count must match input"
    );

    // Caller (TextEditorComponent in production) spawns the real
    // parse and installs the result. Simulate that here.
    let real = ParsedBuffer::parse_lines(&lines);
    let generation = pending.unwrap();
    let _ = v.install_full_parse(generation, real);
    let fresh = ParsedBuffer::parse_lines(&lines);
    assert_eq!(
        v.buf().kinds,
        fresh.kinds,
        "post-install kinds must match fresh full parse"
    );
}

#[test]
fn incremental_edit_reuses_fence_ranges_without_rescanning() {
    // A fence block plus plain paragraphs elsewhere. An edit inside a
    // plain paragraph (not touching the fence) must take the
    // incremental path — at which point `fence_ranges` is skipped
    // rather than rescanned, per the structural guards that already
    // gate the splice. Verify it stays correct anyway.
    let mut v = NoteParse::new();
    let mut lines: Vec<String> = vec![
        "```".to_string(),
        "code line".to_string(),
        "```".to_string(),
    ];
    lines.extend((0..200).map(|i| format!("paragraph {i} with some text")));
    let _ = update(&mut v, &lines, 100, 1);

    lines[100].push('x');
    let _ = update(&mut v, &lines, 100, 2);
    assert!(v.last_was_incremental(), "expected incremental path");

    let fresh = ParsedBuffer::parse_lines(&lines);
    assert_eq!(
        v.fence_ranges(),
        crate::logic::editor::parse_incremental::fence_ranges_from_kinds(&fresh.kinds),
        "fence_ranges must stay correct after a skipped recompute"
    );
}

#[test]
fn try_incremental_parse_uses_heuristic_on_in_list_edit() {
    let mut v = NoteParse::new();
    let lines = make_loose_list(300);
    let mid_row = 200;
    let _ = update(&mut v, &lines, mid_row, 1);

    let mut edited = lines.clone();
    edited[mid_row].push('x');
    let _ = update(&mut v, &edited, mid_row, 2);

    assert!(
        v.last_was_incremental(),
        "edit inside large loose list must take incremental path \
         (lazy-guard relaxation + widen_to_safe over the loose-list blanks)"
    );
    assert_eq!(
        v.last_splice_path(),
        Some(crate::logic::editor::note_parse::SplicePath::Heuristic),
        "expected Heuristic path on large loose list edit, got {:?}",
        v.last_splice_path()
    );
}

// Lazy-guard relaxation must NOT skip when the edit is a
// list-marker flip. The marker-flip guard above the lazy guard
// should bail first, and even if it didn't, the lazy guard's
// kind_qualifies check should also bail since ListMarker is the
// OLD kind but the new line is a different marker (still a list
// marker, so the `looks_like_list_marker` flip check passes —
// both old and new look like list markers; the lazy guard would
// relax). However the kinds-comparison test ensures the edit
// becomes a divergent classification only via the verify path.
//
// Actually re-reading: marker-style flip "- a" → "* a" does NOT
// change `looks_like_list_marker` (both return true). The lazy
// guard relaxation lets it through. The widener attempts splice.
// If the slice's per-row kinds match the parent's, no divergence;
// splice succeeds. If marker-style switches the classification,
// verify catches it.
//
// The scenario "- a" → "* a" produces ListMarker in
// both. Slice parses "* a" alone as a list with `*` marker;
// kinds[0] = ListMarker. Parent had ListMarker too. No
// divergence. Splice succeeds via the heuristic widener.
//
// This test instead asserts the negative: a more-aggressive
// structural change (e.g. removing the marker entirely, turning
// a list row into a Plain row) must bail via the existing
// looks_like_list_marker flip guard (KindGuard bail).
#[test]
fn try_incremental_parse_lazy_guard_still_bails_on_marker_removal() {
    let mut v = NoteParse::new();
    let lines: Vec<String> = vec!["- a".into(), "".into(), "- b".into()];
    let _ = update(&mut v, &lines, 0, 1);

    let mut edited = lines.clone();
    edited[0] = "a".into(); // remove marker — `- a` → `a`
    let _ = update(&mut v, &edited, 0, 2);

    // The looks_like_list_marker flip guard above the lazy guard
    // must bail this case (KindGuard). The lazy-guard relaxation
    // never sees it.
    assert!(
        !v.last_was_incremental(),
        "list-marker removal must NOT take incremental path \
         — looks_like_list_marker flip guard bails first"
    );
}

#[test]
fn incremental_falls_back_when_fence_marker_modified() {
    // Regression: editing a row that is currently a FenceMarker can
    // change the fence's extent across the rest of the buffer.
    // Incremental parsing's window-bounded widening cannot capture
    // this, so we must fall back to a full parse.
    let mut v = NoteParse::new();
    let mut lines = vec!["```".to_string(), "".to_string(), "```".to_string()];
    // Fill out the buffer with blank lines so the cap doesn't trip first.
    for _ in 0..31 {
        lines.push(String::new());
    }
    let _ = update(&mut v, &lines, 2, 1);

    // Edit the closing fence marker — append a char so it's no longer a closer.
    let mut new_lines = lines.clone();
    new_lines[2].push('0');
    let _ = update(&mut v, &new_lines, 2, 2);

    assert!(
        !v.last_was_incremental(),
        "fence-marker edit must trigger full-rebuild fallback"
    );
    // And the resulting state must equal a fresh parse (which the
    // fallback path does anyway, but assert defensively).
    v.assert_matches_fresh("new_lines");
}

#[test]
fn incremental_paste_large_block_falls_back() {
    let mut v = NoteParse::new();
    let mut lines: Vec<String> = (0..50).map(|i| format!("line {i}")).collect();
    let _ = update(&mut v, &lines, 25, 1);

    // Insert 300 lines at row 25.
    let payload: Vec<String> = (0..300).map(|i| format!("pasted {i}")).collect();
    for (offset, p) in payload.into_iter().enumerate() {
        lines.insert(25 + offset, p);
    }
    let _ = update(&mut v, &lines, 25, 2);
    assert!(!v.last_was_incremental(), "300-line paste must fall back");
    v.assert_matches_fresh("lines");
}

// The known limits of the incremental parse (ADR 0079, decision 5). Each
// one ends with `assert_matches_fresh`. An ignored one fails until its
// limit is fixed. The repeated label and the far definition pass since
// the window parse knows the note's definitions.

#[test]
fn a_repeated_footnote_label_parses_as_a_full_parse_does() {
    let before = rows(&[
        "```",
        "```",
        "[^1]: def",
        "",
        "| Ana | ed |*",
        "[^1]: the note",
    ]);
    let after = rows(&[
        "```",
        "```",
        "[^1]: def",
        "",
        "| Anb | ed |*",
        "[^1]: the note",
    ]);
    let mut parse = NoteParse::new();
    let _ = update(&mut parse, &before, 5, 1);
    parse.note_bulk_edit();
    let _ = update(&mut parse, &after, 4, 2);
    parse.assert_matches_fresh("repeated label");
}

#[test]
#[ignore = "known parse limit: lazy depth below a new empty list item"]
fn an_empty_list_item_left_by_a_delete_sets_the_lazy_depth_below() {
    let mut parse = NoteParse::new();
    let _ = update(&mut parse, &rows(&["--", "", "[^1]: th:e note"]), 0, 1);
    parse.note_damage(0..1, 0);
    let _ = update(&mut parse, &rows(&["-", "", "[^1]: th:e note"]), 0, 2);
    parse.assert_matches_fresh("empty list item");
}

/// A definition decides how a reference far above it draws. A splice
/// parses the rows around the edit only, so before the fix `see [a]` kept
/// the look it had before its definition appeared. A new definition now
/// takes a full parse. Found by a scratch search on 2026-12-10.
#[test]
fn a_link_reference_definition_changes_a_far_row_as_a_full_parse_does() {
    let mut parse = NoteParse::new();
    let _ = update(&mut parse, &rows(&["see [a]", "", "x"]), 2, 1);
    parse.note_damage(2..3, 0);
    let _ = update(&mut parse, &rows(&["see [a]", "", "[a]: /y"]), 2, 2);
    assert!(
        !parse.last_was_incremental(),
        "a new definition parses in full"
    );
    parse.assert_matches_fresh("a link reference definition");
}

// References resolve against the definitions of the whole note (ADR 0079,
// amendment on link reference definitions). A range parse reads only its
// window, so before the fix a reference whose definition sits outside the
// window parsed as plain text.

/// A paragraph with a reference on row 0, 60 rows of other paragraphs,
/// then the definition on the last row.
fn reference_note() -> Vec<String> {
    let mut lines = rows(&["see [a] here", "more of the paragraph", ""]);
    lines.extend(paragraphs(30));
    lines.push("[a]: /y".into());
    lines
}

/// One keystroke at the end of `row` of `lines`, as the editor reports it.
fn type_on(lines: &[String], row: usize) -> NoteParse {
    let mut parse = parsed(lines);
    let mut edited = lines.to_vec();
    edited[row].push('x');
    parse.note_damage(row..row + 1, 0);
    let _ = update(&mut parse, &edited, row, 2);
    parse
}

/// Replace the last row of `lines`, as the editor reports it.
fn replace_last(lines: &[String], new: &str) -> NoteParse {
    let mut parse = parsed(lines);
    let mut edited = lines.to_vec();
    let last = edited.len() - 1;
    edited[last] = new.into();
    parse.note_damage(last..last + 1, 0);
    let _ = update(&mut parse, &edited, last, 2);
    parse
}

#[test]
fn typing_on_a_reference_row_resolves_it_against_a_far_definition() {
    let parse = type_on(&reference_note(), 0);
    assert!(parse.last_was_incremental(), "a keystroke splices");
    parse.assert_matches_fresh("typing on the reference row");
}

#[test]
fn typing_on_the_next_row_of_a_reference_paragraph_resolves_it_against_a_far_definition() {
    let parse = type_on(&reference_note(), 1);
    assert!(parse.last_was_incremental(), "a keystroke splices");
    parse.assert_matches_fresh("typing on the next row of the paragraph");
}

#[test]
fn a_definition_added_far_from_its_reference_parses_as_a_full_parse_does() {
    let mut lines = reference_note();
    *lines.last_mut().unwrap() = "plain".into();
    replace_last(&lines, "[a]: /y").assert_matches_fresh("an added definition");
}

#[test]
fn a_definition_removed_far_from_its_reference_parses_as_a_full_parse_does() {
    replace_last(&reference_note(), "plain").assert_matches_fresh("a removed definition");
}

#[test]
fn a_definition_renamed_far_from_its_reference_parses_as_a_full_parse_does() {
    replace_last(&reference_note(), "[b]: /y").assert_matches_fresh("a renamed definition");
}

/// The shape of the bench `reference_link_insert_5000_lines`, under the
/// placeholder threshold: references on every tenth row, and 400
/// definitions at the end. A keystroke on a reference row still splices.
#[test]
fn typing_among_many_reference_links_splices() {
    let mut lines: Vec<String> = (0..500)
        .map(|i| match (i % 2, i % 10) {
            (1, _) => String::new(),
            (_, 2) => format!("paragraph {i} cites [ref{}] in its text", i / 10),
            _ => format!("paragraph number {i}"),
        })
        .collect();
    lines.extend((0..400).map(|k| format!("[ref{k}]: https://example.com/{k}")));
    assert!(
        lines.len() < LARGE_BUFFER_THRESHOLD,
        "precondition: a real parse"
    );
    let parse = type_on(&lines, 252);
    assert!(parse.last_was_incremental(), "a keystroke splices");
    parse.assert_matches_fresh("typing among many references");
}

#[test]
fn typing_a_frontmatter_fence_reparses_the_rows_it_moves() {
    let labels = |parsed: &ParsedBuffer| -> Vec<Vec<(usize, usize)>> {
        parsed
            .lines
            .iter()
            .map(|l| {
                l.elements
                    .iter()
                    .filter(|e| e.kind == ElementKind::Label)
                    .map(|e| (e.start_char, e.end_char))
                    .collect()
            })
            .collect()
    };
    let before: Vec<String> = ["title: #a", "---", "#b"].map(String::from).to_vec();
    let after: Vec<String> = ["---", "title: #a", "---", "#b"].map(String::from).to_vec();
    let mut parse = NoteParse::new();
    update(&mut parse, &before, 0, 1);
    parse.note_damage(0..1, 1);
    update(&mut parse, &after, 0, 2);
    let want = ParsedBuffer::parse(&text_of(&after));
    assert_eq!(labels(parse.buf()), labels(&want));
    assert_eq!(labels(&want), [vec![], vec![], vec![], vec![(0, 2)]]);
}

#[test]
fn typing_inside_the_frontmatter_of_a_large_note_stays_incremental() {
    // The block keeps its rows, so the window parse takes the keystroke and
    // a large note keeps its styles (no placeholder). Enter or a join
    // changes the row count, which always takes the full parse.
    let mut lines: Vec<String> = ["---", "title: a #fm", "---", "#body"]
        .map(String::from)
        .to_vec();
    lines.extend(large());
    let text = text_of(&lines);
    let mut parse = NoteParse::new();
    let _ = parse.update(&text, 1, 0);
    assert!(parse.install_full_parse(1, ParsedBuffer::parse(&text)));
    let _ = parse.update(&text, 1, 0);
    lines[1] = "title: ab #fm".into();
    parse.note_damage(1..2, 0);
    let _ = parse.update(&text_of(&lines), 2, 1);
    assert!(
        parse.last_was_incremental(),
        "the window parse took the edit"
    );
    assert_eq!(parse.frontmatter().map(|b| b.lines.clone()), Some(0..3));
    parse.assert_matches_fresh("typing inside the frontmatter");
}
