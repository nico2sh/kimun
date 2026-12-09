//! A seeded fuzz over a mixed note: every step edits, moves, scrolls or
//! resizes, then checks the whole view with the fresh-view oracle.
//!
//! Each failure it finds becomes a named regression test in `regressions`.
//!
//! Env vars: `KIMUN_FUZZ_SEEDS=N` runs seeds `1..=N` (default 12).
//! `KIMUN_FUZZ_SEED=S` runs seed `S` alone, for a repro.
//! `KIMUN_FUZZ_ALL=1` also runs the seeds in [`KNOWN_SHARED_FAILURES`].

use super::oracle::assert_fresh_view;
use super::*;
use crate::logic::editor::snapshot::EditorSnapshot;
use crate::ropetext::Text;

/// Seeds that hit a known failure, each with the name of its ignored
/// regression test: a documented limit, or a failure that waits for a
/// shared fix such as the row-look store. Every run skips them unless
/// `KIMUN_FUZZ_ALL=1` is set.
const KNOWN_SHARED_FAILURES: &[(u64, &str)] = &[
    (40, REPEATED_LABEL),
    (106, REPEATED_LABEL),
    (113, REPEATED_LABEL),
    (146, REPEATED_LABEL),
    (284, REPEATED_LABEL),
    (312, REPEATED_LABEL),
    (327, REPEATED_LABEL),
    (332, REPEATED_LABEL),
    (377, REPEATED_LABEL),
    (412, REPEATED_LABEL),
    (414, EMPTY_LIST_ITEM),
    (428, REPEATED_LABEL),
];

const REPEATED_LABEL: &str = "a_repeated_footnote_label_parses_as_a_full_parse_does";
const EMPTY_LIST_ITEM: &str = "an_empty_list_item_left_by_a_delete_sets_the_lazy_depth_below";

/// The default seed count. A debug run of all of them takes about 2 s.
const DEFAULT_SEEDS: u64 = 12;

const STEPS: usize = 50;

/// The start note: frontmatter, a heading, a paragraph, a quote with a lazy
/// line, a list item that holds a quote, a fence, a footnote marker, an
/// image row, two tables and the footnote definition.
pub(super) fn mixed_start() -> Vec<String> {
    let blocks: &[&[&str]] = &[
        &["---", "title: mixed", "tags: [a, b]", "---"],
        &["# A heading"],
        &["A paragraph of plain words that runs on for about seventy chars."],
        &["> quoted line one", "> quoted line two", "lazy third line"],
        &["- a list item", "  > a quote inside it"],
        &["```", "fn main() {}", "```"],
        &["A marker [^1] in a paragraph."],
        &["![a](x.png)"],
        &["| Name | Role |", "|---|:---:|", "| Ana | ed |"],
        &["| a | bb | ccc |", "|---|---|---|", "| dddd | e | f |"],
        &["[^1]: the note"],
    ];
    let mut lines = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            lines.push(String::new());
        }
        lines.extend(block.iter().map(|s| s.to_string()));
    }
    lines
}

/// Blocks that op 6 pastes.
const PASTES: &[&[&str]] = &[
    &["```", "code"],
    &["> q", "lazy"],
    &["| a | b |", "|---|---|"],
    &["[^1]: def"],
    &["---"],
    &["![b](y.png)"],
];

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

/// The seeds this run checks: one seed from `KIMUN_FUZZ_SEED`, or
/// `1..=KIMUN_FUZZ_SEEDS` (default [`DEFAULT_SEEDS`]), less the seeds in
/// [`KNOWN_SHARED_FAILURES`] unless `KIMUN_FUZZ_ALL=1`. Each skipped seed
/// prints one line that names its test.
fn seeds() -> Vec<u64> {
    let all = std::env::var("KIMUN_FUZZ_ALL").is_ok_and(|v| v == "1");
    let wanted: Vec<u64> = match env_u64("KIMUN_FUZZ_SEED") {
        Some(seed) => vec![seed],
        None => (1..=env_u64("KIMUN_FUZZ_SEEDS").unwrap_or(DEFAULT_SEEDS)).collect(),
    };
    wanted
        .into_iter()
        .filter(|seed| {
            let known = KNOWN_SHARED_FAILURES.iter().find(|(s, _)| s == seed);
            match known {
                Some((_, test)) if !all => {
                    eprintln!("fuzz: seed {seed} skipped, waits for {test}");
                    false
                }
                _ => true,
            }
        })
        .collect()
}

