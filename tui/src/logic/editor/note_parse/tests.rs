use super::*;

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
    assert!(parse.install_full_parse(2, ParsedBuffer::parse(&text2)));
    // The update after the install answers `All`, and clears its flag.
    let _ = parse.update(&text2, 2, 0);
    parse.note_damage(500..501, 0);
    lines[500] = "row 500x".into();
    let change = parse.update(&text_of(&lines), 3, 500);
    assert!(matches!(change, ParseChange::Rows { .. }), "{change:?}");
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
    // `+++` is plain text to the markdown parser, so the splice takes the
    // edit. The block opens all the same, and rows far from the edit
    // change their look.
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
    assert!(parse.last_was_incremental(), "the splice took the edit");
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
