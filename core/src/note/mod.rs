pub(crate) mod blocks;
pub(crate) mod collection;
mod container_prefix;
pub(crate) mod content_extractor;
pub(crate) mod facet_counts;
pub(crate) mod facet_view;
pub(crate) mod facets;
mod footnotes;
pub(crate) mod image_embed;
pub(crate) mod link_target;
mod list_marker;
pub(crate) mod properties;
mod property_links;
mod rendered_match;
pub(crate) mod stemming;
mod tag_placement;
pub(crate) mod tasks;
mod walk;

pub use properties::{
    is_list_property_key, property_keys_match, property_search_key, FrontmatterFormat,
    PropertyDateTime, PropertyEntry, PropertyInput, PropertyKind, PropertyValue,
};

// Facets: what a user can pick to narrow a note to the blocks tied to it
// (see `CONTEXT.md`, **Facet**). Pure functions over note text.
pub use blocks::{BlockKind, NoteBlock};
pub use collection::{
    in_view_count_collection, merge_entries, plan_collection, select_collection, NotePlan,
};
pub use facet_counts::{in_view_count, in_view_counts};
pub use facet_view::{
    plan_chunks, reveal, reveal_gap, ChunkPlan, Crumb, Reveal, GAP_SHOW_ALL_MAX, MAX_RANGES,
};
pub use facets::{note_facets, select_blocks, Facet, FacetEntry, FacetKind, NoteFacets};
pub use image_embed::{
    all_image_embeds, allow_host, forget_host, host_listed, host_matches, host_of, normalize_host,
    normalize_image_url, resolve_image_embed, AllowedHosts, FoundEmbed, ImageEmbed,
    RemoteImageEmbed,
};
pub use property_links::{property_link_targets, wikilink_target_spans, wikilink_targets};
pub use tasks::toggle_task;

pub(crate) use link_target::unique_wikilink;
pub use link_target::{markdown_attachment, NoteTarget};
pub(crate) use rendered_match::{rendered_span, RenderedMatch};

use std::fmt::Display;

// Crate-internal whole-note operations (markdown pipeline, link rewriting).
// The note module is the only door to the extractor: nothing outside `note/`
// names `content_extractor` directly.
pub use content_extractor::text_below_frontmatter;
pub(crate) use content_extractor::{process_image_links, replace_note_links};

use crate::nfs::VaultPath;
use crate::note_version::NoteVersion;

/// Scan helpers — live text analysis over editor buffer fragments: link and
/// wikilink spans, exclusion zones (code/frontmatter/links), label tokens,
/// URL classification. The presentation layer uses these to drive WYSIWYG
/// behaviour on text that is *being edited*; whole-note extraction (title,
/// chunks, links) goes through [`NoteDetails`] instead.
pub(crate) mod diacritics;

pub mod scan {
    pub use super::container_prefix::{container_prefix, Container, ContainerPrefix};
    pub use super::content_extractor::{
        frontmatter_lines, heading_display_text, heading_section_range,
        is_inside_code_link_or_frontmatter, is_inside_exclusion_zone, is_remote_url,
        is_tag_at_word_boundary, is_tag_name_char, is_tag_name_separator, link_char_spans,
        link_target_filename, split_link_fragment, tag_name_end, target_looks_like_image,
        url_with_allowed_scheme, wikilink_char_spans, ExclusionZones, FrontmatterLines, LinkSpan,
        LinkSpanKind,
    };
    pub use super::footnotes::{
        footnote_definition_span, footnote_label_key, footnote_marker_spans, FootnoteDefinition,
        FootnoteIndex, FootnoteMarker, FootnoteSpan, Footnotes,
    };
    pub use super::list_marker::{item_list_marker, line_list_marker, ListMarker, MarkerKind};
    pub use super::tag_placement::{PlacedTags, TagPlacement};

