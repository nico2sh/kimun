//! Wiki mode: public types and pure helpers. The vault operations live in
//! `vault_wiki.rs`, `vault_wiki_index.rs`, `vault_regroup.rs` and
//! `vault_wiki_moves.rs`.

use crate::nfs;
use crate::nfs::wiki_declaration::{PROP_DESCRIPTION, PROP_GENERATED, PROP_SOURCES, PROP_TYPE};
use crate::nfs::VaultPath;
use crate::note::text_below_frontmatter;
use crate::wiki_okf::is_reserved_note;
use crate::{DeclarationChange, WikiDeclaration};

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

/// What `wiki index` changed.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct WikiIndexReport {
    /// The index notes it created or rewrote, sorted by path.
    pub written: Vec<VaultPath>,
    /// The index notes it deleted from folders with no pages, sorted by path.
    pub removed: Vec<VaultPath>,
    /// How many index notes already had the right text.
    pub unchanged: usize,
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

/// The direct child folder of `wiki` that holds `page`, or `wiki` for a page
/// at the top.
pub(crate) fn group_folder_of(wiki: &VaultPath, page: &VaultPath) -> VaultPath {
    let depth = wiki.get_slices().len();
    let slices = page.get_slices();
    if slices.len() > depth + 1 {
        wiki.append(&VaultPath::new(&slices[depth]))
    } else {
        wiki.clone()
    }
}

/// Whether `page` is the group page of a direct child folder `f` of `wiki`,
/// that is `<wiki>/<f>/<f>`.
pub(crate) fn is_group_page(wiki: &VaultPath, page: &VaultPath) -> bool {
    let folder = group_folder_of(wiki, page);
    !folder.is_like(wiki) && page.is_like(&group_page_path(&folder))
}

/// Whether `path` is a page of the wiki that `d` declares: a note under the
/// wiki folder that is not the declared log or schema note, not under the
/// sources folder, and not an `index` or `log` note. It reads the
/// declaration, not the index, so it also holds for a wiki declared after
/// the vault was opened.
pub(crate) fn is_wiki_page_of(d: &WikiDeclaration, path: &VaultPath) -> bool {
    let path = path.flatten().absolute();
    path.is_note()
        && d.wiki_path().is_ancestor_of(&path)
        && !path.is_like(&d.log_path())
        && !path.is_like(&d.schema_path())
        && !d.sources_path().is_ancestor_of(&path)
        && !is_reserved_note(&path)
}

/// The most pages a catalogue lists before it turns into an overview.
pub const CATALOGUE_CAP: usize = 200;
/// The most characters of a description in the catalogue. A longer one is cut
/// and ends with `...`.
pub const CATALOGUE_DESCRIPTION_CHARS: usize = 200;
/// How many page titles an overview shows for a group with no description.
pub const OVERVIEW_SAMPLE_TITLES: usize = 5;

/// `text`, or its first characters and `...` when it has more than `max`
/// characters, so the result has at most `max`. The cut is on a character
/// boundary.
pub(crate) fn cut_text(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max.saturating_sub(3)).collect();
    format!("{kept}...")
}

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
    /// The `description` property, when it is text.
    pub description: Option<String>,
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
    /// The group page's `description`, when it is text.
    pub description: Option<String>,
    /// How many pages the group has, at any depth. The group page is not
    /// counted.
    pub pages: usize,
    /// The titles of the first pages. Empty when `description` is set.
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

/// What [`NoteVault::rename_entry`](crate::NoteVault::rename_entry) changed
/// beyond the move itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RenameOutcome {
    /// The paths of `.kimun/wiki.toml` that followed the move, in the order
    /// sources, wiki, log, schema. Empty when the declaration did not
    /// change: the vault has none, it does not parse, the move touched no
    /// declared path, or writing it failed (the failure is logged).
    pub declaration_changes: Vec<DeclarationChange>,
}

