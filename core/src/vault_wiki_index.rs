//! The OKF index files of a wiki on [`NoteVault`]: one `index.md` per wiki
//! folder that holds a page, built by code from the pages (design decisions
//! 24 to 29). The writer and the `stale_index` rule of `wiki check` share one
//! plan, so they always agree on what each file should say.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::VaultError;
use crate::nfs::wiki_declaration::PROP_DESCRIPTION;
use crate::nfs::VaultPath;
use crate::note::PropertyValue;
use crate::vault_wiki::value_of;
use crate::wiki::group_page_path;
use crate::wiki_okf::{okf_folder_link, okf_link_path, INDEX_NOTE, OKF_VERSION};
use crate::{NoteVault, WikiDeclaration, WikiFinding, WikiIndexReport, WikiRule};

const STALE_INDEX_MESSAGE: &str =
    "The index does not match the pages. Run kimun wiki index to rewrite it.";

/// What an index line shows of one page.
struct PageInfo {
    title: String,
    description: Option<String>,
}

/// One line of an index section, with the keys it sorts by.
struct Line {
    label: String,
    path: VaultPath,
    text: String,
}

impl NoteVault {
    /// Rewrites the wiki's index files. It writes each file whose text
    /// changes and deletes each `index.md` in a folder under the wiki folder
    /// that holds no page. The sources folder is never touched. A generated
    /// file gets no backup. Without a declaration it gives `WikiNotDeclared`.
    pub async fn wiki_index(&self) -> Result<WikiIndexReport, VaultError> {
        let declaration = self
            .wiki_declaration()
            .await?
            .ok_or(VaultError::WikiNotDeclared)?;
        self.write_index_files(&declaration, false).await
    }

    /// Runs [`Self::wiki_index`] after a change to `touched`, when it can
    /// matter: the vault has a valid declaration, and a path in `touched` lies
    /// inside the wiki folder and outside the sources folder. A deleted or
    /// moved note counts by its path. Otherwise it does nothing.
    pub async fn wiki_refresh_index(&self, touched: &[VaultPath]) -> Result<(), VaultError> {
        let declaration = match self.wiki_declaration().await {
            Ok(Some(d)) => d,
            Ok(None) | Err(VaultError::InvalidWikiDeclaration { .. }) => return Ok(()),
            Err(e) => return Err(e),
        };
        let (wiki, sources) = (declaration.wiki_path(), declaration.sources_path());
        let within = |folder: &VaultPath, path: &VaultPath| {
            folder.is_like(path) || folder.is_ancestor_of(path)
        };
        let matters = touched
            .iter()
            .map(VaultPath::flatten)
            .any(|path| within(&wiki, &path) && !within(&sources, &path));
        if matters {
            self.write_index_files(&declaration, false).await?;
        }
        Ok(())
    }

    /// The writer behind [`Self::wiki_index`], for a declaration in hand.
    /// With `backup`, each file it overwrites or deletes is backed up first.
    /// Setup (init and configure) asks for it, as an `index.md` there may be
    /// the user's own. A routine run does not: after setup the files are
    /// Kimün's, and the next run makes them again.
    pub(crate) async fn write_index_files(
        &self,
        declaration: &WikiDeclaration,
        backup: bool,
    ) -> Result<WikiIndexReport, VaultError> {
        let plan = self.planned_index_files(declaration).await?;
        let mut writer = self.clone();
        writer.backup = backup;
        let mut report = WikiIndexReport::default();
        for (path, text) in &plan {
            match self.get_note_text(path).await {
                // CRLF endings from an editor or a checkout do not count.
                Ok(current) if crate::nfs::to_lf(&current) == *text => report.unchanged += 1,
                Ok(_) => {
                    writer.save_note(path, text).await?;
                    report.written.push(path.clone());
                }
                Err(e) if e.is_not_found() => {
                    writer.create_note(path, text).await?;
                    report.written.push(path.clone());
                }
                Err(e) => return Err(e),
            }
        }
        for path in self.stray_index_files(declaration, &plan).await? {
            writer.delete_note(&path).await?;
            report.removed.push(path);
        }
        Ok(report)
    }

    /// The `stale_index` rule: one finding for each planned index file that
    /// is missing or has other text, and one for each `index.md` in a folder
    /// with no pages.
    pub(crate) async fn check_index_files(
        &self,
        declaration: &WikiDeclaration,
        findings: &mut Vec<WikiFinding>,
    ) -> Result<(), VaultError> {
        let plan = self.planned_index_files(declaration).await?;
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
        stale.extend(self.stray_index_files(declaration, &plan).await?);
        findings.extend(stale.into_iter().map(|path| WikiFinding {
            rule: WikiRule::StaleIndex,
            severity: WikiRule::StaleIndex.severity(),
            path,
            message: STALE_INDEX_MESSAGE.to_string(),
        }));
        Ok(())
    }