    /// A label token detected in note text, with byte-offset range and the
    /// label name (without leading `#`).
    #[derive(Debug, Clone, Copy)]
    pub struct LabelMatch<'a> {
        /// Byte offset of the leading `#` (inclusive).
        pub byte_start: usize,
        /// Byte offset just past the last label character (exclusive).
        pub byte_end: usize,
        /// The label name without the leading `#`.
        pub name: &'a str,
    }

    /// Yields every label token in `text` that satisfies the label rules:
    /// matches the label character set AND is preceded by a non-label
    /// character (or the start of input). Code-span / HTML / link-span
    /// exclusion is the caller's responsibility because those concerns are
    /// context-specific.
    pub fn label_matches(text: &str) -> impl Iterator<Item = LabelMatch<'_>> + '_ {
        super::content_extractor::label_matches_inner(text)
    }
}

/// Returns the deduplicated lowercase label names extracted from `text`
/// by the note walk the indexer reads (skips frontmatter, code, HTML, link
/// text and wikilinks; applies word-boundary on both sides of the match).
pub fn extract_labels(text: &str) -> Vec<String> {
    walk::walk(text).tag_names()
}

/// Whether `label` can be written as an inline `#label` hashtag that reads
/// back as exactly this label. Frontmatter `tags` can hold labels that
/// cannot: a label with a space (`big project`), or with a doubled or
/// trailing `-` or `/` (`a//b`, `a-`). Those are searched with
/// `#"big project"` and cannot be typed into a note as a hashtag.
///
/// ```
/// use kimun_core::note::is_hashtag_label;
/// assert!(is_hashtag_label("rust_2024"));
/// assert!(is_hashtag_label("my-tag"));
/// assert!(is_hashtag_label("sub/tag"));
/// assert!(is_hashtag_label("café"));
/// assert!(!is_hashtag_label("a-"));
/// assert!(!is_hashtag_label("a//b"));
/// assert!(!is_hashtag_label("big project"));
/// ```
pub fn is_hashtag_label(label: &str) -> bool {
    let tag = format!("#{label}");
    let mut found = scan::label_matches(&tag);
    matches!(found.next(), Some(m) if m.byte_start == 0 && m.byte_end == tag.len())
        && found.next().is_none()
}

/// Every label a note carries, exactly as the index records them: its inline
/// `#hashtags` (see [`extract_labels`]) plus the items of its frontmatter
/// `tags` property, in either frontmatter format. Lowercased, deduplicated,
/// sorted.
///
/// ```
/// let text = "+++\ntags = [\"Project\", \"q1\"]\n+++\nNotes #q1 #draft";
/// assert_eq!(kimun_core::note::note_tags(text), ["draft", "project", "q1"]);
/// ```
pub fn note_tags(text: &str) -> Vec<String> {
    tags_with(
        walk::walk(text).tag_names(),
        &NoteDetails::property_set_of(text),
    )
}

/// `labels` (a note's inline hashtags) plus the `tags` of its already-parsed
/// frontmatter, sorted and distinct.
fn tags_with(labels: Vec<String>, frontmatter: &properties::PropertySet) -> Vec<String> {
    let mut tags: std::collections::BTreeSet<String> = labels.into_iter().collect();
    tags.extend(frontmatter.tags());
    tags.into_iter().collect()
}

/// Every link target of a note in document order, **as written** — wikilink
/// targets whose note is a valid vault path (a `#section` or `^block` kept:
/// `note#section`), markdown and image destinations that are a URL or a
/// valid vault path (a `#section` kept), autolinks — frontmatter and code
/// skipped (a wikilink in an indented code block is still listed). A
/// destination that links nowhere (`[t]([[b]])`, `[x](a|b.md)`) is not
/// listed: the same links every other view lists.
///
/// These are strings, not resolved vault paths: vault targets and URLs side
/// by side, relative paths unresolved, wikilinks without the note extension.
/// For the notes a link resolves to, build a [`VaultPath`] from the target
/// (e.g. [`VaultPath::note_path_from`] and [`VaultPath::resolve_link_in_note`])
/// or read the note's links from the index.
///
/// ```
/// let text = "[[Plan#Goals|goals]] [doc](../doc.md) <https://x.y>";
/// assert_eq!(
///     kimun_core::note::note_link_targets(text),
///     ["Plan#Goals", "../doc.md", "https://x.y"]
/// );
/// ```
pub fn note_link_targets(text: &str) -> Vec<String> {
    walk::walk(text).link_targets()
}

