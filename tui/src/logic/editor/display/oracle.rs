//! The fresh-view oracle: a display after any run of updates must equal a
//! fresh display of the same text.
//!
//! [`fresh_view_of`] builds that fresh display from the inputs of the view
//! under test: its text, cursor, width, revision and the state a fresh view
//! cannot rebuild (the frontmatter pin, the table offsets and hold, the image
//! lines, the overlays). [`assert_fresh_view`] then compares every field the
//! fresh view derives. Path diagnostics, pending flags and gate stamps are
//! left out: they record how the view got there, not what it shows.
//!
//! What the oracle cannot see. Three inputs are copied from the view under
//! test, so a bug in them passes. The held table reveal index is copied
//! with the hold, so a held reveal that points at the wrong table after an
//! edit goes unseen. The second update of the fresh view restamps the
//! tables through the same path as the view under test, so a bug in that
//! restamp is on both sides. The viewport is copied after the update, so a
//! wrong scroll position goes unseen. The frame then compares at the same
//! top.

use std::fmt::Debug;
use std::num::NonZeroU64;

use super::tests::frame_row_text;
use super::*;
use crate::logic::editor::markdown::FootnoteNumber;
use crate::logic::editor::markdown::table::TableGrid;
use crate::logic::editor::snapshot::EditorSnapshot;

/// Panic with `name`, the first row where `got` and `want` differ, and
/// `context`. Equal lengths with no differing row pass.
pub(super) fn first_diff<T: PartialEq + Debug>(name: &str, got: &[T], want: &[T], context: &str) {
    if let Some(row) = (0..got.len().min(want.len())).find(|&row| got[row] != want[row]) {
        panic!(
            "{name} differ at row {row}: got {:?}, fresh {:?} ({context})",
            got[row], want[row]
        );
    }
    if got.len() != want.len() {
        panic!(
            "{name} differ in length: got {}, fresh {} ({context})",
            got.len(),
            want.len()
        );
    }
}

/// Run and install the work that an update of 1000 rows or more defers
/// (`LARGE_BUFFER_THRESHOLD`): the background parse and the background
/// layout, each followed by the redraw the app makes. Then assert that no
/// deferred work is left. The same steps as `warmed_view` in the benches.
pub(super) fn settle(v: &mut EditorDisplay, snap: &EditorSnapshot, width: u16, height: u16) {
    for _ in 0..4 {
        if let Some(generation) = v.take_pending_full_parse() {
            v.install_full_parse(generation, ParsedBuffer::parse(&v.text_snapshot));
        } else if let Some(job) = v.take_pending_full_layout() {
            let hints = job.looks.hints();
            let layout = Layout::compute(&job.text, job.width, Metrics::default(), &hints);
            v.install_full_layout(job.generation, layout);
        } else {
            break;
        }
        v.update_sized(snap, width, height);
    }
    assert!(
        !v.parse.is_placeholder() && v.looks.pending().is_none(),
        "settle left deferred work"
    );
}

/// The fresh view of `v`: a new display updated once with the text, cursor,
/// size and revision of `v`, with the inputs a fresh view cannot rebuild
/// copied in.
pub(super) fn fresh_view_of(v: &EditorDisplay) -> EditorDisplay {
    let mut fresh = EditorDisplay::new();
    // Before the update: they change what the update derives.
    fresh.reveal_caret_row = v.reveal_caret_row;
    fresh.fm_reveal = v.fm_reveal.clone();
    fresh.footnote_source = v.footnote_source.clone();
    let revision = NonZeroU64::new(v.parse.generation().max(1)).unwrap();
    let snap = EditorSnapshot::of_buffer(v.text_snapshot.clone(), v.cursor_snapshot, revision);
    fresh.update_sized(&snap, v.last_layout_width, v.viewport.height() as u16);
    settle(
        &mut fresh,
        &snap,
        v.last_layout_width,
        v.viewport.height() as u16,
    );
    // After the update: the tables, then the image lines, then what the
    // frame reads.
    // A held reveal keeps the table it had when the hold began: history
    // that a fresh view cannot rebuild, so it is copied with the hold.
    let held = v.tables.held_for_testing();
    fresh.tables.hold(held);
    if held {
        fresh
            .tables
            .set_revealed_index_for_testing(v.tables.revealed_index_for_testing());
    }
    fresh
        .tables
        .set_offsets_for_testing(&v.tables.offsets_for_testing());
    // A second update of the same text restamps the rows through the real
    // path, which also rebuilds the masks and the wrap of each row whose
    // stamp changed. A bare `stamp` would leave them as the first update
    // drew them.
    fresh.update_sized(&snap, v.last_layout_width, v.viewport.height() as u16);
    settle(
        &mut fresh,
        &snap,
        v.last_layout_width,
        v.viewport.height() as u16,
    );
    // Only a view that a frontend handed image lines gets them: a view
    // that never had any keeps no reserves at all.
    if !v.looks.image_lines().is_empty() {
        let images: Vec<ImageLine> = v
            .looks
            .image_lines()
            .iter()
            .enumerate()
            .filter_map(|(row, rows)| rows.map(|rows| ImageLine { row, rows }))
            .collect();
        fresh.set_image_lines(&images);
    }
    fresh.viewport = v.viewport;
    fresh.overlays = v.overlays.clone();
    fresh.needles = v.needles.clone();
    fresh
}

