//! The OKF index notes of a wiki on [`NoteVault`]: one `index.md` per wiki
//! folder that holds a page, built by code from the pages (design decisions
//! 24 to 29). The writer and the `stale_index` rule of `wiki check` share one
//! plan, so they always agree on what each file should say.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::VaultError;
use crate::nfs::wiki_declaration::{PROP_DESCRIPTION, PROP_TITLE};
use crate::nfs::VaultPath;
use crate::note::properties::NoteProperties;
use crate::note::{text_below_frontmatter, FrontmatterFormat, PropertyValue};
use crate::wiki::{group_page_path, is_wiki_page_of};
use crate::wiki_okf::{okf_folder_link, okf_link_path, value_of, INDEX_NOTE, OKF_VERSION};
use crate::{NoteVault, WikiDeclaration, WikiFinding, WikiIndexReport, WikiRule};

const STALE_INDEX_MESSAGE: &str =
    "The index does not match the pages. Run kimun wiki index to rewrite it.";

/// What an index line shows of one page.
#[derive(Clone)]
struct PageInfo {
    path: VaultPath,
    title: String,
    description: Option<String>,
}

/// What a topic line shows of one subfolder: the title and description of
/// its group page, or the folder name when it has none.
struct TopicInfo {
    folder: VaultPath,
    label: String,
    description: Option<String>,
}

/// Where the pages of a wiki sit, from their paths alone. Every path is
/// canonical. `folders` holds the wiki folder and each folder under it that
/// holds a page at any depth: the folders that get an index note.
struct Layout {
    folders: BTreeSet<VaultPath>,
    /// The pages directly in each folder.
    pages_in: BTreeMap<VaultPath, Vec<VaultPath>>,
    /// The direct subfolders of each folder that are in `folders`.
    subfolders: BTreeMap<VaultPath, Vec<VaultPath>>,
}

impl Layout {
    /// The layout of `pages`, canonical paths of the wiki in `wiki`. The work
    /// is linear in the number of pages.
    fn new(wiki: &VaultPath, pages: &[VaultPath]) -> Self {
        let mut folders = BTreeSet::from([wiki.clone()]);
        let mut pages_in: BTreeMap<VaultPath, Vec<VaultPath>> = BTreeMap::new();
        for page in pages {
            let parent = page.get_parent_path().0;
            let mut folder = parent.clone();
            pages_in.entry(parent).or_default().push(page.clone());
            // Stops at the first folder already known: its ancestors are too.
            while wiki.is_ancestor_of(&folder) && folders.insert(folder.clone()) {
                folder = folder.get_parent_path().0;
            }
        }
        let mut subfolders: BTreeMap<VaultPath, Vec<VaultPath>> = BTreeMap::new();
        for folder in folders.iter().filter(|f| !f.is_like(wiki)) {
            subfolders
                .entry(folder.get_parent_path().0)
                .or_default()
                .push(folder.clone());
        }
        Layout {
            folders,
            pages_in,
            subfolders,
        }
    }