/// A heading of a note: its level (1–6), display text and line.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct NoteHeading {
    /// 1 for `#`, up to 6.
    pub level: u8,
    /// The heading's text, rendered as a content chunk's breadcrumb renders
    /// it: inline markup to plain text, wikilinks collapsed to their text,
    /// hashtag markers dropped.
    pub text: String,
    /// 0-based line of the heading in the note text, frontmatter included.
    pub line: usize,
}

/// What a note's own text declares about it, read in one pass over its
/// frontmatter and one walk over the note: its labels (as [`note_tags`]),
/// its frontmatter properties, its headings and its link targets (as
/// [`note_link_targets`]; frontmatter and code skipped).
///
/// ```
/// let text = "---\n# a comment, not a heading\nstatus: done\n---\n# Title\n```\n# code\n```\n#todo [[other]]";
/// let meta = kimun_core::note::NoteMetadata::of(text);
/// assert_eq!(meta.tags, ["todo"]);
/// assert_eq!(meta.properties.len(), 1);
/// assert_eq!(meta.headings.len(), 1);
/// assert_eq!(meta.headings[0].text, "Title");
/// assert_eq!(meta.links, ["other"]);
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct NoteMetadata {
    /// Inline `#hashtags` plus frontmatter `tags`, lowercased, sorted, distinct.
    pub tags: Vec<String>,
    /// Frontmatter properties in the note's order, a key with no usable
    /// value included with `None` (see [`PropertyEntry`]).
    pub properties: Vec<PropertyEntry>,
    /// Headings in order.
    pub headings: Vec<NoteHeading>,
    /// Link targets in document order, as written — strings mixing vault
    /// targets and URLs, not resolved vault paths; see [`note_link_targets`].
    pub links: Vec<String>,
}

impl NoteMetadata {
    /// Reads a note body's metadata.
    pub fn of(text: &str) -> Self {
        let frontmatter = NoteDetails::property_set_of(text);
        let walked = walk::walk(text);
        Self {
            tags: tags_with(walked.tag_names(), &frontmatter),
            properties: frontmatter.into_entries(),
            headings: walked.headings(text),
            links: walked.link_targets(),
        }
    }
}

/// A note body's headings in order — frontmatter and `#` lines inside code
/// skipped, a heading with an empty section included. The one heading source:
/// the CLI, the OUTLINE and its jump all read headings here, through the same
/// walk the content chunks' breadcrumbs come from.
pub fn note_headings(text: &str) -> Vec<NoteHeading> {
    walk::walk(text).headings(text)
}

/// A note's vault path paired with its raw, unprocessed text.
///
/// This is the entry point for whole-note content extraction: title, hash,
/// heading chunks, and links are all derived on demand from [`raw_text`] via
/// the methods below — nothing is precomputed or cached here. The struct
/// performs no I/O; the caller is responsible for loading the text.
///
/// [`raw_text`]: Self::raw_text
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct NoteDetails {
    /// Vault-internal path of the note, flattened on construction.
    pub path: VaultPath,
    /// The note's verbatim Markdown source, including any frontmatter.
    pub raw_text: String,
}

impl Display for NoteDetails {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "Path: {}, Content: {}", self.path, self.raw_text)
    }
}

