//! Wiki mode: public types and pure helpers. The vault operations live in
//! `vault_wiki.rs`.

use crate::nfs;
use crate::nfs::wiki_declaration::{
    DEFAULT_REQUIRED_PROPERTIES, PROP_SOURCES, PROP_SUMMARY, PROP_TYPE, PROP_UPDATED,
};
use crate::nfs::VaultPath;
use crate::note::{text_below_frontmatter, PropertyValue};
use crate::WikiDeclaration;

/// The hash of a note's body: the text below the frontmatter block, with LF
/// line endings, as 16 lower-case hex digits. The frontmatter is left out so
/// that writing a property such as `content_hash` does not change the hash.
pub(crate) fn body_hash(text: &str) -> String {
    let text = nfs::to_lf(text);
    format!("{:016x}", nfs::hash_text(text_below_frontmatter(&text)))
}

/// A web page, or other text, to save as a source note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveSourceRequest {
    /// Where the text came from. It is stored as `source_url`.
    pub url: String,
    /// The title of the source. When `None`, the host of the URL is used.
    pub title: Option<String>,
    /// The kind of content, such as `text/markdown`. It is stored as
    /// `content_type`.
    pub content_type: String,
    /// The text of the source, as Markdown.
    pub markdown: String,
}

/// A web page to save as a plain note. Unlike a [`SaveSourceRequest`], it
/// needs no wiki declaration and gets no stamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveClipRequest {
    /// Where the text came from. It is stored as `source_url`.
    pub url: String,
    /// The title of the page. When `None`, the host of the URL is used.
    pub title: Option<String>,
    /// The text of the page, as Markdown.
    pub markdown: String,
}

/// The longest slug, in characters.
const SLUG_MAX_CHARS: usize = 60;

/// The slug used when a title and its fallback both give nothing.
const SLUG_DEFAULT: &str = "source";

/// A note name made from `title`. It lower-cases the title and keeps the
/// letters and digits of any script. Every other run of characters becomes one
/// `-`, and `-` is trimmed at both ends. The result has at most 60 characters.
/// When it is empty, the same is done with `fallback`. When that is empty too,
/// the result is `source`.
pub fn source_slug(title: &str, fallback: &str) -> String {
    let slug = clean_slug(title);
    if !slug.is_empty() {
        return slug;
    }
    let slug = clean_slug(fallback);
    if !slug.is_empty() {
        return slug;
    }
    SLUG_DEFAULT.to_string()
}

fn clean_slug(text: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for c in text.to_lowercase().chars() {
        if c.is_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(c);
        } else {
            pending_dash = true;
        }
    }
    let cut: String = out.chars().take(SLUG_MAX_CHARS).collect();
    cut.trim_matches('-').to_string()
}

/// The property that holds the address a note was clipped from.
pub(crate) const SOURCE_URL: &str = "source_url";

/// The title for a clip: the page title when it has letters, else the host of
/// the address, else `default`.
pub(crate) fn clip_title(title: Option<&str>, url: &str, default: &str) -> String {
    title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .or_else(|| url_host(url))
        .unwrap_or_else(|| default.to_string())
}

/// The body of a clip: `markdown` with LF line ends, under a heading from
/// `title` unless it already starts with one.
pub(crate) fn with_heading(markdown: &str, title: &str) -> String {
    let markdown = crate::nfs::to_lf(markdown);
    if markdown.starts_with("# ") || markdown.starts_with("#\t") {
        markdown
    } else {
        format!("# {title}\n\n{markdown}")
    }
}

/// The host of `url`, or `None` when it does not parse or has no host.
pub(crate) fn url_host(url: &str) -> Option<String> {
    url::Url::parse(url.trim())
        .ok()?
        .host_str()
        .map(str::to_string)
}

/// What `wiki stamp` changed.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct StampReport {
    /// The sources that got a `content_hash`, sorted by path.
    pub stamped: Vec<VaultPath>,
    /// The sources that stamp could not change, sorted by path.
    pub skipped: Vec<SkippedSource>,
}