    /// The pages directly in `folder`, without its own group page: the
    /// pages its `# Pages` section lists.
    fn direct_pages<'a>(
        &'a self,
        folder: &VaultPath,
        wiki: &VaultPath,
    ) -> impl Iterator<Item = &'a VaultPath> {
        let own_group_page = (!folder.is_like(wiki)).then(|| group_page_path(folder));
        self.pages_in
            .get(folder)
            .into_iter()
            .flatten()
            .filter(move |path| !own_group_page.as_ref().is_some_and(|g| path.is_like(g)))
    }

    /// The direct subfolders of `folder` that hold a page at any depth: the
    /// folders its `# Topics` section lists.
    fn topic_folders<'a>(&'a self, folder: &VaultPath) -> impl Iterator<Item = &'a VaultPath> {
        self.subfolders.get(folder).into_iter().flatten()
    }

    /// The pages whose details the index note of `folder` shows: its direct
    /// pages, and the group page of each topic folder that is a page.
    fn shown_pages(&self, folder: &VaultPath, wiki: &VaultPath) -> Vec<VaultPath> {
        let groups = self
            .topic_folders(folder)
            .map(|sub| group_page_path(sub).canonical())
            .filter(|group| self.is_page(group));
        self.direct_pages(folder, wiki)
            .cloned()
            .chain(groups)
            .collect()
    }

    /// Whether `path`, a canonical path, is a page of this layout.
    fn is_page(&self, path: &VaultPath) -> bool {
        self.pages_in
            .get(&path.get_parent_path().0)
            .is_some_and(|pages| pages.contains(path))
    }

    /// The path and text of the index note of `folder`, with the details of
    /// the pages it shows taken from `pages`. Each page that
    /// [`Self::shown_pages`] names must be in `pages`.
    fn render(
        &self,
        folder: &VaultPath,
        wiki: &VaultPath,
        pages: &BTreeMap<VaultPath, PageInfo>,
    ) -> (VaultPath, String) {
        let direct: Vec<PageInfo> = self
            .direct_pages(folder, wiki)
            .filter_map(|path| pages.get(path).cloned())
            .collect();
        let topics: Vec<TopicInfo> = self
            .topic_folders(folder)
            .map(|sub| {
                let info = pages.get(&group_page_path(sub).canonical());
                TopicInfo {
                    folder: sub.clone(),
                    label: info.map_or_else(|| sub.get_name(), |i| i.title.clone()),
                    description: info.and_then(|i| i.description.clone()),
                }
            })
            .collect();
        (
            index_path(folder),
            render_index(folder, wiki, &direct, &topics),
        )
    }
}

/// Writes `text` to the index note at `path`, unless the file already has
/// it. Gives whether it wrote. An existing file is backed up first as
/// [`index_writer`] decides.
async fn put_index_note(
    vault: &NoteVault,
    wiki: &VaultPath,
    path: &VaultPath,
    text: &str,
    always_back_up: bool,
) -> Result<bool, VaultError> {
    match vault.get_note_text(path).await {
        // CRLF endings from an editor or a checkout do not count.
        Ok(current) if crate::nfs::to_lf(&current) == text => Ok(false),
        Ok(current) => index_writer(vault, wiki, path, Some(&current), always_back_up)
            .save_note(path, text)
            .await
            .map(|_| true),
        Err(e) if e.is_not_found() => vault.create_note(path, text).await.map(|_| true),
        Err(e) => Err(e),
    }
}

/// Deletes the index note at `path`, backed up first as [`index_writer`]
/// decides.
async fn delete_index_note(
    vault: &NoteVault,
    wiki: &VaultPath,
    path: &VaultPath,
    always_back_up: bool,
) -> Result<(), VaultError> {
    let current = vault.get_note_text(path).await.ok();
    index_writer(vault, wiki, path, current.as_deref(), always_back_up)
        .delete_note(path)
        .await
}

/// The vault that overwrites or deletes the index note at `path`, whose
/// text is `current` (`None` when it cannot be read). It backs the file up
/// when `always_back_up` is set (setup asks for it), or when the vault has
/// backups on and the file does not have the shape Kimün writes (see
/// [`is_kimun_index`]). A file Kimün wrote gets no backup: the next run
/// makes it again.
fn index_writer(
    vault: &NoteVault,
    wiki: &VaultPath,
    path: &VaultPath,
    current: Option<&str>,
    always_back_up: bool,
) -> NoteVault {
    let root = path.get_parent_path().0.is_like(wiki);
    let ours = current.is_some_and(|text| is_kimun_index(text, root));
    let mut writer = vault.clone();
    writer.backup = always_back_up || (vault.backup && !ours);
    writer
}

/// Whether `text` has the exact shape of an index note Kimün writes, after
/// its line endings become LF. A `root` file (the one in the wiki folder)
/// has the frontmatter block Kimün writes (see
/// [`has_kimun_root_frontmatter`]) and a body in the grammar below. Any
/// other file has no frontmatter, and each of its lines
/// is blank, a `# Pages` or `# Topics` heading, or an entry line exactly as
/// [`entry`] writes it. Any other line means a person wrote or edited the
/// file. It does no I/O.
fn is_kimun_index(text: &str, root: bool) -> bool {
    let text = crate::nfs::to_lf(text);
    let body = if root {
        if !has_kimun_root_frontmatter(&text) {
            return false;
        }
        text_below_frontmatter(&text)
    } else {
        text.as_str()
    };
    body.lines().all(|line| {
        line.is_empty()
            || line == heading(PAGES_HEADING)
            || line == heading(TOPICS_HEADING)
            || is_entry_line(line)
    })
}