/// The image rows of `lines`: each row whose trimmed text starts with `![`,
/// 3 lines tall, as a frontend hands them over after each update.
fn image_lines(lines: &[String]) -> Vec<ImageLine> {
    lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.trim_start().starts_with("!["))
        .map(|(row, _)| ImageLine { row, rows: 3 })
        .collect()
}

/// Draw one frame. The editor keeps one `Text` per revision and clones it
/// for every frame of that revision. A replace preview (and the nvim
/// backend) builds a new `Text` on every frame instead: a new identity with
/// the same content and the same revision. `new_text` draws that way.
fn draw(
    v: &mut EditorDisplay,
    text: &Text,
    cursor: (usize, usize),
    width: u16,
    revision: u64,
    new_text: bool,
) {
    let rev = NonZeroU64::new(revision).unwrap();
    let text = if new_text {
        Text::from(text.to_string().as_str())
    } else {
        text.clone()
    };
    v.update_sized(&EditorSnapshot::of_buffer(text, cursor, rev), width, 24);
    v.set_overlays(Vec::new());
}

fn byte_at(line: &str, col: usize) -> usize {
    line.char_indices().nth(col).map_or(line.len(), |(b, _)| b)
}

/// Run one seed for [`STEPS`] steps, with the oracle after each.
fn run_seed(seed: u64) {
    let chars: Vec<char> = "ab >`[]^!|-:*x".chars().collect();
    let widths = [10u16, 14, 20, 40, 60];
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut pick = |n: usize| -> usize {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((state >> 33) as usize) % n.max(1)
    };
    let mut lines = mixed_start();
    let mut width = 20u16;
    let mut revision = 1;
    let mut cursor = (lines.len() - 1, 0);
    let mut pinned = false;
    let mut held = false;
    let mut v = EditorDisplay::new();
    if seed.is_multiple_of(4) {
        v.set_reveal_caret_row(false);
    }
    // One seed in four draws as a replace preview does: a new `Text` on
    // every frame.
    let new_text = seed % 4 == 2;
    let mut text = Text::from(lines.join("\n").as_str());
    draw(&mut v, &text, cursor, width, revision, new_text);
    v.set_image_lines(&image_lines(&lines));
    for step in 0..STEPS {
        let op = pick(13);
        let row = pick(lines.len());
        let mut edited = true;
        match op {
            0 => {
                let col = pick(lines[row].chars().count() + 1);
                let at = byte_at(&lines[row], col);
                lines[row].insert(at, chars[pick(chars.len())]);
                v.note_damage(row..row + 1, 0);
                cursor = (row, col + 1);
            }
            1 if !lines[row].is_empty() => {
                let col = pick(lines[row].chars().count());
                let at = byte_at(&lines[row], col);
                lines[row].remove(at);
                v.note_damage(row..row + 1, 0);
                cursor = (row, col);
            }
            2 => {
                let at = pick(lines.len() + 1);
                lines.insert(at, String::new());
                v.note_damage(at.saturating_sub(1)..at + 1, 1);
                cursor = (at, 0);
            }
            3 if lines.len() > 2 => {
                lines.remove(row);
                let end = (row + 1).min(lines.len());
                v.note_damage(row.saturating_sub(1)..end, -1);
                cursor = (row.min(lines.len() - 1), 0);
            }
            4 => {
                // Enter: the row splits in two.
                let col = pick(lines[row].chars().count() + 1);
                let at = byte_at(&lines[row], col);
                let tail = lines[row].split_off(at);
                lines.insert(row + 1, tail);
                v.note_damage(row..row + 2, 1);
                cursor = (row + 1, 0);
            }
            5 if row > 0 => {
                // Backspace at column 0: the row joins the row above.
                let joined = lines.remove(row);
                let col = lines[row - 1].chars().count();
                lines[row - 1].push_str(&joined);
                v.note_damage(row - 1..row, -1);
                cursor = (row - 1, col);
            }
            6 => {
                let block = PASTES[pick(PASTES.len())];
                let at = pick(lines.len() + 1);
                for (i, text) in block.iter().enumerate() {
                    lines.insert(at + i, text.to_string());
                }
                v.note_damage(at..at + block.len(), block.len() as isize);
                cursor = (at + block.len() - 1, 0);
            }
            7 => {
                // Replace all: no damage report, a bulk edit.
                let mut changed = 0;
                for line in lines.iter_mut() {
                    if changed < 3 && line.contains('a') {
                        *line = line.replace('a', "b");
                        changed += 1;
                    }
                }
                v.note_bulk_edit();
            }
            8 => {
                let screen = pick(24);
                let delta = if pick(2) == 0 { 4 } else { -4 };
                v.scroll_table_at(screen, 0, delta);
                assert_fresh_view(&v, &format!("seed {seed} step {step} scroll"));
                continue;
            }
            9 => {
                width = widths[pick(widths.len())];
                edited = false;
            }
            10 => {
                pinned = !pinned;
                v.pin_frontmatter(pinned);
                edited = false;
            }
            11 => {
                held = !held;
                v.hold_table_reveal(held);
                edited = false;
            }
            _ => {
                cursor = (row, 0);
                edited = false;
            }
        }
        // Half the edits also put the cursor in a table, as an undo or a
        // replace does.
        if edited && pick(2) == 0 {
            let rows: Vec<usize> = (0..lines.len())
                .filter(|&r| lines[r].starts_with('|'))
                .collect();
            if !rows.is_empty() {
                cursor = (rows[pick(rows.len())], 0);
            }
        }
        if edited {
            revision += 1;
            text = Text::from(lines.join("\n").as_str());
        }
        cursor.0 = cursor.0.min(lines.len() - 1);
        cursor.1 = cursor.1.min(lines[cursor.0].chars().count());
        draw(&mut v, &text, cursor, width, revision, new_text);
        v.set_image_lines(&image_lines(&lines));
        let context = format!("seed {seed} step {step} op {op}");
        if let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            assert_fresh_view(&v, &context)
        })) {
            eprintln!("fuzz: failed at {context}");
            std::panic::resume_unwind(panic);
        }
    }
}