/// A source that `wiki stamp` left alone because it could not stamp it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SkippedSource {
    /// The source.
    pub path: VaultPath,
    /// Why stamp left it alone, in plain words.
    pub reason: String,
}

/// The group page of a wiki group folder: the note in `folder` with the
/// folder's name, `<folder>/<name>`.
pub fn group_page_path(folder: &VaultPath) -> VaultPath {
    folder.append(&VaultPath::note_path_from(folder.get_name()))
}

/// Where a regroup moves `page` into `folder`: the same name, inside `folder`.
pub fn regroup_target(folder: &VaultPath, page: &VaultPath) -> VaultPath {
    folder.append(&VaultPath::new(page.get_name()))
}

/// Where a split moves its old group page: the same name, one folder up, at
/// the top of the wiki.
pub fn split_parent_target(group_page: &VaultPath) -> VaultPath {
    let (folder, _) = group_page.get_parent_path();
    regroup_target(&folder.get_parent_path().0, group_page)
}

/// The most pages a catalogue lists before it turns into an overview.
pub const CATALOGUE_CAP: usize = 200;
/// The most characters of a summary in the catalogue. A longer summary is cut
/// and ends with `...`.
pub const CATALOGUE_SUMMARY_CHARS: usize = 200;
/// How many page titles an overview shows for a group with no summary.
pub const OVERVIEW_SAMPLE_TITLES: usize = 5;

/// One page in the wiki catalogue.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CatalogueEntry {
    /// The page's path.
    pub path: VaultPath,
    /// The folder of the page's group. The wiki folder stands for the top
    /// group.
    pub group: VaultPath,
    /// The page's title.
    pub title: String,
    /// The `summary` property, when it is text.
    pub summary: Option<String>,
    /// The `type` property, when it is text.
    pub page_type: Option<String>,
}

/// The wiki pages, sorted by path and capped.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct Catalogue {
    /// The first pages, up to the cap.
    pub entries: Vec<CatalogueEntry>,
    /// How many pages the wiki has, before the cap.
    pub total: usize,
}

/// One group of the wiki overview: a folder directly under the wiki folder,
/// or the wiki folder itself for the pages at the top.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CatalogueGroup {
    /// The group's folder. The wiki folder stands for the top group.
    pub folder: VaultPath,
    /// The group page, `<folder>/<name>`, when the group has one.
    pub group_page: Option<VaultPath>,
    /// The group page's `summary`, when it is text.
    pub summary: Option<String>,
    /// How many pages the group has, at any depth. The group page is not
    /// counted.
    pub pages: usize,
    /// The titles of the first pages. Empty when `summary` is set.
    pub sample_titles: Vec<String>,
}

/// What `wiki_catalogue` gives: a list of pages, or an overview of the groups
/// when the whole wiki is too big to list.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "view", rename_all = "snake_case")]
pub enum CatalogueView {
    /// The pages, up to the limit.
    Pages(Catalogue),
    /// The groups, sorted by folder with the top group first.
    Overview {
        /// One entry per group that has a page.
        groups: Vec<CatalogueGroup>,
        /// How many pages the wiki has. It counts the group pages too.
        total: usize,
    },
}

/// Options for `wiki init`. A folder left as `None` takes its default.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WikiInitOptions {
    /// The folder of raw source notes.
    pub sources: Option<VaultPath>,
    /// The folder of wiki notes.
    pub wiki: Option<VaultPath>,
}

/// One thing `wiki init` looked at.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WikiInitEntry {
    /// What it was, such as `.kimun/wiki.toml`, `folder /sources` or
    /// `note /wiki/schema.md`.
    pub what: String,
    /// True when init made it. False when it was already there.
    pub created: bool,
}

/// What `wiki init` did, in the order it did it.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct WikiInitReport {
    /// One entry per file, folder or note.
    pub entries: Vec<WikiInitEntry>,
}