/// Whether the frontmatter of `text` is the one Kimün writes for a root
/// index note: a YAML block whose keys are exactly `okf_version` and
/// `title`, in any order and with any values. The values may differ, so a
/// renamed wiki folder or a new OKF version does not count as a hand edit.
/// Any other key means a person added it.
fn has_kimun_root_frontmatter(text: &str) -> bool {
    let properties = NoteProperties::new(text, FrontmatterFormat::Yaml);
    // `has_key` reads only a YAML block.
    if !properties.has_key(PROP_OKF_VERSION) {
        return false;
    }
    let mut keys: Vec<String> = properties
        .property_set()
        .into_entries()
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    keys.sort();
    keys == [PROP_OKF_VERSION, PROP_TITLE]
}

/// Whether `line` is an entry line exactly as [`entry`] writes it: it is
/// read into its label, link and description, and [`entry`] must give the
/// same line back from them.
fn is_entry_line(line: &str) -> bool {
    let Some(rest) = line.strip_prefix(ENTRY_OPEN) else {
        return false;
    };
    // The label ends at the first `]` that no `\` escapes.
    let mut label = String::new();
    let mut chars = rest.char_indices();
    let mut label_end = None;
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some((_, escaped)) => label.push(escaped),
                None => return false,
            },
            ']' => {
                label_end = Some(i);
                break;
            }
            c => label.push(c),
        }
    }
    let Some(label_end) = label_end else {
        return false;
    };
    let Some(rest) = rest[label_end..].strip_prefix(LINK_OPEN) else {
        return false;
    };
    // A link never holds `)`: the link writer encodes it.
    let Some((link, rest)) = rest.split_once(LINK_CLOSE) else {
        return false;
    };
    let description = match rest {
        "" => None,
        rest => match rest.strip_prefix(DESCRIPTION_SEPARATOR) {
            Some(description) => Some(description),
            None => return false,
        },
    };
    entry(&label, link, description) == line
}

/// The canonical folders whose index notes a change to `touched` can
/// affect: for each path inside the wiki folder and outside the sources
/// folder, its folder and every folder above it up to the wiki folder. A
/// path that is not a note counts as a folder itself.
fn affected_folders(declaration: &WikiDeclaration, touched: &[VaultPath]) -> BTreeSet<VaultPath> {
    let (wiki, sources) = (declaration.wiki_path(), declaration.sources_path());
    let mut affected = BTreeSet::new();
    for path in touched.iter().map(VaultPath::canonical) {
        if !path.is_at_or_below(&wiki) || path.is_at_or_below(&sources) {
            continue;
        }
        let mut folder = if path.is_note() {
            path.get_parent_path().0
        } else {
            path
        };
        while wiki.is_ancestor_of(&folder) && affected.insert(folder.clone()) {
            folder = folder.get_parent_path().0;
        }
        affected.insert(wiki.canonical());
    }
    affected
}

/// The path of the index note of `folder`.
fn index_path(folder: &VaultPath) -> VaultPath {
    folder.append(&VaultPath::note_path_from(INDEX_NOTE))
}