/// The parse of `v` equals a bare parse of its text: the kinds, the lazy
/// depths, the reset boundaries, the row count and each row. No stamps,
/// because a bare parse has none.
pub(super) fn assert_parse_fresh(v: &EditorDisplay, context: &str) {
    let got = v.parse.buf();
    let want = ParsedBuffer::parse(&v.text_snapshot);
    first_diff("kinds", &got.kinds, &want.kinds, context);
    first_diff("lazy_depth", &got.lazy_depth, &want.lazy_depth, context);
    first_diff(
        "reset_boundaries",
        &got.reset_boundaries,
        &want.reset_boundaries,
        context,
    );
    assert_eq!(
        got.lines.len(),
        want.lines.len(),
        "row count differs ({context})"
    );
    #[cfg(debug_assertions)]
    for (row, (got, want)) in got.lines.iter().zip(&want.lines).enumerate() {
        got.debug_assert_eq_to(want, row);
    }
}

/// The layout of `v` equals a fresh layout of its own text and hints at its
/// last width.
pub(super) fn assert_layout_fresh(v: &EditorDisplay) {
    let hints = v.looks.hints();
    let fresh = Layout::compute(
        &v.text_snapshot,
        v.last_layout_width as usize,
        Metrics::default(),
        &hints,
    );
    first_diff(
        "layout of its own hints",
        v.layout().visual_lines(),
        fresh.visual_lines(),
        "",
    );
}

/// The frame of `v` equals the frame of `fresh`, row by row: the text
/// first, for a readable message, then the whole row with its roles and
/// overlays, then the cursor cell.
pub(super) fn assert_same_frame(v: &EditorDisplay, fresh: &EditorDisplay, context: &str) {
    // A read-only view draws unfocused in every frontend: it has no caret.
    let focused = v.reveal_caret_row;
    let got = v.frame(v.last_layout_width, focused);
    let want = fresh.frame(fresh.last_layout_width, focused);
    let text = |f: &EditorFrame| -> Vec<String> { f.rows.iter().map(frame_row_text).collect() };
    first_diff("frame text", &text(&got), &text(&want), context);
    first_diff("frame", &got.rows, &want.rows, context);
    assert_eq!(got.cursor, want.cursor, "frame cursor ({context})");
}

/// The whole oracle: `v` equals [`fresh_view_of`] it in every derived field,
/// its layout equals a fresh layout of its own hints, and both views draw
/// the same frame. Refuses a view that a pending parse or layout left
/// unsettled.
pub(super) fn assert_fresh_view(v: &EditorDisplay, context: &str) {
    assert!(
        !v.parse.is_placeholder() && v.looks.pending().is_none(),
        "oracle needs a settled view (unsettled): {context}"
    );
    let fresh = fresh_view_of(v);
    assert_parse_fresh(v, context);
    // The stamps, row by row over the note. A row past the end of the
    // store's table has none, as a row of it with empty stamps.
    let rows = v.text_snapshot.line_count();
    let stamps = |d: &EditorDisplay| -> Vec<Vec<FootnoteNumber>> {
        (0..rows)
            .map(|row| d.looks.stamps().row(row).footnotes().to_vec())
            .collect()
    };
    first_diff("footnote_numbers", &stamps(v), &stamps(&fresh), context);
    let grids = |d: &EditorDisplay| -> Vec<Option<TableGrid>> {
        (0..rows)
            .map(|row| d.looks.stamps().row(row).grid().cloned())
            .collect()
    };
    first_diff("table_grid", &grids(v), &grids(&fresh), context);
    // No stamp sits on a row past the end of the note.
    let past = |d: &EditorDisplay| {
        let stamps = d.looks.stamps();
        stamps
            .grid_rows()
            .chain(stamps.footnote_rows())
            .find(|&row| row >= rows)
    };
    assert_eq!(
        past(v),
        None,
        "a stamp past the end of the note ({context})"
    );
    first_diff(
        "fence_ranges",
        v.parse.fence_ranges(),
        fresh.parse.fence_ranges(),
        context,
    );
    assert_eq!(
        v.parse.frontmatter(),
        fresh.parse.frontmatter(),
        "frontmatter ({context})"
    );
    assert_eq!(
        v.frontmatter_box_width, fresh.frontmatter_box_width,
        "frontmatter_box_width ({context})"
    );
    assert_eq!(
        v.looks.hidden(),
        fresh.looks.hidden(),
        "fm_hidden ({context})"
    );
    first_diff(
        "code_box_width",
        &v.code_box_width,
        &fresh.code_box_width,
        context,
    );
    first_diff("insets", v.looks.insets(), fresh.looks.insets(), context);
    first_diff(
        "image_reserves",
        v.looks.reserves(),
        fresh.looks.reserves(),
        context,
    );
    first_diff(
        "image_lines",
        v.looks.image_lines(),
        fresh.looks.image_lines(),
        context,
    );
    assert_eq!(v.cursor_vrow, fresh.cursor_vrow, "cursor_vrow ({context})");
    first_diff("masks", v.looks.masks(), fresh.looks.masks(), context);
    assert_eq!(
        **v.parse.footnotes(),
        **fresh.parse.footnotes(),
        "footnotes ({context})"
    );
    assert_eq!(
        v.parse.footnotes_revision(),
        fresh.parse.footnotes_revision(),
        "footnotes_revision ({context})"
    );
    assert_eq!(v.tables, fresh.tables, "tables ({context})");
    assert_layout_fresh(v);
    first_diff(
        "layout",
        v.layout().visual_lines(),
        fresh.layout().visual_lines(),
        context,
    );
    assert_same_frame(v, &fresh, context);
}

