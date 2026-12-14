//! The second match of an Ask revise: where in a note's body the text the
//! model copied from the indexed text sits. The indexed text drops markup
//! (`[[hive-health]]` reads `hive-health`, `**bold**` reads `bold`), folds
//! accents (`café` reads `cafe`) and writes every list item as `* text`,
//! 4 spaces of indent a level, whatever marker the file uses. A model that
//! copies a line from it holds text that is not in the file.
//!
//! The body is rendered here the way the walk renders it (`walk.rs`), from
//! the same parse and the same wikilinks and hashtags, with every rendered
//! character tied to the bytes of the note it came from. The old text is
//! then looked for in each rendered line, and a match maps back to the raw
//! bytes, markup included.

use std::ops::Range;

use pulldown_cmark::{Event, Tag, TagEnd};

use super::content_extractor::wikilink_parts;
use super::diacritics::remove_diacritics;
use super::list_marker::item_list_marker;
use super::walk::{body_start, events, source_text, walk, WalkLinkKind};

/// Why [`rendered_span`] found no single place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RenderedMatch {
    /// The text renders nowhere in the body.
    None,
    /// The text renders in more than one place.
    Many,
}

/// The byte range of `text` whose rendered form, as the indexer renders it,
/// is `old`: searched one line at a time in the body below the properties
/// block. An old text with a line break, or an empty one, matches nothing.
///
/// The range holds the markup of every link, emphasis or hashtag whose
/// rendered text it holds in full (`hive-health now` in `[[hive-health]]
/// now` is the whole `[[hive-health]] now`). An old text cut inside a link
/// name holds only the markup between its first and last character (`from
/// hive` in `from [[hive-health]]` is `from [[hive`). The `* ` bullet of an
/// item maps to the raw marker and the spaces after it, and its indent to
/// the raw indent.
pub(crate) fn rendered_span(text: &str, old: &str) -> Result<Range<usize>, RenderedMatch> {
    let old = remove_diacritics(old);
    if old.is_empty() || old.contains(['\n', '\r']) {
        return Err(RenderedMatch::None);
    }
    let rendered = Rendered::new(text);
    let mut spans = Vec::new();
    for line in &rendered.lines {
        for (at, _) in line.text.match_indices(old.as_str()) {
            let first = line.glyph_at(at);
            let last = line.glyph_at(at + old.len() - 1);
            spans.push(first.start..last.end);
        }
    }
    match spans.as_slice() {
        [] => Err(RenderedMatch::None),
        [span] => Ok(rendered.absorb(span.clone())),
        _ => Err(RenderedMatch::Many),
    }
}

/// Whether `event`, the first of a list item, is inline text: the index
/// then writes the item as one line, `{indent}* text`. A loose item (its
/// text in a paragraph) or one that opens with a block gets its text on a
/// line of its own, without the bullet.
fn starts_inline(event: &Event) -> bool {
    matches!(
        event,
        Event::Text(_)
            | Event::Code(_)
            | Event::InlineHtml(_)
            | Event::Start(
                Tag::Emphasis
                    | Tag::Strong
                    | Tag::Strikethrough
                    | Tag::Link { .. }
                    | Tag::Image { .. }
            )
    )
}

/// The prefix the index writes before an item's text at nesting `level`,
/// as pieces tied to the raw bytes: 4 spaces a level for the raw indent,
/// `*` for the raw marker (`-`, `*`, `+`, `1.`, `1)`), one space for the
/// gap after it. `item` is the body range of the item, read by
/// `item_list_marker`.
fn item_prefix(
    body: &str,
    item: Range<usize>,
    level: usize,
    pieces: &mut Vec<(Range<usize>, String)>,
) {
    let Some(marker) = item_list_marker(body, item) else {
        return;
    };
    if marker.gap.is_empty() {
        return;
    }
    if level > 0 && !marker.indent.is_empty() {
        pieces.push((marker.indent, " ".repeat(level * 4)));
    }
    pieces.push((marker.marker, "*".to_string()));
    pieces.push((marker.gap, " ".to_string()));
}

/// One line of the rendered body: its text, and for each piece of it the
/// byte it starts at in `text` and the bytes of the note it came from.
#[derive(Default)]
struct Line {
    text: String,
    glyphs: Vec<(usize, Range<usize>)>,
}

impl Line {
    /// The note bytes of the piece that holds byte `at` of the line's text.
    fn glyph_at(&self, at: usize) -> Range<usize> {
        let i = self.glyphs.partition_point(|(start, _)| *start <= at) - 1;
        self.glyphs[i].1.clone()
    }
}