/// The text of the index note of `folder`. It does no I/O. `pages` are the
/// direct pages of `folder` without its own group page. `topics` are its
/// direct subfolders that hold a page at any depth. If `folder` is the wiki
/// folder, the text starts with the OKF frontmatter.
fn render_index(
    folder: &VaultPath,
    wiki: &VaultPath,
    pages: &[PageInfo],
    topics: &[TopicInfo],
) -> String {
    let index = index_path(folder);
    let page_lines = pages
        .iter()
        .map(|info| Line {
            text: entry(
                &info.title,
                &okf_link_path(&info.path, &index),
                info.description.as_deref(),
            ),
            label: info.title.clone(),
            path: info.path.clone(),
        })
        .collect();
    let topic_lines = topics
        .iter()
        .map(|topic| Line {
            text: entry(
                &topic.label,
                &okf_folder_link(&topic.folder, &index),
                topic.description.as_deref(),
            ),
            label: topic.label.clone(),
            path: topic.folder.clone(),
        })
        .collect();
    let body = [
        section(PAGES_HEADING, page_lines),
        section(TOPICS_HEADING, topic_lines),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n");
    if folder.is_like(wiki) {
        let gap = if body.is_empty() { "" } else { "\n" };
        format!(
            "---\n{PROP_OKF_VERSION}: \"{OKF_VERSION}\"\n{PROP_TITLE}: \"{}\"\n---\n{gap}{body}",
            wiki.get_name()
        )
    } else {
        body
    }
}

/// One line of an index section, with the keys it sorts by.
struct Line {
    label: String,
    path: VaultPath,
    text: String,
}

impl NoteVault {
    /// Rewrites the wiki's index notes. It writes each file whose text
    /// changes and deletes each `index.md` in a folder under the wiki folder
    /// that holds no page. The sources folder is never touched. When the
    /// vault has backups on, a file it overwrites or deletes is backed up
    /// first, unless it has the exact shape Kimün writes. Without a
    /// declaration it gives `WikiNotDeclared`.
    pub async fn wiki_index(&self) -> Result<WikiIndexReport, VaultError> {
        let declaration = self
            .wiki_declaration()
            .await?
            .ok_or(VaultError::WikiNotDeclared)?;
        self.write_index_notes(&declaration, false).await
    }

    /// Brings the index notes up to date after a change to `touched`, when
    /// it can matter: the vault has a valid declaration, and a path in
    /// `touched` lies inside the wiki folder and outside the sources folder.
    /// A deleted or moved note counts by its path. Otherwise it does nothing.
    ///
    /// It touches only the affected folders: the folder of each such path and
    /// every folder above it up to the wiki folder. It lists the pages from
    /// the note index, with no walk, and reads only the pages those index
    /// notes show. Each note gets the text [`Self::wiki_index`] would give it.
    /// An affected folder that holds no page loses its `index.md`, but the
    /// wiki folder keeps its own. A change made outside Kimün is left to
    /// [`Self::wiki_index`] and to the `stale_index` rule, with two
    /// exceptions: when a page it reads is gone from disk, or the wiki
    /// folder has no `index.md` yet, it runs the full rewrite of
    /// [`Self::wiki_index`] instead. It backs up a file as
    /// [`Self::wiki_index`] does.
    ///
    /// The pages come from the note index, but the `stale_index` rule of
    /// `wiki check` walks the disk. So when a note changed outside Kimün and
    /// the note index does not know it yet, this refresh can write an index
    /// note that the check then reports as stale. [`Self::wiki_index`] walks
    /// the disk too and clears that finding.
    pub async fn wiki_refresh_index(&self, touched: &[VaultPath]) -> Result<(), VaultError> {
        let declaration = match self.wiki_declaration().await {
            Ok(Some(d)) => d,
            Ok(None) | Err(VaultError::InvalidWikiDeclaration { .. }) => return Ok(()),
            Err(e) => return Err(e),
        };
        let wiki = declaration.wiki_path().canonical();
        let affected = affected_folders(&declaration, touched);
        if affected.is_empty() || !self.exists(&wiki).await {
            return Ok(());
        }
        if !self.exists(&index_path(&wiki)).await {
            return self
                .write_index_notes(&declaration, false)
                .await
                .map(|_| ());
        }
        let paths: Vec<VaultPath> = self
            .get_notes(&wiki, true)
            .await?
            .into_iter()
            .map(|(entry, _)| entry.path.canonical())
            .filter(|path| is_wiki_page_of(&declaration, path))
            .collect();
        let layout = Layout::new(&wiki, &paths);
        let shown: BTreeSet<VaultPath> = affected
            .iter()
            .filter(|folder| layout.folders.contains(*folder))
            .flat_map(|folder| layout.shown_pages(folder, &wiki))
            .collect();
        let mut pages = BTreeMap::new();
        for path in shown {
            let info = match self.page_info(&path).await {
                Ok(info) => info,
                // The note index lists a page that is gone from disk.
                Err(e) if e.is_not_found() => {
                    return self
                        .write_index_notes(&declaration, false)
                        .await
                        .map(|_| ());
                }
                Err(e) => return Err(e),
            };
            pages.insert(path, info);
        }
        for folder in &affected {
            if layout.folders.contains(folder) {
                let (index, text) = layout.render(folder, &wiki, &pages);
                put_index_note(self, &wiki, &index, &text, false).await?;
            } else {
                let index = index_path(folder);
                if self.exists(&index).await {
                    delete_index_note(self, &wiki, &index, false).await?;
                }
            }
        }
        Ok(())
    }

    /// The writer behind [`Self::wiki_index`], for a declaration in hand.
    /// With `backup`, each file it overwrites or deletes is backed up first.
    /// Setup (init and configure) asks for it, as an `index.md` there may be
    /// the user's own. A routine run does not. It backs up only a file that
    /// does not have the shape Kimün writes, and only when the vault has
    /// backups on.
    pub(crate) async fn write_index_notes(
        &self,
        declaration: &WikiDeclaration,
        backup: bool,
    ) -> Result<WikiIndexReport, VaultError> {
        let plan = self.planned_index_notes(declaration).await?;
        let wiki = declaration.wiki_path().canonical();
        let mut report = WikiIndexReport::default();
        for (path, text) in &plan {
            if put_index_note(self, &wiki, path, text, backup).await? {
                report.written.push(path.clone());
            } else {
                report.unchanged += 1;
            }
        }
        for path in self.stray_index_notes(declaration, &plan).await? {
            delete_index_note(self, &wiki, &path, backup).await?;
            report.removed.push(path);
        }
        Ok(report)
    }

    /// The `stale_index` rule: one finding for each planned index note that
    /// is missing or has other text, and one for each `index.md` in a folder
    /// with no pages.
    pub(crate) async fn check_index_notes(
        &self,
        declaration: &WikiDeclaration,
        findings: &mut Vec<WikiFinding>,
    ) -> Result<(), VaultError> {
        let plan = self.planned_index_notes(declaration).await?;
        let mut stale = Vec::new();
        for (path, text) in &plan {
            let fresh = match self.get_note_text(path).await {
                Ok(current) => crate::nfs::to_lf(&current) == *text,
                Err(e) if e.is_not_found() => false,
                Err(e) => return Err(e),
            };
            if !fresh {
                stale.push(path.clone());
            }
        }
        stale.extend(self.stray_index_notes(declaration, &plan).await?);
        findings.extend(stale.into_iter().map(|path| WikiFinding {
            rule: WikiRule::StaleIndex,
            severity: WikiRule::StaleIndex.severity(),
            path,
            message: STALE_INDEX_MESSAGE.to_string(),
        }));
        Ok(())
    }

    /// The path and text of every index note the wiki should have. The wiki
    /// folder gets one once it exists, even with no pages. Every folder under
    /// it that holds a page at any depth gets one too. The sources folder and
    /// its notes are left out, as [`Self::wiki_pages`] leaves them out.
    pub(crate) async fn planned_index_notes(
        &self,
        declaration: &WikiDeclaration,
    ) -> Result<BTreeMap<VaultPath, String>, VaultError> {
        let wiki = declaration.wiki_path().canonical();
        if !self.exists(&wiki).await {
            return Ok(BTreeMap::new());
        }
        let paths: Vec<VaultPath> = self
            .wiki_pages(declaration)
            .await?
            .iter()
            .map(VaultPath::canonical)
            .collect();
        let layout = Layout::new(&wiki, &paths);
        let mut pages = BTreeMap::new();
        for path in paths {
            let info = self.page_info(&path).await?;
            pages.insert(path, info);
        }
        let mut plan = BTreeMap::new();
        for folder in &layout.folders {
            let (index, text) = layout.render(folder, &wiki, &pages);
            plan.insert(index, text);
        }
        Ok(plan)
    }

    /// What an index line shows of the page at `path`, from one read.
    async fn page_info(&self, path: &VaultPath) -> Result<PageInfo, VaultError> {
        let (title, properties) = self.title_and_properties(path).await?;
        let description = match value_of(&properties, PROP_DESCRIPTION) {
            Some(PropertyValue::Text(text)) => Some(one_line(text)),
            _ => None,
        }
        .filter(|text| !text.is_empty());
        Ok(PageInfo {
            path: path.clone(),
            title: one_line(&title),
            description,
        })
    }

    /// The `index.md` notes under the wiki folder that the plan does not
    /// name: they sit in a folder with no pages. Notes in the sources folder
    /// are not Kimün's files and are never listed.
    async fn stray_index_notes(
        &self,
        declaration: &WikiDeclaration,
        plan: &BTreeMap<VaultPath, String>,
    ) -> Result<Vec<VaultPath>, VaultError> {
        let sources = declaration.sources_path();
        let mut stray = self.notes_under(&declaration.wiki_path()).await?;
        stray.retain(|path| {
            path.get_clean_name().eq_ignore_ascii_case(INDEX_NOTE)
                && !sources.is_ancestor_of(path)
                && !plan.keys().any(|planned| planned.is_like(path))
        });
        Ok(stray)
    }
}

/// `text` on one line, trimmed: each run of white space that holds a line
/// break becomes one space. Other runs stay as written.
pub(crate) fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    for c in text.trim().chars() {
        if c.is_whitespace() {
            run.push(c);
            continue;
        }
        if run.contains(['\n', '\r']) {
            out.push(' ');
        } else {
            out.push_str(&run);
        }
        run.clear();
        out.push(c);
    }
    out
}

