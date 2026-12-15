//! Parity of the tag placement rule (ADR 0082): the index walk, the
//! exclusion zones and the editor parse must place tags at the same spots.
//! The walk is the reference, and the case table holds its expected answer.

use kimun_core::toolkit::scan::{ExclusionZones, label_matches};

use super::{ElementKind, ParsedBuffer};

const CASES: &[(&str, &[&str])] = include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../core/tests/fixtures/tag_placement_cases.rs"
));

/// Runs `answer` over every case and panics with every mismatch at once.
fn assert_every_case(path: &str, answer: impl Fn(&str) -> Vec<String>) {
    let mismatches: Vec<String> = CASES
        .iter()
        .filter_map(|(text, want)| {
            let got = answer(text);
            (got != *want).then(|| format!("  {text:?}: want {want:?}, got {got:?}"))
        })
        .collect();
    assert!(
        mismatches.is_empty(),
        "the {path} places tags unlike the reference:\n{}",
        mismatches.join("\n")
    );
}

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names.dedup();
    names
}

/// The tags the index walk reads.
fn walk_tags(text: &str) -> Vec<String> {
    sorted(kimun_core::note::extract_labels(text))
}

/// The tag matches that fall outside the exclusion zones.
fn zone_tags(text: &str) -> Vec<String> {
    let zones = ExclusionZones::from_text(text);
    sorted(
        label_matches(text)
            .filter(|m| !zones.contains(m.byte_start + 1))
            .map(|m| m.name.to_lowercase())
            .collect(),
    )
}

/// The Label elements of the editor parse, without their `#`.
fn editor_tags(text: &str) -> Vec<String> {
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let parsed = ParsedBuffer::parse(&crate::ropetext::Text::from(text));
    let mut names = Vec::new();
    for (line, parsed_line) in lines.iter().zip(&parsed.lines) {
        for el in &parsed_line.elements {
            if el.kind == ElementKind::Label {
                let label: String = line
                    .chars()
                    .skip(el.start_char)
                    .take(el.end_char - el.start_char)
                    .collect();
                names.push(label.trim_start_matches('#').to_lowercase());
            }
        }
    }
    sorted(names)
}

#[test]
fn the_walk_places_tags_by_the_reference() {
    assert_every_case("walk", walk_tags);
}

#[test]
fn the_zones_place_tags_by_the_reference() {
    assert_every_case("zones", zone_tags);
}

#[test]
fn the_editor_places_tags_by_the_reference() {
    assert_every_case("editor", editor_tags);
}