/// A rule of `wiki check`. Findings sort in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WikiRule {
    /// No other note links to the note.
    Orphan,
    /// A note link points to no note.
    UnresolvedLink,
    /// A note link matches several notes.
    AmbiguousLink,
    /// A wiki page lacks a required property.
    MissingProperty,
    /// An item of a page's `sources` property is no note link, or names no
    /// note.
    MissingSource,
    /// A source's text no longer matches its `content_hash`.
    SourceModified,
    /// A page's `updated` date is before the `ingested_at` date of a source
    /// it cites.
    StalePage,
    /// A source has no `content_hash`, so it has no baseline.
    Unstamped,
    /// A catalogue group holds more pages than the overview can list.
    CatalogueTooLarge,
    /// A page summary is longer than the catalogue shows.
    LongSummary,
    /// A wiki folder has no group page, or a group page has no summary.
    MissingGroupPage,
}

impl WikiRule {
    /// The name of the rule in `wiki check` output and in JSON. It is the
    /// `snake_case` name that serde writes, and a test keeps the two equal.
    pub fn as_str(self) -> &'static str {
        match self {
            WikiRule::Orphan => "orphan",
            WikiRule::UnresolvedLink => "unresolved_link",
            WikiRule::AmbiguousLink => "ambiguous_link",
            WikiRule::MissingProperty => "missing_property",
            WikiRule::MissingSource => "missing_source",
            WikiRule::SourceModified => "source_modified",
            WikiRule::StalePage => "stale_page",
            WikiRule::Unstamped => "unstamped",
            WikiRule::CatalogueTooLarge => "catalogue_too_large",
            WikiRule::LongSummary => "long_summary",
            WikiRule::MissingGroupPage => "missing_group_page",
        }
    }

    /// How serious a finding of this rule is.
    pub(crate) fn severity(self) -> Severity {
        match self {
            WikiRule::Unstamped
            | WikiRule::CatalogueTooLarge
            | WikiRule::LongSummary
            | WikiRule::MissingGroupPage => Severity::Info,
            _ => Severity::Problem,
        }
    }
}

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Something to fix.
    Problem,
    /// Something to know about. It is not a problem.
    Info,
}

impl Severity {
    /// The name of the severity in `wiki check` output and in JSON. It is the
    /// `snake_case` name that serde writes, and a test keeps the two equal.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Problem => "problem",
            Severity::Info => "info",
        }
    }
}

/// One thing `wiki check` found.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WikiFinding {
    /// The rule that found it.
    pub rule: WikiRule,
    /// How serious it is.
    pub severity: Severity,
    /// The note at fault.
    pub path: VaultPath,
    /// What is wrong, in plain words.
    pub message: String,
}

/// What `wiki check` found.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct WikiReport {
    /// True when the vault has a wiki declaration.
    pub declared: bool,
    /// How many notes the rules looked at.
    pub notes_checked: usize,
    /// The findings, sorted by rule and then by path.
    pub findings: Vec<WikiFinding>,
}

impl WikiReport {
    /// The number of findings that are problems. Info findings do not count.
    pub fn problems(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Problem)
            .count()
    }
}

/// True when a page last updated on `page_updated` is older than a source
/// ingested on `source_ingested`. It compares the date parts of `Date` and
/// `DateTime` values. The same day is not stale. Any other value type gives
/// false.
pub(crate) fn is_stale(page_updated: &PropertyValue, source_ingested: &PropertyValue) -> bool {
    match (date_part(page_updated), date_part(source_ingested)) {
        (Some(page), Some(source)) => page < source,
        _ => false,
    }
}

fn date_part(value: &PropertyValue) -> Option<chrono::NaiveDate> {
    match value {
        PropertyValue::Date(d) => Some(*d),
        PropertyValue::DateTime(dt) => Some(dt.naive_local().date()),
        _ => None,
    }
}

/// The example line and the bullet for a property that has its own text.
fn known_property(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        PROP_SUMMARY => Some((
            "summary: One sentence that says what the page is about.",
            "- `summary` is one short sentence.",
        )),
        PROP_SOURCES => Some((
            "sources: [\"[[a-source]]\", \"[[another-source]]\"]",
            "- `sources` lists the source notes the page draws on. Quote every wikilink in a property, as in the example.",
        )),
        PROP_UPDATED => Some((
            "updated: 2026-01-31",
            "- `updated` is the date of the last change.",
        )),
        PROP_TYPE => Some((
            "type: concept",
            "- `type` says what kind of page it is, such as `concept`, `person` or `topic`.",
        )),
        _ => None,
    }
}

