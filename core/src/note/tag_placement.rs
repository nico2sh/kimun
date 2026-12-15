//! Tag placement (adr/0082): where a `#name` in note text counts as a tag.
//!
//! One fold over the pulldown events that a caller already makes. The index
//! walk feeds it the events of the whole body, the editor the events of its
//! window. It answers with the tags and the [`ExclusionZones`].

use std::ops::Range;

use pulldown_cmark::{Event, Tag, TagEnd};

use super::content_extractor::label_matches_inner;
#[cfg(any(test, feature = "toolkit"))]
use super::content_extractor::ExclusionZones;
use super::scan::LabelMatch;
#[cfg(any(test, feature = "toolkit"))]
use super::walk::body_start;
use super::walk::{
    events_and_definitions, footnote_marker_ranges, overlaps_any, TextBlocks, WalkLink, Wiki,
};

/// The fold. If all of these are true, a match of `label_matches(src)` is a
/// tag:
///
/// 1. It starts at or after `body_start`.
/// 2. It lies wholly inside one [`Event::Text`].
/// 3. That text is outside every code block and outside every link and
///    image.
/// 4. It overlaps no wikilink and no found link (a link with a space in its
///    destination, which pulldown does not read).
/// 5. It is not inside a footnote marker (`[^#fn]`).
///
/// The body of a footnote definition (`[^1]: text`) is in no event. Its
/// tags are placed by the same rules, through a nested fold over the body.
#[derive(Debug)]
pub struct TagPlacement<'s> {
    src: &'s str,
    body_start: usize,
    /// The matches not ruled out yet by rules 1 and 5, in order.
    candidates: Vec<LabelMatch<'s>>,
    /// The first candidate not passed yet.
    next: usize,
    tags: Vec<LabelMatch<'s>>,
    code_depth: u32,
    link_depth: u32,
    /// Only for a text that holds `[[` or `](`: else nothing is found.
    blocks: Option<TextBlocks>,
    zones: ZoneLists,
    /// The byte of `src` in the note: the found links count from it.
    link_offset: usize,
    /// Whether the tags are placed. The zones of the autocomplete read
    /// none, so their fold skips the tag scan.
    want_tags: bool,
    /// Whether the zones are collected. The walk reads none, so its fold
    /// and its nested footnote folds collect none.
    want_zones: bool,
    /// The tags and zones of footnote definition bodies.
    footnote_tags: Vec<LabelMatch<'s>>,
}

/// The zones the fold collects, as byte ranges of its text.
#[derive(Debug, Default)]
pub(in crate::note) struct ZoneLists {
    /// Code blocks, code spans, HTML blocks and inline HTML.
    pub(in crate::note) code: Vec<Range<usize>>,
    /// Links and images, found links and non-footnote reference
    /// definitions.
    pub(in crate::note) links: Vec<Range<usize>>,
    pub(in crate::note) wikilinks: Vec<Range<usize>>,
    pub(in crate::note) footnote_markers: Vec<Range<usize>>,
}

impl ZoneLists {
    fn shifted_into(self, by: usize, into: &mut ZoneLists) {
        let shift = |r: Range<usize>| r.start + by..r.end + by;
        into.code.extend(self.code.into_iter().map(shift));
        into.links.extend(self.links.into_iter().map(shift));
        into.wikilinks.extend(self.wikilinks.into_iter().map(shift));
        into.footnote_markers
            .extend(self.footnote_markers.into_iter().map(shift));
    }
}

/// What the fold placed.
#[derive(Debug)]
#[cfg(any(test, feature = "toolkit"))]
pub struct PlacedTags<'s> {
    /// The tags in document order, as byte ranges of `src`.
    pub tags: Vec<LabelMatch<'s>>,
    /// The zones, in `src` coordinates, with `body_start` as the frontmatter
    /// end.
    pub zones: ExclusionZones,
}

impl<'s> TagPlacement<'s> {
    /// A fold over `src`, the text the event ranges index. No tag starts
    /// before `body_start`.
    #[cfg(any(test, feature = "toolkit"))]
    pub fn new(src: &'s str, body_start: usize) -> Self {
        Self::with_link_offset(src, body_start, 0, true)
    }