#[test]
fn random_edits_on_a_mixed_note_match_a_fresh_view() {
    for seed in seeds() {
        // Some checks panic without the seed in their message, such as the
        // per-row parse compare: name it before the panic goes on.
        if let Err(panic) = std::panic::catch_unwind(|| run_seed(seed)) {
            eprintln!("fuzz: seed {seed} failed; rerun it with KIMUN_FUZZ_SEED={seed}");
            std::panic::resume_unwind(panic);
        }
    }
}

/// The minimal cases the fuzz found, one test each.
mod regressions {
    use super::super::oracle::assert_fresh_view;
    use super::super::tests::{rows, update_view};
    use super::*;

    /// Lay out `before`, apply one edit to `after` with its damage report,
    /// and check the view with the oracle.
    fn after_one_edit(
        before: &[&str],
        after: &[&str],
        damage: std::ops::Range<usize>,
        delta: isize,
        cursor: (usize, usize),
    ) {
        let mut v = EditorDisplay::new();
        let start = (before.len() - 1, 0);
        update_view(&mut v, &rows(before), start, (20, 24), 1, None);
        v.note_damage(damage, delta);
        update_view(&mut v, &rows(after), cursor, (20, 24), 2, None);
        assert_fresh_view(&v, "one edit");
    }

    /// Fuzz seeds 40, 106, 113, 146, 327 and others of 500: a replace
    /// or an edit near a footnote definition whose label another
    /// definition also uses. The splice parses it without the other one.
    #[test]
    #[ignore = "known, documented incremental-parse limit: a repeated footnote label"]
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
        let mut v = EditorDisplay::new();
        update_view(&mut v, &before, (5, 0), (20, 24), 1, None);
        v.note_bulk_edit();
        update_view(&mut v, &after, (4, 0), (20, 24), 2, None);
        assert_fresh_view(&v, "repeated label");
    }

    /// Fuzz seed 414 of 500: deleting a dash of `--` leaves an empty list
    /// item above a blank row, and the splice keeps the old lazy depth of
    /// that blank row.
    #[test]
    #[ignore = "known, documented incremental-parse limit: lazy depth below a new empty list item"]
    fn an_empty_list_item_left_by_a_delete_sets_the_lazy_depth_below() {
        after_one_edit(
            &["--", "", "[^1]: th:e note"],
            &["-", "", "[^1]: th:e note"],
            0..1,
            0,
            (0, 1),
        );
    }

    #[test]
    fn joining_the_closing_fence_of_the_frontmatter_shows_its_rows_again() {
        after_one_edit(
            &["---", "title: x", "tags: y", "---", "", "after"],
            &["---", "title: x", "tags: y---", "", "after"],
            2..3,
            -1,
            // Off the block, so the block is folded before the edit.
            (4, 0),
        );
    }

    /// Typing in a folded front matter block opens it: the typed row and
    /// the rows it showed again lay out with the new text.
    #[test]
    fn typing_in_a_folded_frontmatter_block_shows_its_rows_with_the_new_text() {
        let before = rows(&["---", "title: a", "tags: b", "---", "", "body"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &before, (5, 0), (20, 24), 1, None);
        assert!(
            v.looks.hidden().is_some(),
            "precondition: the block is folded"
        );
        let mut after = before.clone();
        after[1] = "title: ab".into();
        v.note_damage(1..2, 0);
        update_view(&mut v, &after, (1, 9), (20, 24), 2, None);
        assert_fresh_view(&v, "typing in the block");
    }

    /// A row deleted right under a front matter block that opens in the
    /// same frame: the closing fence shows again with the other rows.
    #[test]
    fn deleting_a_row_under_an_opening_frontmatter_block_shows_its_closing_fence() {
        let before = rows(&["---", "a: 1", "b: 2", "---", "", "# head", "body"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &before, (6, 0), (20, 24), 1, None);
        assert!(
            v.looks.hidden().is_some(),
            "precondition: the block is folded"
        );
        v.pin_frontmatter(true);
        let mut after = before.clone();
        after.remove(5);
        v.note_damage(4..6, -1);
        update_view(&mut v, &after, (5, 0), (20, 24), 2, None);
        assert_fresh_view(&v, "delete under an opening block");
    }

    /// A replace preview builds a new `Text` on every frame, with the same
    /// content and the same content revision while the preview stands.
    fn preview_frame(v: &mut EditorDisplay, lines: &[&str], cursor: (usize, usize)) {
        let text = Text::from(lines.join("\n").as_str());
        v.update_sized(
            &EditorSnapshot::of_buffer(text, cursor, NonZeroU64::new(1).unwrap()),
            40,
            24,
        );
    }

    const NOTE: [&str; 6] = ["---", "title: a", "tags: b", "---", "body text", "more"];

    #[test]
    fn pinning_the_frontmatter_under_a_replace_preview_shows_its_rows() {
        let mut v = EditorDisplay::new();
        preview_frame(&mut v, &NOTE, (5, 0));
        v.pin_frontmatter(true);
        preview_frame(&mut v, &NOTE, (5, 0));
        assert_fresh_view(&v, "pin under a preview");
    }

    #[test]
    fn unpinning_the_frontmatter_under_a_replace_preview_folds_it_again() {
        let mut v = EditorDisplay::new();
        v.pin_frontmatter(true);
        preview_frame(&mut v, &NOTE, (5, 0));
        preview_frame(&mut v, &NOTE, (5, 0));
        v.pin_frontmatter(false);
        preview_frame(&mut v, &NOTE, (5, 0));
        assert_fresh_view(&v, "unpin under a preview");
    }

    #[test]
    fn a_find_match_in_a_folded_frontmatter_under_a_replace_preview_shows_its_row() {
        let mut v = EditorDisplay::new();
        preview_frame(&mut v, &NOTE, (5, 0));
        v.set_frontmatter_find_row(Some(1));
        preview_frame(&mut v, &NOTE, (5, 0));
        assert_fresh_view(&v, "find row under a preview");
    }

    /// A large note with a quote and its lazy line on every tenth row.
    fn quoted_note(count: usize) -> Vec<String> {
        (0..count)
            .map(|i| match i % 10 {
                4 => format!("> quote {i} with words enough to wrap in the pane"),
                5 => format!("lazy line {i} of the quote above it"),
                _ => format!("row {i}"),
            })
            .collect()
    }

    /// Both background jobs land before one pump, as `JobRunner::pump`
    /// installs them: the parse first, then the layout, then one update.
    fn land_both(v: &mut EditorDisplay, lines: &[String], cursor: (usize, usize), generation: u64) {
        let parse = v.take_pending_full_parse().expect("a parse job is due");
        let job = v.take_pending_full_layout().expect("a layout job is due");
        let layout = crate::ropetext::Layout::compute(
            &job.text,
            job.width,
            crate::ropetext::Metrics::default(),
            &job.looks.hints(),
        );
        v.install_full_parse(parse, ParsedBuffer::parse(&v.text_snapshot));
        v.install_full_layout(job.generation, layout);
        update_view(v, lines, cursor, (40, 24), generation, None);
    }

    /// Settle what the update after the landing started, and check the view.
    fn settled_and_fresh(
        v: &mut EditorDisplay,
        lines: &[String],
        cursor: (usize, usize),
        generation: u64,
        context: &str,
    ) {
        let text = Text::from(lines.join("\n").as_str());
        let snap = EditorSnapshot::of_buffer(text, cursor, NonZeroU64::new(generation).unwrap());
        super::super::oracle::settle(v, &snap, 40, 24);
        assert_fresh_view(v, context);
    }

    /// Opening a large note: both background jobs land in one pump, and
    /// the quote bars and the wrap of the real parse show.
    #[test]
    fn opening_a_large_note_shows_its_quotes_when_both_jobs_land_together() {
        let lines = quoted_note(1200);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (40, 24), 1, None);
        land_both(&mut v, &lines, (0, 0), 1);
        settled_and_fresh(&mut v, &lines, (0, 0), 1, "open, both jobs in one pump");
    }

    /// A bulk edit on a large note: both background jobs land in one pump,
    /// and the edited quotes show.
    #[test]
    fn a_bulk_edit_on_a_large_note_shows_its_quotes_when_both_jobs_land_together() {
        let before: Vec<String> = (0..1500).map(|i| format!("row {i}")).collect();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &before, (0, 0), (40, 24), 1, None);
        settled_and_fresh(&mut v, &before, (0, 0), 1, "precondition: settled");
        let after = quoted_note(1500);
        v.note_bulk_edit();
        update_view(&mut v, &after, (0, 0), (40, 24), 2, None);
        land_both(&mut v, &after, (0, 0), 2);
        settled_and_fresh(
            &mut v,
            &after,
            (0, 0),
            2,
            "bulk edit, both jobs in one pump",
        );
    }

    /// The footnote numbers change while a background layout runs: the
    /// markers show their new numbers once the layout lands.
    #[test]
    fn a_footnote_renumbering_while_a_layout_runs_shows_the_new_numbers() {
        let lines: Vec<String> = (0..1200)
            .map(|i| {
                if i % 10 == 5 {
                    format!("see [^c] on row {i}")
                } else {
                    format!("row {i}")
                }
            })
            .collect();
        let source = |n: usize| {
            let before: String = (1..n).map(|i| format!("[^o{i}] ")).collect();
            Some(std::sync::Arc::new(
                crate::logic::editor::footnote::note_footnotes(&format!(
                    "{before}see [^c]\n\n[^c]: d"
                )),
            ))
        };
        let mut v = EditorDisplay::new();
        v.set_footnote_source(source(1));
        update_view(&mut v, &lines, (0, 0), (40, 24), 1, None);
        settled_and_fresh(&mut v, &lines, (0, 0), 1, "precondition: settled");
        // A width change defers the layout of the large note.
        update_view(&mut v, &lines, (0, 0), (30, 24), 1, None);
        let job = v.take_pending_full_layout().expect("a width change defers");
        assert!(
            v.set_footnote_source(source(12)),
            "precondition: the numbers change"
        );
        let layout = crate::ropetext::Layout::compute(
            &job.text,
            job.width,
            crate::ropetext::Metrics::default(),
            &job.looks.hints(),
        );
        v.install_full_layout(job.generation, layout);
        update_view(&mut v, &lines, (0, 0), (30, 24), 1, None);
        let text = Text::from(lines.join("\n").as_str());
        let snap = EditorSnapshot::of_buffer(text, (0, 0), NonZeroU64::new(1).unwrap());
        super::super::oracle::settle(&mut v, &snap, 30, 24);
        assert_fresh_view(&v, "footnote renumbering, layout lands after it");
    }
}