/// The frontmatter example lines and the bullet list of the "Page format"
/// section. Required names come first, in order. `type` follows as optional
/// unless it is required.
fn page_format_parts(required: &[String]) -> (String, String) {
    let mut example = String::new();
    let mut bullets = Vec::new();
    for name in required {
        match known_property(name) {
            Some((line, bullet)) => {
                example.push_str(line);
                bullets.push(bullet.to_string());
            }
            None => {
                example.push_str(&format!("{name}: <value>"));
                bullets.push(format!("- `{name}` is required on every page."));
            }
        }
        example.push('\n');
    }
    if !required.iter().any(|n| n == PROP_TYPE) {
        let (line, bullet) = known_property(PROP_TYPE).expect("type is known");
        example.push_str(line);
        example.push('\n');
        // The default list keeps the long-standing wording. A custom list
        // says that `type` is optional.
        let is_default = required == DEFAULT_REQUIRED_PROPERTIES;
        bullets.push(if is_default {
            bullet.to_string()
        } else {
            format!("{bullet} It is optional.")
        });
    }
    (example, bullets.join("\n"))
}

/// The text of the schema note, with the declared folder names filled in.
pub fn schema_template(d: &WikiDeclaration) -> String {
    let sources = &d.sources;
    let wiki = &d.wiki;
    let log = &d.log;
    let (example, bullets) = page_format_parts(&d.required_properties);
    format!(
        "# Wiki schema

This note tells you how this wiki works. An AI agent and a human both follow it.
Edit it to fit your needs.

## The three layers

- Sources are in `{sources}`. They are raw notes. They are the ground truth.
- The wiki is in `{wiki}`. It holds pages that you write and keep up to date.
- This schema note tells you how to do the work.

Write only under `{wiki}`. Never edit anything under `{sources}`.

## Page format

Every wiki page starts with a frontmatter block. It has these properties:

```
---
{example}---
```

{bullets}

## Naming

Use kebab-case for page names. Use lower case. Use hyphens between words.
Example: `spaced-repetition`.

## Folders

While the wiki has no subfolders, put each page at the top of `{wiki}`.
When the wiki has subfolders, put each page in the subfolder of its topic, and link it from the group page of that subfolder.
A group page has the name of its subfolder, such as `{wiki}/bees/bees`.

## Linking

- Link each concept page from a parent page, so that no page is an orphan.
- Cite sources with wikilinks in the `sources` property.
- Link related pages to each other with wikilinks.

## Ingest

Follow these steps for each new source:

1. Read the source in full.
2. Find the wiki pages that the source touches.
3. Update those pages. Create a new page when a concept has none.
4. Add the source to the `sources` property of every page you touched.
5. Set `updated` to today on every page you touched.
6. Add an entry to the log at `{log}`.

## Answer a question

1. Read the catalogue (`wiki catalogue`) and pick the pages that fit the question.
2. Read those pages. Follow links when you need more.
3. Search the rest of the vault when the wiki does not cover the question.
4. Check the sources when the wiki is unclear or seems wrong.
5. Say which pages you used.
6. When you find a gap, fix it in the wiki.

## Lint

Check the wiki for these problems:

- Pages that miss a required property.
- Pages that no other page links to.
- Links that point to notes that do not exist.
- Claims that the cited sources do not support.
- Pages that have not been updated after a source changed.

Fix what you can. Report the rest.

## Log entries

Add one entry at the end of `{log}` for each piece of work. Each entry has:

- The date.
- The source.
- The pages you touched.
- The main finding.
"
    )
}

/// The text of the log note when `wiki init` creates it.
pub fn log_template() -> String {
    "# Wiki log

One entry for each piece of work. Newest at the end. Each entry has the date, the source, the pages touched, and the main finding.
"
    .to_string()
}