/// The one door to whole-note extraction. The borrowed-text associated
/// functions (`*_of`) exist for bulk paths (indexing) that hold many notes'
/// text as `&str` and must not clone it; the `get_*` methods are the same
/// operations over this note's owned text.
impl NoteDetails {
    /// Builds a [`NoteDetails`] from a vault path and the note's raw text.
    ///
    /// The path is flattened (`.`/`..` segments resolved) on the way in; the
    /// text is copied into the owned [`raw_text`] field unchanged.
    ///
    /// [`raw_text`]: Self::raw_text
    pub fn new<S: AsRef<str>>(note_path: &VaultPath, text: S) -> Self {
        Self {
            path: note_path.flatten(),
            raw_text: text.as_ref().to_owned(),
        }
    }

    /// Title of a note body, without constructing a `NoteDetails`.
    pub fn get_title_from_text<S: AsRef<str>>(text: S) -> String {
        content_extractor::extract_title(text)
    }

    /// Indexable content data (title + hash) of a note body, without
    /// constructing a `NoteDetails`.
    pub fn content_data_of<S: AsRef<str>>(text: S) -> NoteContentData {
        content_extractor::get_content_data(text)
    }

    /// Everything the index stores from a note body at `path` — content data
    /// (title + hash), heading chunks and links — from one walk, without
    /// constructing a `NoteDetails`. The same as [`Self::content_data_of`]
    /// plus [`Self::chunks_and_links_of`].
    pub fn index_data_of<S: AsRef<str>>(
        path: &VaultPath,
        text: S,
    ) -> (NoteContentData, Vec<ContentChunk>, Vec<NoteLink>) {
        content_extractor::get_index_data(path, text)
    }

    /// Heading-chunked content of a note body, without constructing a
    /// `NoteDetails`.
    pub fn content_chunks_of<S: AsRef<str>>(text: S) -> Vec<ContentChunk> {
        content_extractor::get_content_chunks(text)
    }

    /// Heading chunks plus every link (note links, attachments, images,
    /// URLs, hashtags) of a note body at `path`, without constructing a
    /// `NoteDetails`.
    pub fn chunks_and_links_of<S: AsRef<str>>(
        path: &VaultPath,
        text: S,
    ) -> (Vec<ContentChunk>, Vec<NoteLink>) {
        content_extractor::get_chunks_and_links(path, text)
    }

    /// Frontmatter properties of a note body (see [`PropertyEntry`]), without
    /// constructing a `NoteDetails`. Keys as written, in file order, a key
    /// with no usable value (YAML `due:`) included with `None`; a malformed
    /// block yields none.
    pub fn properties_of<S: AsRef<str>>(text: S) -> Vec<PropertyEntry> {
        Self::property_set_of(text).into_entries()
    }

    /// Everything a note body's frontmatter declares — keys with or without a
    /// usable value, typed values and `tags` labels — for the index.
    pub(crate) fn property_set_of<S: AsRef<str>>(text: S) -> properties::PropertySet {
        properties::NoteProperties::new(text.as_ref(), FrontmatterFormat::default()).property_set()
    }

    /// Title of this note (first non-empty line of the body, frontmatter
    /// skipped).
    pub fn get_title(&self) -> String {
        Self::get_title_from_text(&self.raw_text)
    }

    /// Indexable content data (title + content hash) of this note.
    pub fn get_content_data(&self) -> NoteContentData {
        Self::content_data_of(&self.raw_text)
    }

    /// Heading-chunked content of this note, one [`ContentChunk`] per
    /// heading section.
    pub fn get_content_chunks(&self) -> Vec<ContentChunk> {
        Self::content_chunks_of(&self.raw_text)
    }

    /// Heading chunks plus every link (note links, attachments, images,
    /// URLs, hashtags) of this note, resolved against its own [`path`].
    ///
    /// [`path`]: Self::path
    pub fn get_chunks_and_links(&self) -> (Vec<ContentChunk>, Vec<NoteLink>) {
        Self::chunks_and_links_of(&self.path, &self.raw_text)
    }

    /// Frontmatter properties of this note; see [`Self::properties_of`].
    pub fn get_properties(&self) -> Vec<PropertyEntry> {
        Self::properties_of(&self.raw_text)
    }

