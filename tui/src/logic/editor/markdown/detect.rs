//! Per-line detectors for non-pulldown markdown extensions: wikilinks
//! (`[[name]]`), footnotes (`[^label]`, `[^label]:`) and image placeholders
//! (`![alt](url)`).
//!
//! Each detector mutates the per-line `content_vis` mask (hiding sigil
//! chars from the renderer) and pushes into the row's `elements`
//! vector for styling. Image detection also returns a list of
//! [`ImagePlaceholder`]s with pre-computed render widths.

use super::{Element, ElementKind, ImagePlaceholder, string_display_width};

/// Detects `[[name]]` wikilink spans on `line`, marks the `[[` / `]]`
/// sigils as non-content, and pushes a `WikiLink` element for each
/// span. Skips spans that fall entirely inside an existing element
/// (e.g. `[[icon]]` inside a markdown link's display text).
pub(crate) fn detect_wikilinks(line: &str, content_vis: &mut [bool], elements: &mut Vec<Element>) {
    for span in kimun_core::toolkit::scan::wikilink_char_spans(line) {
        // Skip spans nested inside a markdown link's display text (e.g.
        // `[[icon]]` in `[[[icon]]](url)`). Block-level elements such as
        // headings and blockquotes wrap their whole inline content, so they
        // must NOT suppress wikilinks they happen to contain.
        let overlaps = elements.iter().any(|e| {
            matches!(e.kind, ElementKind::Link | ElementKind::Image)
                && span.start >= e.start_char
                && span.end <= e.end_char
        });
        if overlaps {
            continue;
        }
        // The inner text was marked as content by pulldown-cmark's Text event;
        // unmark the `[[` and `]]` bracket sigils.
        let close = span.end - 2;
        for pos in [span.start, span.start + 1, close, close + 1] {
            if pos < content_vis.len() {
                content_vis[pos] = false;
            }
        }
        elements.push(Element {
            start_char: span.start,
            end_char: span.end,
            kind: ElementKind::WikiLink,
        });
    }
}

/// Detects footnote markers and a footnote definition start on `line`, with
/// the core line scanners, so the editor and the note model share one
/// syntax. Hides the sigils, shows the label, and pushes a `FootnoteMarker`
/// or `FootnoteDefinition` element.
///
/// Does nothing on a code block line, and skips a span that overlaps inline
/// code. Pulldown-cmark reads a one-word definition, `[^woz]: Wozniak`, as a
/// link reference definition: the line emits nothing and every `[^woz]` in
/// the parsed slice turns into a shortcut link. So a `Link` that covers a
/// marker is removed, and a definition whose text is all hidden shows it.
pub(crate) fn detect_footnotes(
    line: &str,
    in_code_block: bool,
    content_vis: &mut [bool],
    elements: &mut Vec<Element>,
    spans: &mut Vec<(kimun_core::toolkit::scan::FootnoteSpan, bool)>,
) {
    use kimun_core::toolkit::scan::{
        FootnoteSpan, footnote_definition_span, footnote_marker_spans,
    };

    if in_code_block || !line.contains("[^") {
        return;
    }
    let in_code = |span: &FootnoteSpan, elements: &[Element]| {
        elements.iter().any(|e| {
            e.kind == ElementKind::InlineCode && span.start < e.end_char && e.start_char < span.end
        })
    };
    let show_label = |content_vis: &mut [bool], span: &FootnoteSpan| {
        set_vis(content_vis, span.start..span.label.start, false);
        set_vis(content_vis, span.label.clone(), true);
        set_vis(content_vis, span.label.end..span.end, false);
    };

    // The definition goes first: its "all hidden" test must see the line
    // as pulldown-cmark left it, before a marker in the text shows a label.
    if let Some(span) = footnote_definition_span(line)
        && !in_code(&span, elements)
    {
        let len = content_vis.len();
        let rest_hidden = content_vis
            .get(span.end..len)
            .is_some_and(|rest| rest.iter().all(|v| !*v));
        show_label(content_vis, &span);
        if rest_hidden {
            set_vis(content_vis, span.end..len, true);
        }
        elements.push(Element {
            start_char: span.start,
            end_char: span.end,
            kind: ElementKind::FootnoteDefinition,
        });
        spans.push((span, true));
    }

    for span in footnote_marker_spans(line) {
        if in_code(&span, elements) {
            continue;
        }
        // Only the shortcut link `[^woz]` that a one-word definition makes
        // covers the marker exactly. A link whose text holds a marker stays.
        elements.retain(|e| {
            !(e.kind == ElementKind::Link && e.start_char == span.start && e.end_char == span.end)
        });
        show_label(content_vis, &span);
        elements.push(Element {
            start_char: span.start,
            end_char: span.end,
            kind: ElementKind::FootnoteMarker,
        });
        spans.push((span, false));
    }
}

fn set_vis(content_vis: &mut [bool], range: std::ops::Range<usize>, visible: bool) {
    for pos in range {
        if let Some(v) = content_vis.get_mut(pos) {
            *v = visible;
        }
    }
}

/// Detects `![alt](url)` image-link spans on `line`, hides their underlying
/// chars (`content_vis = false`) so the renderer skips them, registers an
/// `Image` element for styling, and returns one [`ImagePlaceholder`] per span
/// containing the rendered placeholder text (`[filename]`).
pub(super) fn detect_image_placeholders(
    line: &str,
    content_vis: &mut [bool],
    elements: &mut Vec<Element>,
) -> Vec<ImagePlaceholder> {
    use kimun_core::toolkit::scan::{LinkSpanKind, link_char_spans, link_target_filename};

    let mut out = Vec::new();
    for span in link_char_spans(line) {
        if span.kind != LinkSpanKind::Image {
            continue;
        }
        // Hide every char of the image syntax — including the alt text that
        // pulldown-cmark would otherwise mark as content.
        for vis in content_vis.iter_mut().take(span.end).skip(span.start) {
            *vis = false;
        }
        elements.push(Element {
            start_char: span.start,
            end_char: span.end,
            kind: ElementKind::Image,
        });
        let name = link_target_filename(&span.target);
        let placeholder = if name.is_empty() {
            "[image]".to_string()
        } else {
            format!("[{name}]")
        };
        let placeholder_width = string_display_width(&placeholder);
        out.push(ImagePlaceholder {
            start_char: span.start,
            end_char: span.end,
            placeholder,
            placeholder_width,
        });
    }
    out.sort_by_key(|p| p.start_char);
    out
}

#[cfg(test)]
mod tests {
    use crate::logic::editor::markdown::ParsedLine;

    #[test]
    fn the_parse_records_each_tagged_span_with_its_key() {
        let parsed = ParsedLine::parse("a [^Woz] b");
        let spans: Vec<_> = parsed
            .footnote_spans()
            .iter()
            .map(|(span, definition)| (span.start, span.key.as_str(), *definition))
            .collect();
        assert_eq!(spans, [(2, "woz", false)]);
        assert!(ParsedLine::parse("`[^x]`").footnote_spans().is_empty());
        let parsed = ParsedLine::parse("[^a]: see [^b]");
        let spans: Vec<_> = parsed
            .footnote_spans()
            .iter()
            .map(|(span, definition)| (span.key.as_str(), *definition))
            .collect();
        assert_eq!(spans, [("a", true), ("b", false)], "in start order");
    }
}