#[cfg(test)]
mod tests {
    use super::super::tests::{rows, update_view};
    use super::*;

    /// Frontmatter, a quote with a lazy line, a fence, a footnote, an image
    /// row and a table.
    fn mixed_note() -> Vec<String> {
        rows(&[
            "---",
            "title: x",
            "---",
            "",
            "> quoted line that is long enough to wrap",
            "lazy continuation",
            "",
            "```",
            "code **not bold**",
            "```",
            "",
            "a marker [^1] here",
            "",
            "![a](x.png)",
            "",
            "| Name | Role |",
            "|---|:---:|",
            "| Ana | ed |",
            "",
            "[^1]: the note",
        ])
    }

    const IMAGE_ROW: usize = 13;

    /// A settled view of the mixed note at width 30, cursor on the last row.
    fn settled() -> (EditorDisplay, Vec<String>) {
        let lines = mixed_note();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (19, 0), (30, 24), 1, None);
        v.set_image_lines(&[ImageLine {
            row: IMAGE_ROW,
            rows: 3,
        }]);
        (v, lines)
    }

    #[test]
    fn a_fresh_view_passes() {
        let (v, _) = settled();
        assert_fresh_view(&v, "fresh");
    }

    #[test]
    fn an_edited_view_passes() {
        let (mut v, mut lines) = settled();
        lines[11].insert(0, '>');
        v.note_damage(11..12, 0);
        update_view(&mut v, &lines, (11, 1), (30, 24), 2, None);
        lines.insert(4, "new row".into());
        v.note_damage(4..5, 1);
        update_view(&mut v, &lines, (4, 3), (30, 24), 3, None);
        lines[17].push_str(" more");
        v.note_damage(17..18, 0);
        update_view(&mut v, &lines, (17, 2), (30, 24), 4, None);
        v.set_image_lines(&[ImageLine {
            row: IMAGE_ROW + 1,
            rows: 3,
        }]);
        assert_fresh_view(&v, "edited");
    }

    #[test]
    fn a_settled_large_view_passes() {
        // Over `LARGE_BUFFER_THRESHOLD` rows: an update defers the parse
        // and the layout, so both views must be settled before the compare.
        let lines: Vec<String> = mixed_note()
            .into_iter()
            .chain((0..1500).map(|i| format!("paragraph {i} with words enough to wrap")))
            .collect();
        let mut v = EditorDisplay::new();
        let text = crate::ropetext::Text::from(lines.join("\n").as_str());
        let snap = EditorSnapshot::of_buffer(text, (0, 0), NonZeroU64::new(1).unwrap());
        v.update_sized(&snap, 30, 24);
        settle(&mut v, &snap, 30, 24);
        assert_fresh_view(&v, "large");
    }

    #[test]
    fn a_detached_view_compares_its_frame() {
        let lines: Vec<String> = mixed_note()
            .into_iter()
            .chain((0..40).map(|i| format!("filler {i}")))
            .collect();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (30, 10), 1, None);
        assert!(v.scroll_by(20), "the view scrolls away from the cursor");
        assert_fresh_view(&v, "detached");
    }

    #[test]
    #[should_panic(expected = "kinds")]
    fn a_wrong_kind_fails() {
        let (mut v, _) = settled();
        let kinds = &mut v.parse.buf_mut().kinds;
        kinds[11] = kinds[8];
        assert_fresh_view(&v, "broken");
    }

    #[test]
    #[should_panic(expected = "lazy_depth")]
    fn a_wrong_lazy_depth_fails() {
        let (mut v, _) = settled();
        v.parse.buf_mut().lazy_depth[5] += 1;
        assert_fresh_view(&v, "broken");
    }

    #[test]
    #[should_panic(expected = "footnote_numbers")]
    fn a_wrong_footnote_stamp_fails() {
        let (mut v, _) = settled();
        let line = v.parse.buf().lines[11].clone();
        v.looks
            .stamps_mut()
            .set_footnotes(11, &line, "a marker [^1] here", &[]);
        assert_fresh_view(&v, "broken");
    }

    #[test]
    #[should_panic(expected = "table_grid")]
    fn a_missing_grid_stamp_fails() {
        let (mut v, _) = settled();
        v.looks.stamps_mut().set_grid(15, None);
        assert_fresh_view(&v, "broken");
    }

    #[test]
    #[should_panic(expected = "masks")]
    fn a_wrong_mask_fails() {
        let (mut v, _) = settled();
        let mask = &mut v.looks.masks_mut_for_testing()[8];
        mask[0] = !mask[0];
        assert_fresh_view(&v, "broken");
    }

    #[test]
    #[should_panic(expected = "insets")]
    fn a_wrong_inset_fails() {
        let (mut v, _) = settled();
        v.looks.insets_mut_for_testing()[5] += 1;
        assert_fresh_view(&v, "broken");
    }

    #[test]
    #[should_panic(expected = "code_box_width")]
    fn a_wrong_code_box_fails() {
        let (mut v, _) = settled();
        v.code_box_width[8] = Some(1);
        assert_fresh_view(&v, "broken");
    }

    #[test]
    #[should_panic(expected = "fence_ranges")]
    fn a_wrong_fence_range_fails() {
        let (mut v, _) = settled();
        v.parse.fence_ranges_mut().clear();
        assert_fresh_view(&v, "broken");
    }

    #[test]
    #[should_panic(expected = "layout")]
    fn a_stale_layout_fails() {
        let (mut v, _) = settled();
        v.looks
            .set_layout_for_testing(Layout::unwrapped(&v.text_snapshot));
        assert_fresh_view(&v, "broken");
    }

    #[test]
    #[should_panic(expected = "tables")]
    fn a_wrong_table_state_fails() {
        let (mut v, _) = settled();
        // The spans go, and the stamps on the rows stay.
        let stamps = v.looks.stamps().clone();
        v.tables.rebuild(
            &ParsedBuffer::parse_lines(&[]),
            &stamps,
            &crate::ropetext::Text::default(),
        );
        assert_fresh_view(&v, "broken");
    }

    #[test]
    #[should_panic(expected = "frame")]
    fn a_wrong_overlay_copy_fails() {
        let (mut v, _) = settled();
        v.set_overlays(vec![Overlay::new(0, 0, usize::MAX, OverlayKind::Selection)]);
        let mut fresh = fresh_view_of(&v);
        fresh.overlays.clear();
        assert_same_frame(&v, &fresh, "broken");
    }

    /// A large note and a fence typed in it: the parse falls back to a
    /// placeholder that a background task replaces.
    fn large_with_fallback() -> EditorDisplay {
        let mut lines: Vec<String> = (0..1500).map(|i| format!("paragraph {i}")).collect();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (750, 0), (40, 24), 1, None);
        lines.insert(750, "```".to_string());
        update_view(&mut v, &lines, (750, 3), (40, 24), 2, None);
        v
    }

    #[test]
    #[should_panic(expected = "unsettled")]
    fn a_placeholder_parse_is_refused() {
        let v = large_with_fallback();
        assert!(v.parse.is_placeholder(), "precondition");
        assert_fresh_view(&v, "placeholder");
    }

    #[test]
    #[should_panic(expected = "unsettled")]
    fn a_layout_stub_is_refused() {
        let mut v = large_with_fallback();
        let job = v.take_pending_full_parse().expect("a pending parse");
        let parsed = ParsedBuffer::parse(&v.text_snapshot);
        v.install_full_parse(job, parsed);
        let lines: Vec<String> = v.text_snapshot.lines().map(|l| l.into_owned()).collect();
        update_view(&mut v, &lines, (750, 3), (40, 24), 2, None);
        assert!(v.looks.pending().is_some(), "precondition: a layout stub");
        assert_fresh_view(&v, "stub");
    }
}