    /// Rendered Markdown of this note plus its extracted links: wikilinks
    /// become standard Markdown links, note links resolve to vault-relative
    /// absolute paths, hashtags become `[#tag](#tag)` links.
    pub fn get_markdown_and_links(&self) -> (String, Vec<NoteLink>) {
        content_extractor::get_markdown_and_links(&self.path, &self.raw_text)
    }
}

/// A note's rendered Markdown together with the links extracted from it.
///
/// The text is the result of the link-rewriting pipeline (wikilinks turned
/// into standard Markdown links, hashtags into anchor links), so it is ready
/// to hand to a Markdown renderer while [`links`] drives navigation.
///
/// [`links`]: Self::links
#[derive(Clone, Debug, PartialEq)]
pub struct MarkdownNote {
    /// The rewritten Markdown source.
    pub text: String,
    /// Every link discovered in the note, in document order.
    pub links: Vec<NoteLink>,
}

/// NoteContentData contains the basic extracted data from the note
/// for comparison and search in the DB, it is expensive to get
/// so it is not a good idea to calculate it every time the content
/// has changed, but better lazy get it when needed and cache it somewhere
/// (like the DB) for search and access.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct NoteContentData {
    /// The note's title (first non-empty body line, frontmatter skipped).
    pub title: String,
    /// XxHash64 digest of the note's full text, used to detect content
    /// changes cheaply during indexing.
    pub hash: u64,
}

impl NoteContentData {
    /// Builds a [`NoteContentData`] from a precomputed title and content
    /// hash.
    pub fn new(title: String, hash: u64) -> Self {
        Self { title, hash }
    }

    /// The [`NoteVersion`] of the text this data describes.
    pub fn version(&self) -> NoteVersion {
        NoteVersion::from_hash(self.hash)
    }
}

impl Display for NoteContentData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Title: {}, Hash: {}", self.title, self.hash,)
    }
}

/// Separator used to flatten the heading hierarchy of a chunk into the single
/// `breadcrumb` string stored in the FTS column and in memory.
///
/// Uses ASCII Unit Separator (U+001F) so heading text containing visible
/// punctuation — including `>`, `/`, `|`, `:` — round-trips correctly through
/// `breadcrumb_parts()` / `breadcrumb_last()`. Not the `>` used as the search
/// query operator in `index::search_terms`.
pub const BREADCRUMB_SEP: &str = "\x1f";

/// A single heading section of a note: the text under one heading, tagged
/// with the heading hierarchy that leads to it.
///
/// Chunks are the unit of full-text search. The [`breadcrumb`] flattens the
/// nested heading path into one string (joined with [`BREADCRUMB_SEP`]); use
/// [`breadcrumb_parts`] / [`breadcrumb_last`] to read it back as segments.
///
/// [`breadcrumb`]: Self::breadcrumb
/// [`breadcrumb_parts`]: Self::breadcrumb_parts
/// [`breadcrumb_last`]: Self::breadcrumb_last
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentChunk {
    /// Heading hierarchy leading to this chunk, from outermost to innermost,
    /// joined with [`BREADCRUMB_SEP`]. Empty when the chunk has no heading.
    pub breadcrumb: String,
    /// The chunk's body text (the content under its innermost heading).
    pub text: String,
}

impl ContentChunk {
    /// Raw breadcrumb string, with segments joined by [`BREADCRUMB_SEP`].
    pub fn get_breadcrumb(&self) -> &str {
        &self.breadcrumb
    }

    /// Iterator over the heading components from outermost to innermost.
    /// Empty breadcrumb yields no items.
    pub fn breadcrumb_parts(&self) -> impl Iterator<Item = &str> {
        self.breadcrumb
            .split(BREADCRUMB_SEP)
            .filter(|s| !s.is_empty())
    }

    /// Last (innermost) heading in the breadcrumb, if any. O(last-segment-len)
    /// — scans backward from the end, short-circuiting at the first separator.
    pub fn breadcrumb_last(&self) -> Option<&str> {
        self.breadcrumb
            .rsplit(BREADCRUMB_SEP)
            .find(|s| !s.is_empty())
    }

