//! An Ask answer saved as a wiki page (CONTEXT.md: **Saved answer**, spec
//! Q25). The app finds the citation markers of the answer; this module
//! turns the answer into a page that follows the wiki rules: the declared
//! required properties, a `sources` list in the source-entry format, and no
//! `[[wikilink]]`.

use std::ops::Range;

use crate::error::VaultError;
use crate::nfs::filename::note_name_from_title;
use crate::nfs::wiki_declaration::{PROP_DESCRIPTION, PROP_SOURCES, PROP_TITLE, PROP_TYPE};
use crate::nfs::VaultPath;
use crate::note::properties::{NoteProperties, YamlNode};
use crate::note::{FrontmatterFormat, PropertyValue};
use crate::wiki::{cut_text, CATALOGUE_DESCRIPTION_CHARS};
use crate::wiki_okf::{okf_link_path, page_title, source_id};
use crate::{NoteVault, VaultAction, WikiDeclaration};

/// The `type` of a page saved from an answer. The declaration has no
/// default type, so the page gets this word, in the style of the group
/// page's `Topic`.
pub(crate) const ANSWER_PAGE_TYPE: &str = "Answer";

/// One citation marker of an answer: where it is, and the note it cites.
/// `source` is `None` for a marker with no note behind it; the page drops
/// that marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerCitation {
    /// The byte range of the marker in the answer.
    pub range: Range<usize>,
    /// The cited note.
    pub source: Option<VaultPath>,
}

/// An answer to save as a wiki page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiAnswer {
    /// The question. It names the page and becomes its `title`.
    pub question: String,
    /// The answer text, with its citation markers.
    pub answer: String,
    /// The citation markers of `answer`, in any order. They must not
    /// overlap.
    pub citations: Vec<AnswerCitation>,
    /// Every note the answer drew on, in rank order, cited or not. Each
    /// note in the sources folder becomes a `sources` entry, and the
    /// `## Sources` section names each one by its title.
    pub sources: Vec<VaultPath>,
}

impl NoteVault {
    /// The create action of a wiki page that holds `answer`. The page lands
    /// in the wiki folder, named from the question with the same name rule
    /// as a saved note. A taken name gets the next free one, as a saved note
    /// does, so it never overwrites a page. The page has `type`
    /// (`ANSWER_PAGE_TYPE`), `title`, `description` (the first sentence of
    /// the answer, cut to the catalogue length) and `sources`, which with the
    /// stamp are every property the default declaration requires. A
    /// required name of the user's own is left for the user, and `wiki
    /// check` names it. Each citation marker
    /// becomes `(source: <title>)`, and each `[[wikilink]]` becomes its
    /// plain text. Only a note in the sources folder becomes a `sources`
    /// entry, as with `cite_source`. Run the action with
    /// [`NoteVault::apply_action`]: that writes the `generated` stamp and
    /// refreshes the wiki index. Without a declaration it gives
    /// `WikiNotDeclared`.
    pub async fn wiki_answer_page(&self, answer: &WikiAnswer) -> Result<VaultAction, VaultError> {
        let declaration = self
            .wiki_declaration()
            .await?
            .ok_or(VaultError::WikiNotDeclared)?;
        let path = self.free_page_path(&declaration, &answer.question).await;
        let mut titles: Vec<(VaultPath, String)> = Vec::new();
        for source in answer
            .sources
            .iter()
            .chain(answer.citations.iter().filter_map(|c| c.source.as_ref()))
        {
            if titles.iter().any(|(p, _)| p.is_like(source)) {
                continue;
            }
            let title = match self.get_note_text(source).await {
                Ok(text) => page_title(&text, source),
                Err(_) => source.get_clean_name(),
            };
            titles.push((source.clone(), title));
        }
        let text = answer_page_text(&declaration, &path, answer, &titles)?;
        Ok(VaultAction::CreateNote {
            path,
            text,
            source: None,
        })
    }