/// The gaps of ADR 0078, found by reading the code before the row-look
/// store. The first two were real, and the store closed them: these tests
/// keep them closed. The third gap, a sideways table scroll, is not real: the
/// scroll changes the grid stamps but no mask, and a grid row is laid out
/// unwrapped whatever its offset.
#[cfg(test)]
mod row_look_gaps {
    use super::super::oracle::{assert_fresh_view, settle};
    use super::super::tests::update_view;
    use super::*;
    use crate::ropetext::{Layout, Metrics};

    /// Plain rows longer than the pane, and a link on every tenth row.
    fn large_note() -> Vec<String> {
        (0..LARGE_ROWS)
            .map(|i| {
                if i % 10 == 5 {
                    format!("row {i} has a [link](https://example.com/{i}) here")
                } else {
                    format!("row {i} with enough words to wrap in a narrow pane")
                }
            })
            .collect()
    }

    const LARGE_ROWS: usize = 1200;

    /// A large note, laid out and settled at width 40.
    fn settled(lines: &[String], cursor: (usize, usize)) -> EditorDisplay {
        let mut v = EditorDisplay::new();
        update_view(&mut v, lines, cursor, (40, 24), 1, None);
        let text = Text::from(lines.join("\n").as_str());
        let snap = EditorSnapshot::of_buffer(text, cursor, NonZeroU64::new(1).unwrap());
        settle(&mut v, &snap, 40, 24);
        v
    }