    /// The path and text of every index file the wiki should have. The wiki
    /// folder gets one once it exists, even with no pages. Every folder under
    /// it that holds a page at any depth gets one too. The sources folder and
    /// its notes are left out, as [`Self::wiki_pages`] leaves them out.
    pub(crate) async fn planned_index_files(
        &self,
        declaration: &WikiDeclaration,
    ) -> Result<BTreeMap<VaultPath, String>, VaultError> {
        let wiki = declaration.wiki_path();
        if !self.exists(&wiki).await {
            return Ok(BTreeMap::new());
        }
        let mut pages = BTreeMap::new();
        let mut folders = BTreeSet::from([wiki.clone()]);
        for page in self.wiki_pages(declaration).await? {
            let (title, properties) = self.title_and_properties(&page).await?;
            let description = match value_of(&properties, PROP_DESCRIPTION) {
                Some(PropertyValue::Text(text)) => Some(one_line(text)),
                _ => None,
            }
            .filter(|text| !text.is_empty());
            let mut folder = page.get_parent_path().0;
            while wiki.is_ancestor_of(&folder) {
                folders.insert(folder.clone());
                folder = folder.get_parent_path().0;
            }
            pages.insert(
                page,
                PageInfo {
                    title: one_line(&title),
                    description,
                },
            );
        }
        let mut plan = BTreeMap::new();
        for folder in &folders {
            let index = folder.append(&VaultPath::note_path_from(INDEX_NOTE));
            let is_root = folder.is_like(&wiki);
            let own_group_page = (!is_root).then(|| group_page_path(folder));
            let page_lines = pages
                .iter()
                .filter(|(path, _)| path.get_parent_path().0.is_like(folder))
                .filter(|(path, _)| !own_group_page.as_ref().is_some_and(|g| path.is_like(g)))
                .map(|(path, info)| Line {
                    text: entry(
                        &info.title,
                        &okf_link_path(path, &index),
                        info.description.as_deref(),
                    ),
                    label: info.title.clone(),
                    path: path.clone(),
                })
                .collect();
            let topic_lines = folders
                .iter()
                .filter(|sub| !sub.is_like(folder) && sub.get_parent_path().0.is_like(folder))
                .map(|sub| {
                    let group_page = group_page_path(sub);
                    let info = pages
                        .iter()
                        .find(|(path, _)| path.is_like(&group_page))
                        .map(|(_, info)| info);
                    let label = info.map_or_else(|| sub.get_name(), |i| i.title.clone());
                    let description = info.and_then(|i| i.description.as_deref());
                    Line {
                        text: entry(&label, &okf_folder_link(sub, &index), description),
                        label,
                        path: sub.clone(),
                    }
                })
                .collect();
            let body = [section("Pages", page_lines), section("Topics", topic_lines)]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("\n");
            let text = if is_root {
                let gap = if body.is_empty() { "" } else { "\n" };
                format!(
                    "---\nokf_version: \"{OKF_VERSION}\"\ntitle: \"{}\"\n---\n{gap}{body}",
                    wiki.get_name()
                )
            } else {
                body
            };
            plan.insert(index, text);
        }
        Ok(plan)
    }

    /// The `index.md` notes under the wiki folder that the plan does not
    /// name: they sit in a folder with no pages. Notes in the sources folder
    /// are not Kimün's files and are never listed.
    async fn stray_index_files(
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

/// One index line: `* [label](link)`, then ` - description` when there is one.
/// The label is escaped.
pub(crate) fn entry(label: &str, link: &str, description: Option<&str>) -> String {
    let label = escape_label(label);
    match description {
        Some(description) => format!("* [{label}]({link}) - {description}"),
        None => format!("* [{label}]({link})"),
    }
}

/// A `# heading` section with its lines sorted by label, case-insensitive,
/// then by path. `None` when it has no lines.
fn section(heading: &str, mut lines: Vec<Line>) -> Option<String> {
    if lines.is_empty() {
        return None;
    }
    lines.sort_by(|a, b| (a.label.to_lowercase(), &a.path).cmp(&(b.label.to_lowercase(), &b.path)));
    let mut text = format!("# {heading}\n");
    for line in lines {
        text.push_str(&line.text);
        text.push('\n');
    }
    Some(text)
}