    /// The first free path for a page named from `question` in the wiki
    /// folder. A name that would not make a page (the schema note's, or a
    /// reserved one) counts as taken.
    async fn free_page_path(&self, d: &WikiDeclaration, question: &str) -> VaultPath {
        let mut path = d
            .wiki_path()
            .append(&VaultPath::note_path_from(note_name_from_title(question)));
        for _ in 0..crate::MAX_CONFLICT_ATTEMPTS {
            if d.is_page(&path) && !self.exists(&path).await {
                break;
            }
            path = path.get_name_on_conflict();
        }
        path
    }
}

/// The text of the page at `page`. `titles` holds the title of each cited
/// or listed note.
fn answer_page_text(
    d: &WikiDeclaration,
    page: &VaultPath,
    answer: &WikiAnswer,
    titles: &[(VaultPath, String)],
) -> Result<String, VaultError> {
    let title_of = |path: &VaultPath| {
        titles
            .iter()
            .find(|(p, _)| p.is_like(path))
            .map_or_else(|| path.get_clean_name(), |(_, t)| t.clone())
    };
    let body = unlink_wikilinks(&replace_citations(&answer.answer, &answer.citations, |c| {
        c.source
            .as_ref()
            .map(|s| format!("(source: {})", title_of(s)))
    }));
    let plain = unlink_wikilinks(&replace_citations(
        &answer.answer,
        &answer.citations,
        |_| None,
    ));
    let description = match first_sentence(&plain) {
        Some(sentence) => sentence,
        None => answer.question.trim().to_string(),
    };
    let description = cut_text(&description, CATALOGUE_DESCRIPTION_CHARS);

    let sources = d.sources_path();
    let mut entries: Vec<(VaultPath, String)> = Vec::new();
    let cited = answer.citations.iter().filter_map(|c| c.source.as_ref());
    for source in answer.sources.iter().chain(cited) {
        let source = source.flatten().absolute();
        if !source.is_note()
            || !sources.is_ancestor_of(&source)
            || entries.iter().any(|(p, _)| p.is_like(&source))
        {
            continue;
        }
        let base = source_id(&source);
        let mut id = base.clone();
        let mut n = 2;
        while entries.iter().any(|(_, taken)| *taken == id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        entries.push((source, id));
    }
    let sources_node = YamlNode::List(
        entries
            .iter()
            .map(|(source, id)| {
                YamlNode::Map(vec![
                    (
                        "resource".to_string(),
                        YamlNode::Scalar(okf_link_path(source, page)),
                    ),
                    ("id".to_string(), YamlNode::Scalar(id.clone())),
                ])
            })
            .collect(),
    );

    let error = |key: &str| {
        let key = key.to_string();
        move |e: crate::note::properties::FrontmatterError| VaultError::InvalidProperty {
            key: key.clone(),
            message: e.message().to_string(),
        }
    };
    let mut front = String::new();
    for (key, value) in [
        (PROP_TYPE, ANSWER_PAGE_TYPE.to_string()),
        (PROP_TITLE, answer.question.trim().to_string()),
        (PROP_DESCRIPTION, description),
    ] {
        front = NoteProperties::new(&front, FrontmatterFormat::Yaml)
            .set(key, &PropertyValue::Text(value))
            .map_err(error(key))?;
    }
    front = NoteProperties::new(&front, FrontmatterFormat::Yaml)
        .set_node(PROP_SOURCES, &sources_node)
        .map_err(error(PROP_SOURCES))?;
    // `generated` is the stamp that the create action writes. A required
    // property that the app has no value for (a name of the user's own) is
    // left out: an empty value counts as missing, and a made-up one would
    // hide the finding that asks the user to fill it in.
    let mut text = front;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push('\n');
    text.push_str(body.trim());
    text.push('\n');
    let mut listed: Vec<String> = Vec::new();
    for source in &answer.sources {
        let title = title_of(source);
        if !listed.contains(&title) {
            listed.push(title);
        }
    }
    if !listed.is_empty() {
        text.push_str("\n## Sources\n\n");
        for title in &listed {
            text.push_str(&format!("- {title}\n"));
        }
    }
    Ok(text)
}

/// `text` with each citation marker replaced by what `with` gives for it.
/// `None` drops the marker and one space before it.
fn replace_citations(
    text: &str,
    citations: &[AnswerCitation],
    with: impl Fn(&AnswerCitation) -> Option<String>,
) -> String {
    let mut sorted: Vec<&AnswerCitation> = citations
        .iter()
        .filter(|c| c.range.start <= c.range.end && text.get(c.range.clone()).is_some())
        .collect();
    sorted.sort_by_key(|c| c.range.start);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for citation in sorted {
        if citation.range.start < at {
            continue;
        }
        out.push_str(&text[at..citation.range.start]);
        match with(citation) {
            Some(replacement) => {
                // Two markers side by side read as two notes, not one word.
                if out.ends_with(')') && at == citation.range.start && at > 0 {
                    out.push(' ');
                }
                out.push_str(&replacement);
            }
            None => {
                if out.ends_with(' ') {
                    out.pop();
                }
            }
        }
        at = citation.range.end;
    }
    out.push_str(&text[at..]);
    out
}

/// `text` with each `[[target]]`, `[[target|label]]` and `![[target]]`
/// written as plain text: the label when there is one, else the target
/// without its `#section`. A wiki page must hold no wikilink.
pub(crate) fn unlink_wikilinks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else {
            break;
        };
        let inner = &after[..end];
        if inner.contains('\n') || inner.contains("[[") {
            out.push_str(&rest[..start + 2]);
            rest = after;
            continue;
        }
        let mut before = &rest[..start];
        if let Some(stripped) = before.strip_suffix('!') {
            before = stripped;
        }
        out.push_str(before);
        let shown = match inner.split_once('|') {
            Some((_, label)) => label,
            None => inner.split('#').next().unwrap_or(inner),
        };
        out.push_str(shown.trim());
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// The first sentence of the first line of prose in `text`: headings,
/// list and quote marks, emphasis and code marks left out, spaces
/// collapsed. `None` when the text has no prose.
fn first_sentence(text: &str) -> Option<String> {
    let line = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("```"))
        .find_map(|l| {
            let l = l.trim_start_matches(['>', '-', '*', '+', ' ']);
            let l = match l.split_once(". ") {
                Some((n, rest)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => rest,
                _ => l,
            };
            let l = l.replace("**", "").replace("__", "").replace('`', "");
            let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
            (!l.is_empty()).then_some(l)
        })?;
    let end = line
        .char_indices()
        .find(|&(i, c)| {
            matches!(c, '.' | '!' | '?')
                && line[i + c.len_utf8()..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace)
        })
        .map(|(i, c)| i + c.len_utf8());
    Some(match end {
        Some(end) => line[..end].to_string(),
        None => line,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlink_wikilinks_keeps_the_label_or_the_target() {
        assert_eq!(
            unlink_wikilinks("see [[bees]], [[bees#hive|the hive]] and ![[pic.png]]."),
            "see bees, the hive and pic.png."
        );
        assert_eq!(unlink_wikilinks("no [[ link"), "no [[ link");
    }

    #[test]
    fn first_sentence_skips_headings_and_marks() {
        assert_eq!(
            first_sentence("# Title\n\n- **Bees** dance. To talk.").as_deref(),
            Some("Bees dance.")
        );
        assert_eq!(
            first_sentence("1. Version 2.5 ships soon").as_deref(),
            Some("Version 2.5 ships soon")
        );
        assert_eq!(first_sentence("\n# Only a heading\n"), None);
    }

    #[test]
    fn replace_citations_drops_a_marker_with_no_note() {
        let text = "Bees dance [1][2]. Ants [3].";
        let at = |s: &str| {
            let start = text.find(s).unwrap();
            start..start + s.len()
        };
        let citations = vec![
            AnswerCitation {
                range: at("[1]"),
                source: Some(VaultPath::new("a.md")),
            },
            AnswerCitation {
                range: at("[2]"),
                source: Some(VaultPath::new("b.md")),
            },
            AnswerCitation {
                range: at("[3]"),
                source: None,
            },
        ];
        let out = replace_citations(text, &citations, |c| {
            c.source
                .as_ref()
                .map(|s| format!("({})", s.get_clean_name()))
        });
        assert_eq!(out, "Bees dance (a) (b). Ants.");
    }
}