impl RenameOutcome {
    /// Whether the rename changed `.kimun/wiki.toml`.
    pub fn declaration_changed(&self) -> bool {
        !self.declaration_changes.is_empty()
    }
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
    /// A page's `sources` property is not a list of entries with a
    /// `resource`, or a `resource` names no note.
    MissingSource,
    /// A source's text no longer matches its `content_hash`.
    SourceModified,
    /// A page's `generated.at` is on an earlier local day than the
    /// `ingested_at` date of a source it cites.
    StalePage,
    /// A source has no `content_hash`, so it has no baseline.
    Unstamped,
    /// A catalogue group holds more pages than the overview can list.
    CatalogueTooLarge,
    /// A wiki folder has no group page, or a group page has no
    /// `description`.
    MissingGroupPage,
    /// A page `description` is longer than the catalogue shows.
    LongDescription,
    /// A page property is there but its value is wrong, such as an empty
    /// `type` or a `generated.at` that does not parse.
    InvalidProperty,
    /// A wiki page has a `[[wikilink]]`, which other OKF tools cannot follow.
    WikilinkInWiki,
    /// The declared sources folder is not inside the wiki folder.
    SourcesOutsideWiki,
    /// The declared log note has another name than `log`.
    LogName,
    /// An index note does not match the pages, is missing, or sits in a
    /// folder with no pages.
    StaleIndex,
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
            WikiRule::MissingGroupPage => "missing_group_page",
            WikiRule::LongDescription => "long_description",
            WikiRule::InvalidProperty => "invalid_property",
            WikiRule::WikilinkInWiki => "wikilink_in_wiki",
            WikiRule::SourcesOutsideWiki => "sources_outside_wiki",
            WikiRule::LogName => "log_name",
            WikiRule::StaleIndex => "stale_index",
        }
    }

    /// How serious a finding of this rule is.
    pub(crate) fn severity(self) -> Severity {
        match self {
            WikiRule::Unstamped
            | WikiRule::CatalogueTooLarge
            | WikiRule::LongDescription
            | WikiRule::MissingGroupPage
            | WikiRule::WikilinkInWiki
            | WikiRule::SourcesOutsideWiki => Severity::Info,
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

/// The file name of the example source in the schema note, without the
/// extension. It is also the `id` of the example `sources` entry.
const EXAMPLE_SOURCE: &str = "wozniak-supermemo";
/// The file name of the example page in the schema note, without the
/// extension.
const EXAMPLE_PAGE: &str = "spaced-repetition";
/// The example `generated` line of the schema note (design decision 5).
const EXAMPLE_GENERATED: &str = "generated: { by: claude-code/opus-5.5, at: 2026-12-03T10:00:00Z }";

/// The page keys that the schema note explains with their own text, in the
/// order of the example page. Each one gives its name and its bullet. A
/// required name that is not here gets a `<name>: <value>` line.
const PAGE_KEYS: [(&str, &str); 9] = [
    (
        PROP_TYPE,
        "- `type` says what kind of thing the page is about. It is free text, such as `Concept`, `Person`, `Project` or `Topic`.",
    ),
    (
        "title",
        "- `title` is the name of the page. Without it, tools show the file name.",
    ),
    (
        PROP_DESCRIPTION,
        "- `description` is one sentence that says what the page covers. The index notes and the catalogue show it. Keep it under 200 characters.",
    ),
    ("tags", "- `tags` is a list of short labels."),
    (
        PROP_GENERATED,
        "- `generated` says who changed the page last, and when. See \"The generated stamp\".",
    ),
    (
        PROP_SOURCES,
        "- `sources` lists the source notes that the page draws on. See \"Sources and citations\".",
    ),
    (
        "keywords",
        "- `keywords`, `questions` and `entities` are optional. They help Kimün search find the page. Other tools ignore them.",
    ),
    ("questions", ""),
    ("entities", ""),
];

/// True when the schema note explains `name` with its own text.
fn known_property(name: &str) -> bool {
    PAGE_KEYS
        .iter()
        .any(|(key, _)| key.eq_ignore_ascii_case(name))
}

/// The `sources` lines of the example page, with `resource` relative to
/// `page`.
fn example_sources(d: &WikiDeclaration, page: &VaultPath) -> String {
    let source = d
        .sources_path()
        .append(&VaultPath::note_path_from(EXAMPLE_SOURCE));
    format!(
        "sources:\n  - resource: {}\n    id: {EXAMPLE_SOURCE}",
        crate::wiki_okf::okf_link_path(&source, page)
    )
}

/// The frontmatter of the example page and the bullet list of the "Page
/// format" section. The example is the full OKF page (design decision 5),
/// with a `<name>: <value>` line for each required name that has no text of
/// its own. The last lines name the required properties. `type` is always
/// required, whatever the declaration lists.
fn page_format_parts(d: &WikiDeclaration, page: &VaultPath) -> (String, String) {
    let mut example = [
        "type: Concept".to_string(),
        "title: Spaced repetition".to_string(),
        "description: Reviewing at growing intervals beats cramming for long-term recall."
            .to_string(),
        "tags: [learning, memory]".to_string(),
        EXAMPLE_GENERATED.to_string(),
        example_sources(d, page),
        "keywords: [srs, anki]".to_string(),
        "questions: [what interval works best?]".to_string(),
    ]
    .join("\n");
    example.push('\n');
    let mut bullets: Vec<String> = PAGE_KEYS
        .iter()
        .filter(|(_, bullet)| !bullet.is_empty())
        .map(|(_, bullet)| bullet.to_string())
        .collect();
    let mut required = vec![format!("`{PROP_TYPE}`")];
    for name in &d.required_properties {
        if name.eq_ignore_ascii_case(PROP_TYPE) {
            continue;
        }
        if !known_property(name) {
            example.push_str(&format!("{name}: <value>\n"));
            bullets.push(format!("- `{name}` is required on every page."));
        }
        required.push(format!("`{name}`"));
    }
    let list = match required.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => required.join(""),
    };
    bullets.push(String::new());
    bullets.push(format!("Every page must have {list}."));
    (example, bullets.join("\n"))
}

/// The text of the schema note, with the declared folder names filled in.
/// It teaches an agent with no Kimün code to write a valid page (design
/// constraint 3): every path in an example is relative to its file.
pub fn schema_template(d: &WikiDeclaration) -> String {
    let sources = &d.sources;
    let wiki = &d.wiki;
    let log = &d.log;
    let page = d
        .wiki_path()
        .append(&VaultPath::note_path_from(EXAMPLE_PAGE));
    let source = d
        .sources_path()
        .append(&VaultPath::note_path_from(EXAMPLE_SOURCE));
    let (example, bullets) = page_format_parts(d, &page);
    let sources_block = example_sources(d, &page);
    let log_path = d.log_path();
    let log_source = crate::wiki_okf::okf_link_path(&source, &log_path);
    let log_page = crate::wiki_okf::okf_link_path(&page, &log_path);
    format!(
        "# Wiki schema

This note tells you how this wiki works. An AI agent and a human both follow it.
Edit it to fit your needs.

## The bundle

This wiki uses the Open Knowledge Format (OKF) v0.3. Other tools can read it without Kimün.
The folder `{wiki}` is the bundle. If you copy that folder, the wiki works in another tool.

- Sources are in `{sources}`. They are raw notes. They are the ground truth.
- The wiki is in `{wiki}`. It holds pages that you write and keep up to date.
- This schema note tells you how to do the work.

Write pages only under `{wiki}`. Never change a note in `{sources}` after it is saved.

In this note, a path that starts with `/` is a vault path for the Kimün tools.
Inside a wiki file, every path is relative to the file that holds it. It never starts with `/`.

## Page format

Every wiki page starts with a YAML frontmatter block between two `---` lines.
This example page is `{page}`:

```
---
{example}---
```

{bullets}

## Naming

Use kebab-case for page names. Use lower case. Use hyphens between words.
Example: `spaced-repetition`.
Never name a page `index` or `log`. Those names belong to Kimün's files.

## The generated stamp

Each time you create or change a page, set `generated` on it:

```
{EXAMPLE_GENERATED}
```

- `by` names who made the change. An agent writes `<producer>/<version>`, such as `claude-code/opus-5.5`. A person writes `human:<id>`, such as `human:ana`.
- `at` is the time of the change in ISO 8601, with an offset such as `Z` or `+02:00`. If you do not know the exact time with its offset, write the date alone, for example `at: 2026-12-03`.

## Sources and citations

Each entry of `sources` names one source note:

```
{sources_block}
```

- `resource` is the path of the source note, relative to the page. From a page in a subfolder, the path starts with `../`.
- `id` is the file name of the source without its extension. If another entry of the page has that id, add `-2`, then `-3`, and so on.
- Cite the source in the text with a footnote whose label is the id, such as `[^{EXAMPLE_SOURCE}]`. At the end of the page, define the footnote with the name of the source.

## Links

- Link pages to each other with Markdown links and paths relative to the page, such as `[forgetting curve](forgetting-curve.md)`.
- Never use wikilinks. Other tools cannot follow them.
- Link each concept page from a parent page, so that no page is an orphan. A link from an `index.md` file or from the log does not count.

## Folders

While the wiki has no subfolders, put each page at the top of `{wiki}`.
When the wiki has subfolders, put each page in the subfolder of its topic, and link it from the group page of that subfolder.
A group page has the name of its subfolder, such as `{wiki}/bees/bees`.
A group page has a `description` that says what the group holds. It needs no `sources`.

## The log

The log is `{log}`. Add one entry to it for each piece of work.

- Each day has a heading `## YYYY-MM-DD`. The newest day comes first.
- Add each entry as the first bullet under today's heading. If that heading is missing, add it above the other days.
- Each entry is one bullet that starts with `*`. It says what you did, the source, the pages you touched, and the main finding. Link the source and the pages with paths relative to the log.
- The log has no frontmatter.

```
## 2026-12-03

* Ingest of [Wozniak on SuperMemo]({log_source}). Created [spaced repetition]({log_page}). Reviews at growing intervals beat cramming.
```

## Index notes

Kimün writes an `index.md` file in `{wiki}` and in each of its subfolders that holds pages.
Each one lists the pages of its folder with their descriptions, and its subfolders.
To find pages without Kimün, start at the `index.md` file of `{wiki}`.
Never create or edit an `index.md` file yourself.
Kimün rewrites the index notes after each change that its MCP tools or Ask make. Other changes leave the index notes as they were. If you change pages with the command line or another tool, run `kimun wiki index` at the end of your work, or call the `wiki_index` tool.

## Ingest

Follow these steps for each new source:

1. Save the source as a new note in `{sources}`. With Kimün, `wiki clip` saves a web page, and `wiki stamp` stamps a source that you saved yourself.
2. Read the source in full.
3. Find the wiki pages that the source touches.
4. Change those pages. Create a new page when a concept has none.
5. Add the source to the `sources` of every page you touched, and cite it with a footnote.
6. Set `generated` on every page you created or changed.
7. Add an entry to the log at `{log}`.

## Answer a question

1. Read the catalogue (`wiki catalogue`) and pick the pages that fit the question.
2. Read those pages. Follow links when you need more.
3. Search the rest of the vault when the wiki does not cover the question.
4. Read the sources when the wiki is unclear or seems wrong.
5. Say which pages you used.
6. When you find a gap, fix it in the wiki.

## Lint

Run `wiki check` for the rules that Kimün tests. Then look for these problems:

- Pages that miss a required property.
- Pages that no other page links to.
- Links that point to files that do not exist.
- Claims that the cited sources do not support.
- Pages whose `generated` time is before the `ingested_at` date of a source that they cite.
- Pages that contradict each other.

Fix what you can, and set `generated` on each page that you change. Report the rest.
"
    )
}

/// The text of the log note when `wiki init` creates it.
pub fn log_template(today: chrono::NaiveDate) -> String {
    format!(
        "# Wiki log

## {}

* **Creation**: Set up the wiki.
",
        today.format("%Y-%m-%d")
    )
}

/// `log`, the LF text of a log note, with `* <entry>` as the first bullet
/// under `## <today>` (design decisions 22 and 23). A missing heading goes
/// above the first `## ` heading, or at the end when there is none. A line
/// break in `entry` becomes a space, so the entry stays one bullet.
pub(crate) fn with_log_entry(log: &str, today: chrono::NaiveDate, entry: &str) -> String {
    let entry = entry
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let bullet = format!("* {entry}");
    let heading = format!("## {}", today.format("%Y-%m-%d"));
    let mut lines: Vec<&str> = log.split('\n').collect();
    if let Some(at) = lines.iter().position(|l| l.trim_end() == heading) {
        let next = (at + 1..lines.len())
            .find(|&i| !lines[i].trim().is_empty())
            .unwrap_or(lines.len());
        let is_bullet = |l: &str| l.starts_with("* ") || l.starts_with("- ");
        if next < lines.len() && is_bullet(lines[next]) {
            lines.insert(next, &bullet);
        } else {
            // No bullet under the heading yet.
            let rest = lines.split_off(next);
            lines.truncate(at + 1);
            lines.extend(["", &bullet]);
            if rest.iter().any(|l| !l.is_empty()) {
                lines.push("");
            }
            lines.extend(rest);
            if lines.last() != Some(&"") {
                lines.push("");
            }
        }
        return lines.join("\n");
    }
    if let Some(at) = lines.iter().position(|l| l.starts_with("## ")) {
        lines.splice(at..at, [heading.as_str(), "", &bullet, ""]);
        return lines.join("\n");
    }
    let mut text = log.trim_end_matches('\n').to_string();
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str(&format!("{heading}\n\n{bullet}\n"));
    text
}