    /// The chunk's body text.
    pub fn get_text(&self) -> &str {
        &self.text
    }

    /// Whether the chunk is in the section `wanted` that a caller wrote. The
    /// match ignores case, surrounding spaces and leading `#` marks. A bare
    /// heading name matches that heading at any depth of the chunk's path. A
    /// path such as `A > B` matches a chunk whose path starts with those
    /// headings, so the subsections of `B` come with it. The parts of a path
    /// are split as [`section_path_parts`] splits them. The agent's `read`
    /// and the MCP `get_chunks` both use this rule.
    pub fn is_in_section(&self, wanted: &str) -> bool {
        let headings: Vec<String> = self.breadcrumb_parts().map(section_part_key).collect();
        // A heading that holds a separator itself, such as `A > B`.
        let whole = section_part_key(wanted);
        if !whole.is_empty() && headings.contains(&whole) {
            return true;
        }
        match section_path_parts(wanted).as_slice() {
            [] => false,
            [name] => headings.contains(name),
            path => headings.starts_with(path),
        }
    }
}

/// Whether `c` splits the parts of a section path a caller wrote: `>` as the
/// MCP listing prints paths, `›` as the agent prints them, and
/// [`BREADCRUMB_SEP`]. Never `/`: a heading can hold one (`Q3/Q4 plan`).
fn is_section_separator(c: char) -> bool {
    c == '>' || c == '\u{203a}' || BREADCRUMB_SEP.contains(c)
}

/// One heading of a section path in match form: trimmed, without leading
/// `#` marks, lowercased.
fn section_part_key(part: &str) -> String {
    part.trim().trim_start_matches('#').trim().to_lowercase()
}

/// The headings of a section path a caller wrote, in match form (trimmed,
/// without leading `#` marks, lowercased), empty parts left out. Two paths
/// with the same parts name the same section.
pub fn section_path_parts(wanted: &str) -> Vec<String> {
    wanted
        .split(is_section_separator)
        .map(section_part_key)
        .filter(|p| !p.is_empty())
        .collect()
}

/// Classification of a link found in a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkType {
    /// A link to another note in the vault: the note it names
    /// ([`NoteTarget::Name`], a wikilink) or its exact path
    /// ([`NoteTarget::Path`], a markdown link). Ask [`NoteTarget::matches`]
    /// whether it points at a given note.
    Note(NoteTarget),
    /// A link to a non-note vault file (e.g. a PDF), by its resolved path.
    Attachment(VaultPath),
    /// Image link with its resolved path.
    /// For vault images: absolute OS path (e.g. `/home/user/vault/images/photo.png`).
    /// For external images: the original URL.
    Image(String),
    /// An external link to a remote `http`/`https` URL.
    Url,
    /// A `#hashtag` label.
    Hashtag,
}

/// A link extracted from a note: its [`LinkType`] classification, the display
/// text, and the original (uncleaned) link target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteLink {
    /// What kind of link this is, with any resolved target.
    pub ltype: LinkType,
    /// The link's display text (alt text for images, tag name for hashtags).
    pub text: String,
    /// The link target exactly as written in the note, without any cleanup:
    /// it may contain invalid characters or uppercase letters, a `#section`
    /// or `^block` (for note links these are normalized only in the
    /// [`NoteTarget`]).
    pub raw_link: String,
}