/// `label` with each `\`, `[` and `]` escaped by a backslash, so it cannot
/// end the link text early.
fn escape_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for c in label.chars() {
        if matches!(c, '\\' | '[' | ']') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The parts of an entry line, `* [label](link) - description`. [`entry`]
/// writes them and [`is_entry_line`] reads them.
const ENTRY_OPEN: &str = "* [";
const LINK_OPEN: &str = "](";
const LINK_CLOSE: &str = ")";
const DESCRIPTION_SEPARATOR: &str = " - ";

/// The section headings of an index note.
const PAGES_HEADING: &str = "Pages";
const TOPICS_HEADING: &str = "Topics";

/// The frontmatter key of the root index note that names the OKF version.
const PROP_OKF_VERSION: &str = "okf_version";

/// One index line: `* [label](link)`, then ` - description` when there is one.
/// The label is escaped.
pub(crate) fn entry(label: &str, link: &str, description: Option<&str>) -> String {
    let label = escape_label(label);
    let line = format!("{ENTRY_OPEN}{label}{LINK_OPEN}{link}{LINK_CLOSE}");
    match description {
        Some(description) => format!("{line}{DESCRIPTION_SEPARATOR}{description}"),
        None => line,
    }
}

/// The line of a section heading.
fn heading(name: &str) -> String {
    format!("# {name}")
}

/// A `# heading` section with its lines sorted by label, case-insensitive,
/// then by path. `None` when it has no lines.
fn section(name: &str, mut lines: Vec<Line>) -> Option<String> {
    if lines.is_empty() {
        return None;
    }
    lines.sort_by(|a, b| (a.label.to_lowercase(), &a.path).cmp(&(b.label.to_lowercase(), &b.path)));
    let mut text = format!("{}\n", heading(name));
    for line in lines {
        text.push_str(&line.text);
        text.push('\n');
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::{is_kimun_index, render_index, PageInfo, TopicInfo};
    use crate::nfs::VaultPath;

    fn page(path: &str, title: &str, description: Option<&str>) -> PageInfo {
        PageInfo {
            path: VaultPath::new(path),
            title: title.to_string(),
            description: description.map(str::to_string),
        }
    }

    fn topic(folder: &str, label: &str, description: Option<&str>) -> TopicInfo {
        TopicInfo {
            folder: VaultPath::new(folder),
            label: label.to_string(),
            description: description.map(str::to_string),
        }
    }

    fn wiki() -> VaultPath {
        VaultPath::new("/wiki")
    }

    #[test]
    fn a_kimun_root_index_is_kimuns() {
        let text = render_index(
            &wiki(),
            &wiki(),
            &[page("/wiki/alpha.md", "Alpha [1]", Some("First."))],
            &[topic("/wiki/bees", "Bees", None)],
        );
        assert!(text.starts_with("---\nokf_version:"), "{text}");
        assert!(is_kimun_index(&text, true), "{text}");
        assert!(is_kimun_index(&text.replace('\n', "\r\n"), true));
    }

    #[test]
    fn a_kimun_subfolder_index_is_kimuns_with_and_without_descriptions() {
        let folder = VaultPath::new("/wiki/bees");
        let pages = [
            page("/wiki/bees/queen.md", "Queen", Some("Lays - eggs.")),
            page("/wiki/bees/my drone.md", "Drone\\x", None),
        ];
        let topics = [
            topic("/wiki/bees/hives", "Hives", Some("Where they live.")),
            topic("/wiki/bees/wax", "Wax", None),
        ];
        let text = render_index(&folder, &wiki(), &pages, &topics);
        assert!(text.contains(" - Lays - eggs."), "{text}");
        assert!(text.contains("* [Wax](wax/)\n"), "{text}");
        assert!(is_kimun_index(&text, false), "{text}");
    }

    #[test]
    fn an_empty_kimun_index_is_kimuns() {
        let folder = VaultPath::new("/wiki/bees");
        assert!(is_kimun_index(
            &render_index(&folder, &wiki(), &[], &[]),
            false
        ));
        assert!(is_kimun_index(
            &render_index(&wiki(), &wiki(), &[], &[]),
            true
        ));
    }

    #[test]
    fn a_hand_written_folder_note_is_not_kimuns() {
        assert!(!is_kimun_index("# Bees\n\nNotes about the hive.\n", false));
        assert!(!is_kimun_index("* [Queen](queen.md) and more\n", false));
        assert!(!is_kimun_index("* [Queen]](queen.md)\n", false));
        assert!(!is_kimun_index("* [Qu\\een](queen.md)\n", false));
        assert!(!is_kimun_index("* [Queen](queen.md) -\n", false));
        assert!(!is_kimun_index("## Pages\n", false));
    }

    #[test]
    fn a_kimun_index_with_one_hand_added_line_is_not_kimuns() {
        let folder = VaultPath::new("/wiki/bees");
        let text = render_index(
            &folder,
            &wiki(),
            &[page("/wiki/bees/queen.md", "Queen", None)],
            &[],
        );
        assert!(is_kimun_index(&text, false));
        assert!(!is_kimun_index(&format!("{text}My own line.\n"), false));
    }

    #[test]
    fn a_root_index_needs_the_okf_frontmatter() {
        let folder = VaultPath::new("/wiki/bees");
        let body = render_index(
            &folder,
            &wiki(),
            &[page("/wiki/bees/queen.md", "Queen", None)],
            &[],
        );
        assert!(!is_kimun_index(&body, true));
        assert!(!is_kimun_index(
            &format!("---\ntitle: wiki\n---\n{body}"),
            true
        ));
        // A subfolder index never has frontmatter.
        let root = render_index(&wiki(), &wiki(), &[], &[]);
        assert!(!is_kimun_index(&root, false));
    }

    #[test]
    fn a_root_index_with_an_added_frontmatter_key_is_not_kimuns() {
        let root = render_index(
            &wiki(),
            &wiki(),
            &[page("/wiki/alpha.md", "Alpha", None)],
            &[],
        );
        let added = root.replacen("---\n", "---\ndescription: My wiki.\n", 1);
        assert!(!is_kimun_index(&added, true), "{added}");
        let tags = root.replacen("\n---\n", "\ntags: [bees]\n---\n", 1);
        assert!(!is_kimun_index(&tags, true), "{tags}");
    }

    #[test]
    fn a_root_index_with_other_title_or_version_values_is_kimuns() {
        let root = render_index(
            &wiki(),
            &wiki(),
            &[page("/wiki/alpha.md", "Alpha", None)],
            &[],
        );
        let body = root.split_once("\n---\n").expect("a frontmatter block").1;
        // An old folder name, an older OKF version, other quoting, other order.
        let renamed = format!("---\nokf_version: \"0.1\"\ntitle: \"old wiki\"\n---\n{body}");
        assert!(is_kimun_index(&renamed, true), "{renamed}");
        let reordered = format!("---\ntitle: notes\nokf_version: 9\n---\n{body}");
        assert!(is_kimun_index(&reordered, true), "{reordered}");
    }
}