    /// [`Self::new`] for the walk, over the body `src`. `offset` is the byte
    /// of `src` in the note, which the ranges of the found links count from.
    /// It collects no zones, because the walk reads none.
    pub(in crate::note) fn for_walk(src: &'s str, offset: usize) -> Self {
        Self {
            want_zones: false,
            ..Self::with_link_offset(src, 0, offset, true)
        }
    }

    /// The fold, with the zones collected. `offset` as for [`Self::for_walk`].
    /// The zones alone skip the tag scan (`want_tags` false).
    fn with_link_offset(src: &'s str, body_start: usize, offset: usize, want_tags: bool) -> Self {
        let mut candidates: Vec<LabelMatch<'s>> = if want_tags {
            label_matches_inner(src)
                .filter(|m| m.byte_start >= body_start)
                .collect()
        } else {
            Vec::new()
        };
        let mut zones = ZoneLists::default();
        if src.contains("[^") {
            zones.footnote_markers = footnote_marker_ranges(src);
            candidates
                .retain(|m| !overlaps_any(&zones.footnote_markers, &(m.byte_start..m.byte_end)));
        }
        let blocks = (src.contains("[[") || src.contains("](")).then(|| TextBlocks::new(offset));
        Self {
            src,
            body_start,
            candidates,
            next: 0,
            tags: Vec::new(),
            code_depth: 0,
            link_depth: 0,
            blocks,
            zones,
            link_offset: offset,
            want_zones: true,
            want_tags,
            footnote_tags: Vec::new(),
        }
    }

    /// Takes one event, in order. `range` is bytes of `src`.
    pub fn step(&mut self, event: &Event<'_>, range: &Range<usize>) {
        if let Some(blocks) = &mut self.blocks {
            blocks.step(event, range, self.src);
        }
        match event {
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock) => {
                if self.code_depth == 0 && self.want_zones {
                    self.zones.code.push(range.clone());
                }
                self.code_depth += 1;
            }
            Event::End(TagEnd::CodeBlock | TagEnd::HtmlBlock) => {
                self.code_depth = self.code_depth.saturating_sub(1);
            }
            Event::Code(_) | Event::InlineHtml(_) | Event::Html(_) if self.want_zones => {
                if self.code_depth == 0 {
                    self.zones.code.push(range.clone());
                }
            }
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => {
                if self.link_depth == 0 && self.want_zones {
                    self.zones.links.push(range.clone());
                }
                self.link_depth += 1;
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                self.link_depth = self.link_depth.saturating_sub(1);
            }
            Event::Text(_) => {
                let first = self.next
                    + self.candidates[self.next..].partition_point(|m| m.byte_start < range.start);
                let mut at = first;
                while let Some(m) = self.candidates.get(at).filter(|m| m.byte_end <= range.end) {
                    if self.code_depth == 0 && self.link_depth == 0 {
                        self.tags.push(*m);
                    }
                    at += 1;
                }
                self.next = at;
            }
            _ => {}
        }
    }

    /// Takes one reference definition the parser kept: `label` without its
    /// brackets, `span` its bytes in `src`. A footnote definition's body is
    /// placed by every rule, through a nested fold. Any other definition is
    /// a link zone.
    pub fn reference_definition(&mut self, label: &str, span: Range<usize>) {
        // Rule 1: a definition in the frontmatter places nothing.
        if span.start < self.body_start {
            return;
        }
        if !label.starts_with('^') {
            if self.want_zones {
                self.zones.links.push(span);
            }
            return;
        }
        let Some(body) = definition_body(self.src, span) else {
            return;
        };
        // Spaces after `]:` do not start an indented code block.
        let text = &self.src[body.clone()];
        let start = body.start + (text.len() - text.trim_start_matches([' ', '\t']).len());
        let text = &self.src[start..body.end];
        let placed = place(text, self.want_zones, self.want_tags);
        let shift = |m: LabelMatch<'s>| LabelMatch {
            byte_start: m.byte_start + start,
            byte_end: m.byte_end + start,
            name: m.name,
        };
        self.footnote_tags
            .extend(placed.tags.into_iter().map(shift));
        if self.want_zones {
            placed.zones.shifted_into(start, &mut self.zones);
        }
    }

    /// The tags and the zones.
    #[cfg(any(test, feature = "toolkit"))]
    pub fn finish(self) -> PlacedTags<'s> {
        let (text_len, body_start) = (self.src.len(), self.body_start);
        let out = self.finish_inner();
        PlacedTags {
            tags: out.tags,
            zones: ExclusionZones::from_parts(text_len, body_start, out.zones),
        }
    }

    /// [`Self::finish`] for the walk. The walk needs no zones. It gets the
    /// tags, and the wikilinks and found links of the text blocks. It also
    /// gets the matches in a found link's text: they are no tags, but the
    /// walk's text shows them without their `#`, as before the fold.
    pub(in crate::note) fn finish_for_walk(self) -> ForWalk<'s> {
        let out = self.finish_inner();
        ForWalk {
            tags: out.tags,
            link_text: out.link_text,
            wikis: out.wikis,
            found: out.found,
        }
    }

    fn finish_inner(mut self) -> FoldOut<'s> {
        let (wikis, found) = match self.blocks.take() {
            Some(blocks) => blocks.into_results(),
            None => (Vec::new(), Vec::new()),
        };
        let mut tags = self.tags;
        let mut link_text = Vec::new();
        if !wikis.is_empty() || !found.is_empty() {
            // Rule 4. `into_results` gives each list sorted and disjoint.
            let wiki_ranges: Vec<Range<usize>> = wikis.iter().map(|w| w.range.clone()).collect();
            let offset = self.link_offset;
            let found_ranges: Vec<Range<usize>> = found
                .iter()
                .map(|l| l.range.start - offset..l.range.end - offset)
                .collect();
            tags.retain(|m| {
                let r = m.byte_start..m.byte_end;
                if overlaps_any(&wiki_ranges, &r) {
                    return false;
                }
                let in_found = overlaps_any(&found_ranges, &r);
                if in_found {
                    link_text.push(*m);
                }
                !in_found
            });
            if self.want_zones {
                self.zones.wikilinks.extend(wiki_ranges);
                self.zones.links.extend(found_ranges);
            }
        }
        if !self.footnote_tags.is_empty() {
            tags.append(&mut self.footnote_tags);
            tags.sort_by_key(|m| m.byte_start);
        }
        FoldOut {
            tags,
            link_text,
            zones: self.zones,
            wikis,
            found,
        }
    }
}