impl NoteLink {
    /// Builds a [`LinkType::Note`] link to `target` with the given display
    /// `text`; `raw_link` is the target as written in the note.
    pub fn note<S: AsRef<str>, R: AsRef<str>>(target: NoteTarget, text: S, raw_link: R) -> Self {
        Self {
            ltype: LinkType::Note(target),
            text: text.as_ref().to_string(),
            raw_link: raw_link.as_ref().to_string(),
        }
    }
    /// Builds a [`LinkType::Attachment`] link to the non-note vault file at
    /// `path`, with the given display `text`; `raw_link` is the destination
    /// as written in the note.
    pub fn attachment<S: AsRef<str>, R: AsRef<str>>(
        path: &VaultPath,
        text: S,
        raw_link: R,
    ) -> Self {
        Self {
            ltype: LinkType::Attachment(path.to_owned()),
            text: text.as_ref().to_string(),
            raw_link: raw_link.as_ref().to_string(),
        }
    }
    /// Builds a [`LinkType::Url`] link to a remote `url` with the given
    /// display `text`.
    pub fn url<S: AsRef<str>, T: AsRef<str>>(url: S, text: T) -> Self {
        Self {
            ltype: LinkType::Url,
            text: text.as_ref().to_string(),
            raw_link: url.as_ref().to_string(),
        }
    }
    /// Builds a [`LinkType::Hashtag`] link from a bare tag name (no leading
    /// `#`). The display text is the tag name and `raw_link` is the tag with
    /// a `#` prefix restored.
    ///
    /// ```
    /// use kimun_core::note::{LinkType, NoteLink};
    ///
    /// let link = NoteLink::hashtag("rust");
    /// assert_eq!(link.ltype, LinkType::Hashtag);
    /// assert_eq!(link.text, "rust");
    /// assert_eq!(link.raw_link, "#rust");
    /// ```
    pub fn hashtag<S: AsRef<str>>(tag: S) -> Self {
        let tag_text = tag.as_ref().to_string();
        Self {
            ltype: LinkType::Hashtag,
            text: tag_text.clone(),
            raw_link: format!("#{}", tag_text),
        }
    }
    /// Image link.
    /// `resolved_path`: absolute OS path for vault images, original URL for external images.
    /// `alt_text`: the alt text from the markdown `![alt_text](...)`.
    /// `raw_link`: the original path/URL as written in the note.
    pub fn image<S: AsRef<str>, T: AsRef<str>, U: AsRef<str>>(
        resolved_path: S,
        alt_text: T,
        raw_link: U,
    ) -> Self {
        Self {
            ltype: LinkType::Image(resolved_path.as_ref().to_string()),
            text: alt_text.as_ref().to_string(),
            raw_link: raw_link.as_ref().to_string(),
        }
    }
}

#[cfg(test)]
mod section_tests {
    use super::*;

    fn chunk(headings: &[&str]) -> ContentChunk {
        ContentChunk {
            breadcrumb: headings.join(BREADCRUMB_SEP),
            text: "text".to_string(),
        }
    }

    #[test]
    fn a_bare_name_matches_a_heading_at_any_depth() {
        let alpha = chunk(&["Title", "Alpha"]);
        assert!(alpha.is_in_section("Title"));
        assert!(alpha.is_in_section("  aLPHA "));
        assert!(alpha.is_in_section("## Alpha"));
        assert!(!alpha.is_in_section("Beta"));
        assert!(!alpha.is_in_section(""));
    }

    #[test]
    fn a_path_matches_from_the_top_and_takes_the_subsections() {
        let child = chunk(&["Title", "Alpha", "Alpha child"]);
        assert!(child.is_in_section("Title > Alpha"));
        assert!(child.is_in_section("title>ALPHA>alpha child"));
        assert!(child.is_in_section("Title \u{203a} Alpha"));
        assert!(!child.is_in_section("Alpha > Alpha child"));
        assert!(!child.is_in_section("Title > Beta"));
    }

    #[test]
    fn a_heading_that_holds_a_separator_matches_whole() {
        let odd = chunk(&["Title", "A > B"]);
        assert!(odd.is_in_section("a > b"));
        let slash = chunk(&["Q3/Q4 plan"]);
        assert!(slash.is_in_section("q3/q4 plan"));
    }

    #[test]
    fn section_path_parts_ignore_the_separator_spelling() {
        assert_eq!(
            section_path_parts("# Title \u{203a} Alpha"),
            section_path_parts("title>alpha")
        );
        assert!(section_path_parts(" > ").is_empty());
    }
}
