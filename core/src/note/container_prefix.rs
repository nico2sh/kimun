//! The one rule that reads a line's container prefix (ADR 0086).
//!
//! The prefix is the run of quote markers and list markers in front of the
//! content of one line. The rule is line-local: it knows no line above, so
//! it cannot tell indented code or a lazy continuation line. Any indent is
//! accepted before each container. A thematic break such as `* * *` or
//! `- - -` reads as nested items, because the rule is line-local and the list
//! marker rule has no thematic-break check. Callers gate on the parse or on
//! the text after the content start.

use std::ops::Range;

use super::list_marker::{marker_with_indent, ListMarker};

/// One container in a line's container prefix. Byte ranges in the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Container {
    /// The `>` and at most one column after it. A tab after `>` is in
    /// the range, though only one of its columns belongs to the quote.
    Quote(Range<usize>),
    /// A list item. Its indent runs from the end of the previous
    /// container to the marker, so `>   - b` has the indent 2..4.
    /// `line_list_marker` and `item_list_marker` keep an empty indent
    /// inside a quote: that is their own interface.
    Item(ListMarker),
}

/// The container prefix of one line (ADR 0086). Line-local: it does not
/// know the lines above, so it cannot tell indented code or a lazy
/// continuation line. It walks the line again on each call and
/// allocates nothing.
#[derive(Debug, Clone, Copy)]
pub struct ContainerPrefix<'a> {
    line: &'a str,
}

/// The container prefix of `line`. `line` holds no `\n`. A `\r` at the end
/// counts as the line end.
pub fn container_prefix(line: &str) -> ContainerPrefix<'_> {
    ContainerPrefix { line }
}

fn skip_blanks(line: &str, from: usize) -> usize {
    from + line.as_bytes()[from..]
        .iter()
        .take_while(|b| matches!(b, b' ' | b'\t'))
        .count()
}

/// The container that starts after `pos`, and the byte where it ends.
fn next_container(line: &str, pos: usize) -> Option<(Container, usize)> {
    let at = skip_blanks(line, pos);
    if line.as_bytes().get(at) == Some(&b'>') {
        let end = match line.as_bytes().get(at + 1) {
            Some(b' ' | b'\t') => at + 2,
            _ => at + 1,
        };
        return Some((Container::Quote(at..end), end));
    }
    let marker = marker_with_indent(line, at, Some(pos))?;
    let end = marker.gap.end;
    Some((Container::Item(marker), end))
}

impl<'a> ContainerPrefix<'a> {
    /// The containers, outermost first.
    pub fn containers(&self) -> impl Iterator<Item = Container> + 'a {
        let line = self.line;
        let mut pos = 0;
        std::iter::from_fn(move || {
            let (container, end) = next_container(line, pos)?;
            pos = end;
            Some(container)
        })
    }

    /// The byte where the content starts: the end of the last container,
    /// or the end of the indent of a line with no container.
    pub fn content_start(&self) -> usize {
        let mut pos = 0;
        while let Some((_, end)) = next_container(self.line, pos) {
            pos = end;
        }
        if pos == 0 {
            skip_blanks(self.line, 0)
        } else {
            pos
        }
    }
}

#[cfg(test)]
mod tests {
    use pulldown_cmark::{Event, Options, Parser, Tag};

    use super::*;
    use crate::note::list_marker::item_list_marker;

    /// A line, its reach, its containers and its content start.
    type Case = (&'static str, bool, &'static [(char, usize)], usize);

    const CASES: &[Case] = include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/container_prefix_cases.rs"
    ));

    fn kinds(line: &str) -> Vec<(char, usize)> {
        container_prefix(line)
            .containers()
            .map(|c| match c {
                Container::Quote(r) => ('q', r.start),
                Container::Item(m) => ('i', m.marker.start),
            })
            .collect()
    }

    #[test]
    fn table_matches_the_rule() {
        for (line, _, containers, content) in CASES {
            assert_eq!(&kinds(line), containers, "containers of {line:?}");
            assert_eq!(
                container_prefix(line).content_start(),
                *content,
                "content start of {line:?}"
            );
        }
    }

    #[test]
    fn standalone_cases_agree_with_pulldown_cmark() {
        for (line, standalone, containers, content) in CASES {
            if !standalone {
                continue;
            }
            for options in [
                Options::empty(),
                Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES,
            ] {
                let events: Vec<_> = Parser::new_ext(line, options).into_offset_iter().collect();
                let mut found = Vec::new();
                let mut last = None;
                for (i, (event, range)) in events.iter().enumerate() {
                    match event {
                        Event::Start(Tag::BlockQuote(_)) => {
                            let at = skip_blanks(line, range.start);
                            found.push(('q', at));
                            last = Some(i);
                        }
                        Event::Start(Tag::Item) => {
                            let m = item_list_marker(line, range.clone())
                                .unwrap_or_else(|| panic!("no marker in {line:?}"));
                            found.push(('i', m.marker.start));
                            last = Some(i);
                        }
                        _ => {}
                    }
                }
                assert_eq!(&found, containers, "containers of {line:?} ({options:?})");
                let Some(last) = last else { continue };
                match events.get(last + 1) {
                    Some((Event::Start(Tag::CodeBlock(_)), _)) | None => {}
                    Some((Event::End(_), _)) => {}
                    Some((_, r)) => {
                        assert_eq!(r.start, *content, "content start of {line:?} ({options:?})")
                    }
                }
            }
        }
    }

    #[test]
    fn indent_of_an_item_runs_from_the_previous_container() {
        let c: Vec<_> = container_prefix(">   - b").containers().collect();
        let Container::Item(m) = &c[1] else { panic!() };
        assert_eq!(m.indent, 2..4);
    }

    #[test]
    fn carriage_return_is_the_line_end() {
        assert_eq!(container_prefix("-\r").content_start(), 1);
        assert_eq!(kinds("> -\r"), vec![('q', 0), ('i', 2)]);
    }
}