/// A note's body as the walk renders it, tied to the note's bytes.
struct Rendered {
    lines: Vec<Line>,
    /// The note bytes of every rendered piece, in order.
    glyphs: Vec<Range<usize>>,
    /// Links, images, emphasis and hashtags: the note bytes of each, markup
    /// included.
    constructs: Vec<Range<usize>>,
}

impl Rendered {
    fn new(note: &str) -> Self {
        let (start, _) = body_start(note);
        let body = &note[start..];
        let walked = walk(note);

        // The wikilinks the walk shows by their display text, as body
        // ranges: the whole link, and its display text.
        let wikis: Vec<(Range<usize>, Range<usize>)> = walked
            .links
            .iter()
            .filter(|l| matches!(l.kind, WalkLinkKind::Wiki | WalkLinkKind::WikiEmbed))
            .filter(|l| !l.as_written)
            .map(|l| {
                let range = l.range.start - start..l.range.end - start;
                let opener = if l.kind == WalkLinkKind::WikiEmbed {
                    "![[".len()
                } else {
                    "[[".len()
                };
                let inner = &body[range.start + opener..range.end - "]]".len()];
                let (_, label) = wikilink_parts(inner);
                let display = label.as_ptr() as usize - body.as_ptr() as usize;
                (range, display..display + label.len())
            })
            .collect();
        let in_wiki = |r: &Range<usize>| {
            wikis
                .iter()
                .any(|(w, _)| w.start < r.end && r.start < w.end)
        };
        // The `#` the walk drops from each hashtag, as a body byte.
        let hashes: Vec<usize> = walked.tags.iter().map(|t| t.range.start - start).collect();

        let mut constructs: Vec<Range<usize>> = walked
            .tags
            .iter()
            .map(|t| t.range.clone())
            .chain(wikis.iter().map(|(w, _)| w.start + start..w.end + start))
            .collect();
        // Body ranges of each rendered piece and its text.
        let mut pieces: Vec<(Range<usize>, String)> = Vec::new();
        let push = |range: Range<usize>, shown: &str, pieces: &mut Vec<_>| {
            if body[range.clone()] == *shown {
                // Shown as written: one piece per character, so a match
                // may start or end anywhere in it.
                for (i, c) in shown.char_indices() {
                    let at = range.start + i;
                    let char_range = at..at + c.len_utf8();
                    if c == '\n' || c == '\r' || hashes.contains(&at) || in_wiki(&char_range) {
                        continue;
                    }
                    pieces.push((char_range, c.to_string()));
                }
            } else if !in_wiki(&range) {
                // Decoded (an escape, an entity): one piece for the whole.
                pieces.push((range, shown.to_string()));
            }
        };
        // How many lists the walk is inside, and the bullet of an item that
        // just started, until its first event tells whether the index
        // writes it.
        let mut lists = 0usize;
        let mut bullet: Option<Range<usize>> = None;
        for (event, range) in events(body) {
            if let Some(item) = bullet.take() {
                if starts_inline(&event) {
                    item_prefix(body, item, lists.saturating_sub(1), &mut pieces);
                }
            }
            match &event {
                Event::Start(Tag::List(_)) => lists += 1,
                Event::End(TagEnd::List(_)) => lists = lists.saturating_sub(1),
                Event::Start(Tag::Item) => bullet = Some(range.clone()),
                _ => {}
            }
            match &event {
                Event::Start(
                    Tag::Emphasis | Tag::Strong | Tag::Link { .. } | Tag::Image { .. },
                ) => {
                    constructs.push(range.start + start..range.end + start);
                }
                Event::Text(shown) | Event::InlineHtml(shown) | Event::Html(shown) => {
                    push(range, shown, &mut pieces);
                }
                Event::Code(code) => push(range, &format!("`{code}`"), &mut pieces),
                _ => {}
            }
        }
        for (_, display) in &wikis {
            for (event, range) in source_text(body, display.clone()) {
                // A slice of the body: shown as written, one piece per
                // character.
                if let Event::Text(shown) = event {
                    for (i, c) in shown.char_indices() {
                        let at = range.start + i;
                        pieces.push((at..at + c.len_utf8(), c.to_string()));
                    }
                }
            }
        }
        pieces.sort_by_key(|(r, _)| r.start);

        // Into lines by the note line each piece starts on, accents folded
        // as the index folds them.
        let breaks: Vec<usize> = body.match_indices('\n').map(|(at, _)| at).collect();
        let mut lines: Vec<Line> = Vec::new();
        let mut glyphs = Vec::with_capacity(pieces.len());
        let mut last_row = None;
        for (range, shown) in pieces {
            let row = breaks.partition_point(|&at| at < range.start);
            let range = range.start + start..range.end + start;
            let folded = remove_diacritics(&shown);
            if last_row != Some(row) {
                lines.push(Line::default());
                last_row = Some(row);
            }
            let line = lines.last_mut().expect("a line was just pushed");
            if folded.is_empty() {
                // A mark folded away belongs to the character before it.
                if let Some((_, before)) = line.glyphs.last_mut() {
                    if before.end == range.start {
                        before.end = range.end;
                        if let Some(g) = glyphs.last_mut() {
                            *g = before.clone();
                        }
                    }
                }
                continue;
            }
            line.glyphs.push((line.text.len(), range.clone()));
            line.text.push_str(&folded);
            glyphs.push(range);
        }
        Self {
            lines,
            glyphs,
            constructs,
        }
    }