    /// After a resize of a large note, while the background layout runs, the
    /// row that the cursor moves to keeps its text. Before the store, the
    /// row was laid out again at the stub's width 0 and showed nothing.
    #[test]
    fn a_cursor_move_while_a_stub_is_pending_wraps_nothing_at_width_zero() {
        let lines = large_note();
        let mut v = settled(&lines, (0, 0));
        // A width change installs a stub and defers the layout.
        update_view(&mut v, &lines, (0, 0), (30, 24), 1, None);
        assert!(
            v.looks.pending().is_some(),
            "precondition: a stub is pending"
        );
        // The cursor lands on the link, so the row's look changes.
        update_view(&mut v, &lines, (5, 14), (30, 24), 1, None);
        // A stub lays out each row as one visual line that holds the
        // whole row. A wrap at the stub's width 0 leaves the row empty.
        let row5: Vec<_> = v
            .layout()
            .visual_lines()
            .iter()
            .filter(|l| l.logical_row == 5)
            .map(|l| l.chars.clone())
            .collect();
        assert_eq!(
            row5,
            vec![0..lines[5].chars().count()],
            "the cursor row shows its text"
        );
    }

    /// When the cursor moves onto a link while the background layout of a
    /// large note runs, the install lays out the link row again. Before the
    /// store, the landed layout kept the row's old wrap, and the caret's
    /// visual row was off, until the cursor left the row.
    #[test]
    fn an_install_lays_out_the_cursor_rows_that_changed_after_the_snapshot() {
        let lines = large_note();
        let mut v = settled(&lines, (0, 0));
        update_view(&mut v, &lines, (0, 0), (30, 24), 1, None);
        let job = v.take_pending_full_layout().expect("a width change defers");
        // The cursor moves onto a link row while the job runs: that row's
        // mask changes after the snapshot.
        update_view(&mut v, &lines, (5, 14), (30, 24), 1, None);
        assert_ne!(
            job.looks.hints()[5].visible,
            v.looks.masks()[5],
            "precondition: the link row's mask changed after the snapshot"
        );
        let hints = job.looks.hints();
        let layout = Layout::compute(&job.text, job.width, Metrics::default(), &hints);
        v.install_full_layout(job.generation, layout);
        update_view(&mut v, &lines, (5, 14), (30, 24), 1, None);
        assert_fresh_view(&v, "install after a cursor move");
    }
}