/// What [`TagPlacement::finish_for_walk`] gives.
pub(in crate::note) struct ForWalk<'s> {
    pub(in crate::note) tags: Vec<LabelMatch<'s>>,
    pub(in crate::note) link_text: Vec<LabelMatch<'s>>,
    pub(in crate::note) wikis: Vec<Wiki>,
    pub(in crate::note) found: Vec<WalkLink>,
}

/// What [`TagPlacement::finish_inner`] gives, zones not yet sealed.
struct FoldOut<'s> {
    tags: Vec<LabelMatch<'s>>,
    /// The matches rule 4 dropped because they lie in a found link.
    link_text: Vec<LabelMatch<'s>>,
    zones: ZoneLists,
    wikis: Vec<Wiki>,
    found: Vec<WalkLink>,
}

/// Parses `text` with the walk's options and runs the fold over it. The
/// zones are collected if `want_zones` is true, and the tags are placed if
/// `want_tags` is true.
fn place(text: &str, want_zones: bool, want_tags: bool) -> FoldOut<'_> {
    let (definitions, events) = events_and_definitions(text);
    let mut fold = TagPlacement {
        want_zones,
        ..TagPlacement::with_link_offset(text, 0, 0, want_tags)
    };
    for (label, span) in definitions {
        fold.reference_definition(&label, span);
    }
    for (event, range) in events {
        fold.step(&event, &range);
    }
    fold.finish_inner()
}

/// The zones of a whole note `text` (adr/0082): the frontmatter, then the
/// zones of the body, parsed once with the walk's options.
#[cfg(any(test, feature = "toolkit"))]
pub(in crate::note) fn note_zones(text: &str) -> ExclusionZones {
    let (body_start, _) = body_start(text);
    let body = &text[body_start..];
    let mut lists = ZoneLists::default();
    place(body, true, false)
        .zones
        .shifted_into(body_start, &mut lists);
    ExclusionZones::from_parts(text.len(), body_start, lists)
}