    /// `span` grown over the markup of every construct whose rendered text
    /// lies in it in full, until none is left.
    fn absorb(&self, mut span: Range<usize>) -> Range<usize> {
        loop {
            let mut grown = false;
            for c in &self.constructs {
                if span.start <= c.start && c.end <= span.end {
                    continue;
                }
                let mut inside = self
                    .glyphs
                    .iter()
                    .filter(|g| c.start <= g.start && g.end <= c.end)
                    .peekable();
                if inside.peek().is_none() {
                    continue;
                }
                if inside.all(|g| span.start <= g.start && g.end <= span.end) {
                    span = span.start.min(c.start)..span.end.max(c.end);
                    grown = true;
                }
            }
            if !grown {
                return span;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::content_extractor::get_content_chunks;

    /// The raw text of the span `old` renders to in `text`.
    fn found<'t>(text: &'t str, old: &str) -> &'t str {
        let span =
            rendered_span(text, old).unwrap_or_else(|e| panic!("{old:?} in {text:?}: {e:?}"));
        &text[span]
    }

    /// Each form the indexed text drops: the raw form and how it reads.
    const FORMS: &[(&str, &str)] = &[
        ("[[hive-health]]", "hive-health"),
        ("[[a|Alias]]", "Alias"),
        ("[[c#Part]]", "c#Part"),
        ("[b](b.md)", "b"),
        ("**bold**", "bold"),
        ("*it*", "it"),
        ("<https://x.y>", "https://x.y"),
        ("![[img.png]]", "img.png"),
        ("#tag", "tag"),
    ];

    #[test]
    fn the_rendered_match_handles_each_markup_form() {
        for (raw, shown) in FORMS {
            // At the start, in the middle and at the end of the old text:
            // the whole form is in the span, markup included.
            let text = format!("{raw} sits here\n");
            assert_eq!(
                found(&text, &format!("{shown} sits")),
                format!("{raw} sits")
            );
            let text = format!("See {raw} sits here\n");
            assert_eq!(
                found(&text, &format!("See {shown} sits")),
                format!("See {raw} sits")
            );
            let text = format!("Look at {raw}\n");
            assert_eq!(found(&text, &format!("at {shown}")), format!("at {raw}"));
        }
        // Code and strikethrough stay as written in the indexed text.
        let text = "use `code` and ~~st~~ with [[a]]\n";
        assert_eq!(
            found(text, "`code` and ~~st~~ with a"),
            "`code` and ~~st~~ with [[a]]"
        );
    }

    #[test]
    fn the_rendered_match_finds_text_cut_inside_a_link_name() {
        let text = "the link from [[hive-health]]. The end\n";
        assert_eq!(found(text, "from hive"), "from [[hive");
        assert_eq!(found(text, "health. The"), "health]]. The");
        assert_eq!(found(text, "ve-hea"), "ve-hea");
    }

    #[test]
    fn the_rendered_match_refuses_two_places() {
        let text = "See [[a]] now\n\nSee [a](a.md) now\n";
        assert_eq!(rendered_span(text, "See a now"), Err(RenderedMatch::Many));
        let text = "one **x** y\ntwo *x* y\n";
        assert_eq!(rendered_span(text, "x y"), Err(RenderedMatch::Many));
    }

    #[test]
    fn the_rendered_match_ignores_the_properties_block_and_line_breaks() {
        let text = "---\ntitle: see [[hive-health]]\n---\nbody line\n";
        assert_eq!(
            rendered_span(text, "see hive-health"),
            Err(RenderedMatch::None)
        );
        let text = "first [[a]]\nsecond line\n";
        assert_eq!(
            rendered_span(text, "first a\nsecond"),
            Err(RenderedMatch::None)
        );
        assert_eq!(rendered_span(text, "a second"), Err(RenderedMatch::None));
        // The body below the block still matches, at its place in the note.
        let text = "---\ntitle: x\n---\nsee [[hive-health]] now\n";
        assert_eq!(
            found(text, "see hive-health now"),
            "see [[hive-health]] now"
        );
        assert_eq!(rendered_span("x\n", ""), Err(RenderedMatch::None));
    }

    #[test]
    fn the_rendered_match_keeps_the_markup_that_the_indexer_keeps() {
        // `a](x) b` is no link: the indexed text shows it as written.
        assert_eq!(rendered_span("a](x) b\n", "a b"), Err(RenderedMatch::None));
        // Code is shown as written, wikilink and all.
        assert_eq!(
            rendered_span("`[[a]]` x\n", "a x"),
            Err(RenderedMatch::None)
        );
        // An escaped bracket is no wikilink.
        assert_eq!(
            rendered_span("\\[[a]] x\n", "a x"),
            Err(RenderedMatch::None)
        );
        // A real link does read that way.
        assert_eq!(found("[a](x) b\n", "a b"), "[a](x) b");
    }

    #[test]
    fn the_rendered_match_reads_headings_list_items_and_later_lines() {
        let text = "# Title [[a]]\n\n- item **b** here\n  - nested [c](c.md)\n\nfirst line\nsecond [[d|D]] line\n";
        assert_eq!(found(text, "Title a"), "Title [[a]]");
        assert_eq!(found(text, "item b here"), "item **b** here");
        assert_eq!(found(text, "nested c"), "nested [c](c.md)");
        assert_eq!(found(text, "second D line"), "second [[d|D]] line");
        // Stars with spaces around are no emphasis: shown as written.
        assert_eq!(
            rendered_span("2 * 3 * 4\n", "2 3 4"),
            Err(RenderedMatch::None)
        );
        // Accents fold as the index folds them.
        assert_eq!(found("Café [[ruche]]\n", "Cafe ruche"), "Café [[ruche]]");
    }

    #[test]
    fn the_rendered_match_follows_the_indexer() {
        let mut samples: Vec<String> = FORMS
            .iter()
            .flat_map(|(raw, _)| {
                [
                    format!("{raw} starts the line"),
                    format!("A line with {raw} inside it"),
                    format!("A line that ends with {raw}"),
                ]
            })
            .collect();
        samples.extend(
            [
                "Placeholder page, created to resolve the link from [[hive-health]]. The content on counting and treating mites still needs to be written.",
                "Mixed **bold [[a|Alias]]** and *it* with [b](b.md) and #tag",
                "See ![[img.png]] then <https://x.y> and [[c#Part]] twice [[c#Part]]",
                "Keep `code [[x]]` and ~~st~~ as written, but not [[y]]",
                "An escaped \\*star\\* and &amp; entity near [[z]]",
                "Café près de [[ruche]] et **santé**",
                "![alt text](pic.png) and [ref link][r] and _under_ and __strong__",
                "A [link with **bold** inside](x.md) ends",
            ]
            .map(str::to_string),
        );
        let mut checked = 0;
        for line in &samples {
            let note = format!("{line}\n");
            let chunks = get_content_chunks(&note);
            let Some(chunk) = chunks.first() else {
                continue;
            };
            let shown = chunk.text.trim();
            if shown.is_empty() {
                continue;
            }
            checked += 1;
            let span = rendered_span(&note, shown)
                .unwrap_or_else(|e| panic!("{shown:?} not found in {note:?}: {e:?}"));
            assert_eq!(
                note[span].trim(),
                line.trim(),
                "the indexed text {shown:?} maps to the whole line"
            );
        }
        assert_eq!(checked, samples.len(), "every sample has indexed text");
    }

    #[test]
    fn the_rendered_match_follows_the_indexer_on_list_items() {
        // The indexed text writes every item as `{indent}* text`, 4 spaces
        // per level, whatever marker the file uses. Each indexed line, as
        // it stands and trimmed, maps to its whole raw line.
        let notes = [
            "- dash item with [[hive-health]] in it\n",
            "* star item\n",
            "+ plus item **b**\n",
            "1. ordered item [b](b.md)\n",
            "2) ordered item with a paren\n",
            "- parent item\n  - nested child [[c|C]]\n    - deeper #tag\n",
            "1. first\n   - nested under an ordered item\n",
            "- parent\n\t- child\n",
            "- parent\n\t- child [[c]]\n\t\t- deeper\n",
        ];
        for note in notes {
            check_indexed_lines(note);
        }
    }

    /// Cases of the table that the indexed text does not write as one line
    /// for each item line, with the reason.
    const NO_ITEM_LINE: &[(&str, &str)] = &[
        // Code-fence item: the content is an indented code block.
        ("-     code\n", "indexed as a code fence"),
        // Empty item: the index writes no line for it.
        ("-\n- b\n", "an empty item has no indexed line"),
    ];

    #[test]
    fn the_rendered_match_follows_the_indexer_on_the_case_table() {
        const CASES: &[(&str, &[(&str, &str)])] = include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/list_marker_cases.rs"
        ));
        for (note, items) in CASES {
            if NO_ITEM_LINE.iter().any(|(skipped, _)| skipped == note) {
                continue;
            }
            let chunks = get_content_chunks(note);
            let shown = &chunks.first().expect("indexed text").text;
            let shown: Vec<&str> = shown.lines().collect();
            // The frontmatter is not in the indexed text: align from the end.
            let raw_count = note.lines().count();
            assert!(shown.len() <= raw_count, "{note:?} gives {shown:?}");
            let skipped = raw_count - shown.len();

            let mut items = items.iter().peekable();
            let mut line_start = 0;
            for (row, line) in note.lines().enumerate() {
                let start = line_start;
                line_start += note[start..].find('\n').map_or(line.len(), |n| n + 1);
                let Some(&&(marker, _)) = items.peek() else {
                    break;
                };
                // The marker, after the indent and any quote prefix.
                let before = line.len() - line.trim_start().len();
                let after_quote = line[before..].trim_start_matches('>').trim_start();
                let marker_at = line.len() - after_quote.len();
                let rest = after_quote.strip_prefix(marker);
                if !rest.is_some_and(|r| r.is_empty() || r.starts_with([' ', '\t'])) {
                    continue;
                }
                items.next();
                let shown = shown[row - skipped];
                // The index writes the raw indent as the nested level, and
                // the marker as `*`.
                let indent_start = if marker_at == before {
                    start
                } else {
                    start + marker_at
                };
                for (old, want_start) in [(shown, indent_start), (shown.trim(), start + marker_at)]
                {
                    let span = rendered_span(note, old)
                        .unwrap_or_else(|e| panic!("{old:?} not found in {note:?}: {e:?}"));
                    assert_eq!(span.start, want_start, "start of {old:?} in {note:?}");
                    assert_eq!(span.end, start + line.len(), "end of {old:?} in {note:?}");
                }
            }
            assert!(items.next().is_none(), "{note:?}: an item has no line");
        }
    }

    /// Each indexed line of `note`, as it stands and trimmed, maps to its
    /// whole raw line. The indexed text has one line for each raw line.
    fn check_indexed_lines(note: &str) {
        let chunks = get_content_chunks(note);
        let shown = &chunks.first().expect("indexed text").text;
        let raw: Vec<&str> = note.lines().collect();
        let shown: Vec<&str> = shown.lines().collect();
        assert_eq!(shown.len(), raw.len(), "{note:?} gives {shown:?}");
        for (shown, raw) in shown.iter().zip(&raw) {
            for old in [*shown, shown.trim()] {
                let span = rendered_span(note, old)
                    .unwrap_or_else(|e| panic!("{old:?} not found in {note:?}: {e:?}"));
                assert_eq!(note[span].trim(), raw.trim(), "{old:?} in {note:?}");
            }
        }
    }

    #[test]
    fn the_rendered_match_reads_the_bullet_as_the_raw_marker() {
        let text = "- See [[hive-health]] for details\n";
        assert_eq!(
            found(text, "* See hive-health for details"),
            "- See [[hive-health]] for details"
        );
        // An old text that starts after the bullet matches as before.
        assert_eq!(
            found(text, "See hive-health for"),
            "See [[hive-health]] for"
        );
        // A nested item: the indent the index writes maps to the raw one.
        let text = "- top\n  + inner [[a]]\n";
        assert_eq!(found(text, "    * inner a"), "  + inner [[a]]");
        assert_eq!(found(text, "* inner a"), "+ inner [[a]]");
        // A star that is no bullet stays text.
        assert_eq!(
            rendered_span("plain line\n", "* plain line"),
            Err(RenderedMatch::None)
        );
    }
}
