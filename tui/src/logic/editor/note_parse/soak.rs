//! Differential soak for the incremental parse widener: the parse half.
//!
//! The widener's guards were narrowed to `ListMarker` because a 100 000-case run
//! found `Blockquote`, `Plain` and `ListContinuation` producing classifications
//! that disagreed with a fresh parse — usually on a row *past* `widened.end`,
//! where the in-window post-slice verify does not look. Nothing in the ordinary
//! suite reproduces that: unlocking `Blockquote` leaves every test green. This is
//! the harness that does not.
//!
//! Ignored by default because 100k cases is minutes, not milliseconds:
//!
//! ```text
//! SOAK_CASES=100000 cargo test -p kimun-notes --lib an_incremental_splice_agrees -- --ignored --nocapture
//! ```
//!
//! That filter also runs the view half, `an_incremental_splice_agrees_with_a_fresh_view`
//! in `display.rs`, which drives the same edits through a whole display and
//! checks it with the fresh-view oracle.
//!
//! **To evaluate an unlock**, widen `kind_qualifies` in `try_incremental_parse`
//! (`note_parse.rs`) to the kind under test and re-run. A green soak is the
//! evidence the guard's own comment asks for; anything else is a reason the
//! kind stays excluded.

use proptest::prelude::*;

use super::NoteParse;
use crate::ropetext::Text;

/// Blocks, not independent rows.
///
/// The failure this harness exists to reproduce needs a specific
/// arrangement — a `>` row nested *inside* a list item (so `lazy_depth == 1`)
/// with a blank immediately after it, which is where `damaged.end` lands and
/// where the post-edit parse can flip the row to `ListContinuation`. Rows
/// drawn independently produce blockquotes and lists constantly and that
/// arrangement almost never, which is why the first version of this soak
/// passed 20 000 cases of a configuration known to be wrong.
pub(crate) fn block() -> impl Strategy<Value = Vec<String>> {
    prop_oneof![
        Just(vec!["plain paragraph text".to_string(), String::new()]),
        Just(vec![
            "plain paragraph".to_string(),
            "second line of it".to_string(),
            String::new(),
        ]),
        // A list holding a quote: the nested-lazy shape.
        Just(vec![
            "- list item".to_string(),
            "  > nested quote".to_string(),
            String::new(),
        ]),
        // The same with a marker carrying only whitespace — the exact row the
        // soak's original finding named.
        Just(vec![
            "- list item".to_string(),
            ">     ".to_string(),
            String::new(),
        ]),
        Just(vec![
            "- list item".to_string(),
            "  continuation".to_string(),
            "  > quote inside".to_string(),
            String::new(),
        ]),
        Just(vec![
            "> quoted line".to_string(),
            "lazy continuation".to_string(),
            String::new(),
        ]),
        Just(vec![">     ".to_string(), String::new()]),
        Just(vec!["# heading".to_string(), String::new()]),
        Just(vec![
            "```".to_string(),
            "fenced".to_string(),
            "```".to_string(),
            String::new(),
        ]),
        Just(vec!["    indented code".to_string(), String::new()]),
        Just(vec![
            "setext".to_string(),
            "=====".to_string(),
            String::new()
        ]),
    ]
}

/// Edits that keep the row count. Marker-altering ones included: an edit that
/// flips a kind is *supposed* to be refused by the guards above the
/// relaxation, and a soak that only appends letters never tests that.
pub(crate) fn edit(original: &str) -> Vec<String> {
    let mut out = vec![
        format!("{original}x"),
        format!("{original} "),
        format!("> {original}"),
        format!("  {original}"),
    ];
    if !original.is_empty() {
        out.push(original[..original.len() - 1].to_string());
        out.push(original.trim_start().to_string());
        out.push(original.replacen('>', " ", 1));
        out.push(original.replacen('-', " ", 1));
    }
    // Only variants that actually change the row. Several of these are
    // no-ops on some inputs — `trim_start` on an already-trimmed row,
    // `replacen('>')` on a row without one — and filtering here rather than
    // rejecting in the test is what keeps proptest from aborting on global
    // rejects long before it has explored anything.
    out.retain(|candidate| candidate != original);
    out.dedup();
    out
}

pub(crate) fn cases() -> u32 {
    std::env::var("SOAK_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(256)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(), ..ProptestConfig::default() })]

    #[test]
    #[ignore = "soak: run explicitly with SOAK_CASES"]
    fn an_incremental_splice_agrees_with_a_fresh_parse(
        blocks in prop::collection::vec(block(), 2..8),
        row_pick in any::<prop::sample::Index>(),
        edit_pick in any::<prop::sample::Index>(),
    ) {
        let lines: Vec<String> = blocks.concat();
        prop_assume!(lines.len() >= 3);
        let target = row_pick.index(lines.len());
        let variants = edit(&lines[target]);
        prop_assume!(!variants.is_empty());
        let mut edited = lines.clone();
        edited[target] = variants[edit_pick.index(variants.len())].clone();

        let mut parse = NoteParse::new();
        let _ = parse.update(&Text::from(lines.join("\n").as_str()), 1, target);
        parse.note_damage(target..target + 1, 0);
        let _ = parse.update(&Text::from(edited.join("\n").as_str()), 2, target);

        // A full-parse fallback trivially agrees; only a *wrong splice*
        // fails. Proptest catches the panic and shrinks the case.
        parse.assert_matches_fresh(
            &format!("{lines:?} -> row {target} = {:?}", edited[target]),
        );
    }
}