/// The body of the reference definition at `span` in `src`: the bytes after
/// its `]:`.
pub(in crate::note) fn definition_body(src: &str, span: Range<usize>) -> Option<Range<usize>> {
    let colon = src.get(span.clone())?.find("]:")?;
    Some(span.start + colon + "]:".len()..span.end)
}

#[cfg(test)]
mod tests {
    use pulldown_cmark::{Options, Parser};

    use super::TagPlacement;

    const CASES: &[(&str, &[&str])] = include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/tag_placement_cases.rs"
    ));

    fn names_with(text: &str, body_start: usize, options: Options) -> Vec<String> {
        let parser = Parser::new_ext(text, options).into_offset_iter();
        let mut fold = TagPlacement::new(text, body_start);
        for (label, def) in parser.reference_definitions().iter() {
            fold.reference_definition(label, def.span.clone());
        }
        for (event, range) in parser {
            fold.step(&event, &range);
        }
        let mut names: Vec<String> = fold
            .finish()
            .tags
            .iter()
            .map(|t| t.name.to_lowercase())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    fn placed(text: &str, options: Options) -> Vec<String> {
        names_with(text, 0, options)
    }

    #[test]
    fn the_fold_places_tags_by_the_reference_under_both_option_sets() {
        let editor = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES;
        for (text, want) in CASES {
            if text.starts_with("---") {
                continue; // the frontmatter case needs body_start
            }
            assert_eq!(placed(text, Options::empty()), *want, "empty: {text:?}");
            assert_eq!(placed(text, editor), *want, "editor: {text:?}");
        }
    }

    #[test]
    fn the_zones_cover_what_holds_no_tag() {
        let text = "`c` [l](u) [[w]] [^m] <b>h</b>\n\n[r]: u\n[^1]: `f`\n";
        let parser = Parser::new_ext(text, Options::empty()).into_offset_iter();
        let mut fold = TagPlacement::new(text, 0);
        for (label, def) in parser.reference_definitions().iter() {
            fold.reference_definition(label, def.span.clone());
        }
        for (event, range) in parser {
            fold.step(&event, &range);
        }
        let zones = fold.finish().zones;
        let at = |needle: &str| text.find(needle).unwrap();
        for inside in ["c`", "l]", "w]", "m]", "b>", "r]", "f`"] {
            assert!(zones.contains(at(inside)), "{inside:?}");
        }
        assert!(!zones.contains(at(" [l")), "prose");
        assert!(
            !zones.contains_code_link_or_frontmatter(at("w]")),
            "a wikilink"
        );
    }

    #[test]
    fn no_tag_starts_before_body_start() {
        let text = "---\ntitle: #fm\n---\n#body";
        assert_eq!(names_with(text, 19, Options::empty()), ["body"]);
        // A footnote definition in the frontmatter places no tag either.
        let text = "---\n[^1]: #x\n---\nbody #b";
        assert_eq!(names_with(text, 17, Options::empty()), ["b"]);
    }

    #[test]
    fn a_match_split_across_text_events_follows_the_walk() {
        for text in ["#a&amp;b x", "x #tag\\\ny", "#a&#45;b"] {
            assert_eq!(
                placed(text, Options::empty()),
                crate::note::extract_labels(text),
                "{text:?}"
            );
        }
    }

    #[test]
    fn the_walk_and_the_fold_agree_on_the_corpus() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        for dir in ["../example", "benches/fixtures", "tests/fixtures/walk"] {
            collect(&root.join(dir), &mut files);
        }
        // Ask answers saved in the example vault are local output.
        files.retain(|path| !path.starts_with(root.join("../example/personal/ask")));
        assert!(files.len() > 20, "the corpus is missing: {}", files.len());
        for path in files {
            let note = std::fs::read_to_string(&path).unwrap();
            let (body_start, _) = crate::note::walk::body_start(&note);
            let want = crate::note::extract_labels(&note);
            let got = names_with(&note, body_start, Options::empty());
            assert_eq!(got, want, "{}", path.display());
        }
    }

    fn collect(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect(&path, out);
            } else if path.extension().is_some_and(|e| e == "md") {
                out.push(path);
            }
        }
    }
}
