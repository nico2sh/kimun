//! The regroup on [`NoteVault`]: moves wiki pages into subfolders by topic
//! and writes a group page for each folder, after one user confirmation
//! (ADR 0067, ADR 0068). The whole plan is checked before the first move. A
//! failure after that keeps the moves that ran, and a second run of the same
//! plan finishes the rest, because a page already in place is skipped.

use std::collections::{BTreeSet, HashSet};

use chrono::{DateTime, Utc};

use crate::error::{FSError, VaultError};
use crate::nfs::wiki_declaration::{is_reserved_note, PROP_DESCRIPTION, PROP_GENERATED, PROP_TYPE};
use crate::nfs::{self, VaultPath};
use crate::note::properties::{NoteProperties, YamlNode};
use crate::note::{FrontmatterFormat, LinkType, NoteDetails, PropertyValue};
use crate::note_rename::NoteRename;
use crate::vault_wiki_index::{entry as index_entry, one_line};
use crate::wiki::{cut_text, group_page_path, is_group_page, regroup_target, split_parent_target};
use crate::wiki_okf::{generated_node, okf_link_path, page_title};
use crate::{
    ActionEffect, LinkResolution, NoteChange, NoteVault, ResultType, VaultBrowseOptionsBuilder,
};

/// One folder of a regroup: a direct child of the wiki folder, the
/// description of its group page, and the pages that move into it.
#[derive(Debug, Clone, PartialEq)]
pub struct RegroupFolder {
    /// The folder, a direct child of the wiki folder.
    pub folder: VaultPath,
    /// The `description` of the folder's group page. Must not be blank.
    pub description: String,
    /// The wiki pages that move into the folder, by their current path.
    pub pages: Vec<VaultPath>,
}

/// The old group page of a split. It moves to the top of the wiki folder
/// with the same name and links the new group pages. It is never deleted.
#[derive(Debug, Clone, PartialEq)]
pub struct RegroupParent {
    /// The group page `<wiki>/<f>/<f>` of the folder that splits.
    pub group_page: VaultPath,
    /// Its new `description`. Must not be blank.
    pub description: String,
}

/// The full map of a regroup: which pages go into which folder, and, for a
/// split, the old group page. Pages left out stay where they are.
#[derive(Debug, Clone, PartialEq)]
pub struct RegroupPlan {
    /// The folders, in the order the moves run.
    pub folders: Vec<RegroupFolder>,
    /// The old group page of a split, or `None` for a flat wiki.
    pub parent: Option<RegroupParent>,
}

/// What a regroup would do, for the confirmation card.
#[derive(Debug, Clone, PartialEq)]
pub struct RegroupPreview {
    /// The pages that move. A page already in place is not counted.
    pub pages: usize,
    /// The folders of the plan.
    pub folders: usize,
    /// The notes outside the wiki folder whose text a move changes.
    pub outside_notes: usize,
    /// One line per moving page, in plan order: `<page> to <folder>`.
    /// Then one line per folder, in plan order, with the description its
    /// group page gets, and for a split one line for the old group page.
    /// Each description is cut to 40 characters.
    pub lines: Vec<String>,
}

/// The longest description a line of [`RegroupPreview::lines`] shows,
/// `...` included.
const PREVIEW_DESCRIPTION_CHARS: usize = 40;

/// The OKF `type` of a group page the regroup writes. An existing `type`
/// stays as it is.
const GROUP_PAGE_TYPE: &str = "Topic";

/// One page move of a checked plan.
struct Move {
    from: VaultPath,
    to: VaultPath,
    folder: VaultPath,
}

/// One folder of a checked plan.
struct Group {
    group_page: VaultPath,
    /// Whether the group page exists before the regroup.
    exists: bool,
    title: String,
    description: String,
    /// Where each page of the group ends up, the group page left out.
    pages: Vec<VaultPath>,
}

/// The parent of a checked split.
struct Parent {
    /// Its path now, `None` when an earlier run already moved it.
    from: Option<VaultPath>,
    /// Its path at the top of the wiki folder.
    to: VaultPath,
    description: String,
}

/// A plan that passed every check, with all paths resolved.
struct Checked {
    wiki: VaultPath,
    moves: Vec<Move>,
    groups: Vec<Group>,
    parent: Option<Parent>,
    /// The folders that pages leave, to remove when they end up empty.
    vacated: Vec<VaultPath>,
}

impl NoteVault {
    /// What `plan` would do, from the current vault. It checks the plan as
    /// [`Self::regroup`] does and writes nothing.
    pub async fn regroup_preview(&self, plan: &RegroupPlan) -> Result<RegroupPreview, VaultError> {
        let vault = self.automated();
        let checked = vault.check_regroup(plan).await?;
        let mut renames: Vec<(&VaultPath, &VaultPath)> =
            checked.moves.iter().map(|m| (&m.from, &m.to)).collect();
        if let Some(Parent {
            from: Some(from),
            to,
            ..
        }) = &checked.parent
        {
            renames.push((from, to));
        }
        let mut outside = BTreeSet::new();
        for (from, to) in renames {
            let changed = NoteRename::new(
                &vault.index,
                vault.workspace_path(),
                false,
                &vault.note_locks,
            )
            .changed_notes(from, to)
            .await?;
            outside.extend(
                changed
                    .into_iter()
                    .filter(|p| !checked.wiki.is_ancestor_of(p))
                    .map(|p| p.canonical()),
            );
        }
        let cut = |s: &str| cut_text(s, PREVIEW_DESCRIPTION_CHARS);
        let mut lines: Vec<String> = checked
            .moves
            .iter()
            .map(|m| format!("{} to {}", m.from.to_bare_string(), m.folder))
            .collect();
        for group in &checked.groups {
            let page = group.group_page.to_bare_string();
            lines.push(if group.exists {
                format!(
                    "Group page {page} gets the description \"{}\"",
                    cut(&group.description)
                )
            } else {
                format!("New group page {page}: \"{}\"", cut(&group.description))
            });
        }
        if let Some(parent) = &checked.parent {
            let to = parent.to.to_bare_string();
            lines.push(match &parent.from {
                Some(from) => format!(
                    "Move {} to {to}, description \"{}\"",
                    from.to_bare_string(),
                    cut(&parent.description)
                ),
                None => format!(
                    "Parent page {to} gets the description \"{}\"",
                    cut(&parent.description)
                ),
            });
        }
        Ok(RegroupPreview {
            pages: checked.moves.len(),
            folders: plan.folders.len(),
            outside_notes: outside.len(),
            lines,
        })
    }

    /// Runs `plan` as an automated edit: checks the whole plan, moves each
    /// page with [`Self::rename_note`] (so links to it keep working), creates
    /// or updates the group page of each folder, moves the old group page of
    /// a split to the top of the wiki folder, rewrites the index notes, and
    /// removes each folder that pages left when nothing is left in it. A
    /// page already in place is skipped. A failure after the first move
    /// keeps the moves that ran.
    ///
    /// Each group page it writes gets `type: Topic` (an existing `type`
    /// stays), the plan's `description`, and a `generated` map by `actor`
    /// at the current time. It links each page with a Markdown link.
    pub async fn regroup(&self, plan: &RegroupPlan, actor: &str) -> Result<(), VaultError> {
        self.regroup_at(plan, actor, Utc::now()).await.map(|_| ())
    }

    /// [`Self::regroup`] with `generated.at` set to `now`, so a test can run
    /// a plan twice and compare the texts. It gives what it did, in order:
    /// each page it moved and the old group page of a split as a rename,
    /// each group page it wrote, and the parent page it wrote. The notes the
    /// moves rewrote the links of are not in it; see
    /// [`Self::apply_action_recorded`].
    pub(crate) async fn regroup_at(
        &self,
        plan: &RegroupPlan,
        actor: &str,
        now: DateTime<Utc>,
    ) -> Result<ActionEffect, VaultError> {
        let vault = self.automated();
        let checked = vault.check_regroup(plan).await?;
        let generated = generated_node(actor, now);
        let mut effect = ActionEffect::default();

        for m in &checked.moves {
            vault.rename_note(&m.from, &m.to).await?;
            effect.push(NoteChange::Renamed {
                from: m.from.clone(),
                to: m.to.clone(),
            });
        }
        for group in &checked.groups {
            vault
                .write_group_page(
                    &group.group_page,
                    &group.title,
                    &group.description,
                    &group.pages,
                    &generated,
                )
                .await?;
            effect.push(NoteChange::Written(group.group_page.clone()));
        }
        if let Some(parent) = &checked.parent {
            if let Some(from) = &parent.from {
                vault.rename_note(from, &parent.to).await?;
                effect.push(NoteChange::Renamed {
                    from: from.clone(),
                    to: parent.to.clone(),
                });
            }
            let group_pages: Vec<VaultPath> = checked
                .groups
                .iter()
                .map(|g| g.group_page.clone())
                .collect();
            let title = parent.to.get_clean_name();
            vault
                .write_group_page(
                    &parent.to,
                    &title,
                    &parent.description,
                    &group_pages,
                    &generated,
                )
                .await?;
            // In place: the move above, or an earlier run, put it there.
            effect.push(NoteChange::Changed(parent.to.clone()));
        }
        // Before the folders go: the index rewrite deletes the `index.md` of
        // each folder with no page left, so it does not keep the folder.
        vault.wiki_index().await?;
        for folder in &checked.vacated {
            vault.remove_if_empty(folder).await?;
        }
        Ok(effect)
    }

    /// Checks the whole plan against the vault and resolves its paths.
    /// Nothing is written.
    async fn check_regroup(&self, plan: &RegroupPlan) -> Result<Checked, VaultError> {
        let declaration = self
            .wiki_declaration()
            .await?
            .ok_or(VaultError::WikiNotDeclared)?;
        let wiki = declaration.wiki_path();
        let sources = declaration.sources_path();
        if plan.folders.is_empty() {
            return Err(plan_error(&wiki, "The regroup names no folder."));
        }

        let parent_page = plan.parent.as_ref().map(|p| as_note(&p.group_page));
        let parent_folder = parent_page.as_ref().map(|p| p.get_parent_path().0);

        let mut folders_seen = HashSet::new();
        let mut pages_seen = HashSet::new();
        let mut plan_pages: Vec<VaultPath> = Vec::new();
        let mut targets_seen = HashSet::new();
        let mut vacated: Vec<VaultPath> = Vec::new();
        let mut moves = Vec::new();
        let mut groups = Vec::new();

        for entry in &plan.folders {
            let folder = entry.folder.flatten();
            if folder.is_at_or_below(&sources) {
                return Err(plan_error(
                    &folder,
                    &format!(
                        "is the sources folder {sources} or inside it. A regroup moves wiki pages into wiki folders."
                    ),
                ));
            }
            if folder.is_note_file() || !folder.get_parent_path().0.is_like(&wiki) {
                return Err(plan_error(
                    &folder,
                    &format!("is not a folder directly inside the wiki folder {wiki}."),
                ));
            }
            // The group page of a folder has the folder's name, and OKF
            // reserves `index.md` and `log.md`.
            if is_reserved_note(&group_page_path(&folder)) {
                return Err(plan_error(
                    &folder,
                    "is named index or log, and OKF reserves those names. Pick another folder name.",
                ));
            }
            if !folders_seen.insert(folder.canonical()) {
                return Err(plan_error(&folder, "is listed twice in the regroup."));
            }
            if parent_folder.as_ref().is_some_and(|f| f.is_like(&folder)) {
                return Err(plan_error(
                    &folder,
                    "is the folder that the split empties. Pick a new folder name.",
                ));
            }
            require_description(&entry.description, &format!("The folder {folder}"))?;
            if entry.pages.is_empty() {
                return Err(plan_error(&folder, "has no pages."));
            }
            let group_page = group_page_path(&folder);
            let group_page_exists = self.exists(&group_page).await;
            if group_page_exists {
                self.check_property_edit(&group_page, &entry.description)
                    .await?;
            }

            let mut group_pages = Vec::new();
            for page in &entry.pages {
                let page = as_note(page);
                if !declaration.is_page(&page) {
                    return Err(plan_error(
                        &page,
                        &format!(
                            "is not a wiki page. A regroup moves only the pages inside {wiki}, not the sources, an index, the log or the schema note."
                        ),
                    ));
                }
                let listed_as_parent = parent_page.as_ref().is_some_and(|p| p.is_like(&page));
                if listed_as_parent || !pages_seen.insert(page.canonical()) {
                    return Err(plan_error(&page, "is listed twice in the regroup."));
                }
                plan_pages.push(page.clone());
                let target = regroup_target(&folder, &page);
                if !target.is_like(&group_page) {
                    group_pages.push(target.clone());
                }
                if page.is_like(&target) {
                    continue;
                }
                let left = page.get_parent_path().0;
                if !left.is_like(&wiki) && !vacated.iter().any(|v| v.is_like(&left)) {
                    vacated.push(left);
                }
                if !self.exists(&page).await {
                    // An earlier run of the same plan moved it.
                    if self.exists(&target).await {
                        continue;
                    }
                    return Err(VaultError::VaultPathNotFound {
                        path: page.to_bare_string(),
                    });
                }
                if target.is_like(&group_page) {
                    return Err(plan_error(
                        &page,
                        &format!(
                            "has the name of the folder {folder}, so it would take the place of its group page."
                        ),
                    ));
                }
                if self.exists(&target).await {
                    return Err(plan_error(
                        &target,
                        &format!(
                            "already holds a note, so {} cannot move there.",
                            page.to_bare_string()
                        ),
                    ));
                }
                if !targets_seen.insert(target.canonical()) {
                    return Err(plan_error(
                        &target,
                        "is where two pages of the regroup would move.",
                    ));
                }
                self.ensure_rename_not_protected(&page).await?;
                self.ensure_not_protected(&target).await?;
                moves.push(Move {
                    from: page,
                    to: target,
                    folder: folder.clone(),
                });
            }
            self.check_group_page_name(&folder, &group_page).await?;
            groups.push(Group {
                group_page,
                exists: group_page_exists,
                title: folder.get_name(),
                description: entry.description.trim().to_string(),
                pages: group_pages,
            });
        }

        let parent = match (&plan.parent, parent_page) {
            (Some(entry), Some(page)) => {
                let group_pages: Vec<&VaultPath> = groups.iter().map(|g| &g.group_page).collect();
                let parent = self
                    .check_parent(&wiki, &page, &entry.description, &group_pages)
                    .await?;
                self.check_split_covers_folder(&page, &plan_pages).await?;
                Some(parent)
            }
            _ => None,
        };
        if let Some(folder) = parent_folder.filter(|_| parent.is_some()) {
            if !vacated.iter().any(|v| v.is_like(&folder)) {
                vacated.push(folder);
            }
        }
        // The folders of the plan get a group page, so they never end empty.
        vacated.retain(|v| !folders_seen.contains(&v.canonical()));

        Ok(Checked {
            wiki,
            moves,
            groups,
            parent,
            vacated,
        })
    }

    /// Refuses a new group page whose name another note in the vault has,
    /// because every link by that name would then match two notes. The group
    /// page itself (a second run) is no conflict.
    async fn check_group_page_name(
        &self,
        folder: &VaultPath,
        group_page: &VaultPath,
    ) -> Result<(), VaultError> {
        let namesake = self
            .index
            .search_note_by_name(group_page.get_name())
            .await?
            .into_iter()
            .map(|(entry, _)| entry.path)
            .find(|path| !path.is_like(group_page));
        if let Some(note) = namesake {
            return Err(plan_error(
                folder,
                &format!(
                    "needs the group page {group_page}, but the note {note} already has that name, so links by that name would match two notes. Pick another folder name, or rename {note} first."
                ),
            ));
        }
        Ok(())
    }

    /// Checks the old group page of a split. `group_pages` are the group
    /// pages of the plan's folders.
    async fn check_parent(
        &self,
        wiki: &VaultPath,
        page: &VaultPath,
        description: &str,
        group_pages: &[&VaultPath],
    ) -> Result<Parent, VaultError> {
        if !is_group_page(wiki, page) {
            return Err(plan_error(
                page,
                "is not a group page. A group page has the name of its folder and lives in it, directly inside the wiki folder.",
            ));
        }
        require_description(
            description,
            &format!("The group page {}", page.to_bare_string()),
        )?;
        let to = split_parent_target(page);
        let from = if self.exists(page).await {
            if self.exists(&to).await {
                return Err(plan_error(
                    &to,
                    &format!(
                        "already holds a note, so the group page {} cannot move there.",
                        page.to_bare_string()
                    ),
                ));
            }
            self.ensure_rename_not_protected(page).await?;
            self.ensure_not_protected(&to).await?;
            self.check_property_edit(page, description).await?;
            Some(page.clone())
        } else if self.exists(&to).await
            && !self.holds_notes(&page.get_parent_path().0).await?
            && self.any_exists(group_pages).await
        {
            // An earlier run of the same plan moved it and emptied its
            // folder. That run wrote the new group pages before the move.
            self.check_property_edit(&to, description).await?;
            None
        } else if self.exists(&to).await {
            // The note at the top is another note: the folder still holds
            // pages, or none of the new group pages exist, so the group page
            // never moved out of it.
            return Err(plan_error(
                page,
                "does not exist, so it cannot be the old group page of the split. Name the group page that the folder holds.",
            ));
        } else {
            return Err(VaultError::VaultPathNotFound {
                path: page.to_bare_string(),
            });
        };
        Ok(Parent {
            from,
            to,
            description: description.trim().to_string(),
        })
    }

    /// Refuses a split that does not empty the folder of `parent`, its old
    /// group page. At least one page of the plan must come from that folder,
    /// and every note in it but `parent` and the index and log notes must be
    /// one of `plan_pages`. A page
    /// left behind would keep the folder without a group page, and a second
    /// run of the plan would then fail.
    async fn check_split_covers_folder(
        &self,
        parent: &VaultPath,
        plan_pages: &[VaultPath],
    ) -> Result<(), VaultError> {
        let folder = parent.get_parent_path().0;
        if !plan_pages.iter().any(|p| folder.is_ancestor_of(p)) {
            return Err(plan_error(
                parent,
                &format!(
                    "is the old group page of the split, but no page of the regroup comes from its folder {folder}. Name the group page of the folder that the split empties."
                ),
            ));
        }
        if !nfs::is_directory(self.workspace_path(), &folder).await? {
            return Ok(());
        }
        let options = VaultBrowseOptionsBuilder::new(&folder)
            .recursive(true)
            .build();
        let mut missing: Vec<String> = self
            .browse_vault(options)
            .await?
            .into_iter()
            .filter(|e| matches!(e.rtype, ResultType::Note(_)))
            .map(|e| e.path)
            .filter(|p| !p.is_like(parent) && !is_reserved_note(p))
            .filter(|p| !plan_pages.iter().any(|q| q.is_like(p)))
            .map(|p| p.to_bare_string())
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        missing.sort();
        Err(plan_error(
            &folder,
            &format!(
                "is the folder that the split empties, but the regroup leaves out {}. Put every page of the folder in a new folder.",
                missing.join(", ")
            ),
        ))
    }

    /// Refuses an existing group page whose frontmatter would refuse the
    /// `type`, `description` or `generated` edit. The edit runs in memory
    /// only, with a placeholder actor.
    async fn check_property_edit(
        &self,
        path: &VaultPath,
        description: &str,
    ) -> Result<(), VaultError> {
        let text = nfs::to_lf(&self.get_note_text(path).await?);
        let generated = generated_node("kimun", Utc::now());
        set_group_properties(path, &text, description, &generated).map(|_| ())
    }

    /// Creates the group page at `path`, or updates the one there: sets its
    /// `type` when it has none, its `description` and its `generated`, and
    /// adds a list item `* [Title](link)` for each of `pages` that it does not
    /// link yet. Text it already has stays. Writes nothing when nothing
    /// changes.
    async fn write_group_page(
        &self,
        path: &VaultPath,
        title: &str,
        description: &str,
        pages: &[VaultPath],
        generated: &YamlNode,
    ) -> Result<(), VaultError> {
        let exists = self.exists(path).await;
        let (before, linked) = if exists {
            let text = nfs::to_lf(&self.get_note_text(path).await?);
            let linked = self.linked_notes(path, &text).await?;
            (text, linked)
        } else {
            (format!("# {title}\n\n"), Vec::new())
        };
        let mut text = set_group_properties(path, &before, description, generated)?;
        let mut items = String::new();
        for page in pages {
            if linked.iter().any(|l| l.is_like(page)) {
                continue;
            }
            let link = okf_link_path(page, path);
            let page_text = self.get_note_text(page).await?;
            let label = one_line(&page_title(&page_text, page));
            items.push_str(&index_entry(&label, &link, None));
            items.push('\n');
        }
        if !items.is_empty() {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&items);
        }
        if !exists {
            self.create_note(path, text).await?;
        } else if text != before {
            self.save_note(path, text).await?;
        }
        Ok(())
    }

    /// The notes that `text`, the text of the note at `path`, links to.
    /// Ambiguous and missing links are left out.
    async fn linked_notes(
        &self,
        path: &VaultPath,
        text: &str,
    ) -> Result<Vec<VaultPath>, VaultError> {
        let note = NoteDetails::new(path, text);
        let (_, links) = note.get_markdown_and_links();
        let mut linked = Vec::new();
        for link in links {
            let LinkType::Note(target) = link.ltype else {
                continue;
            };
            if let LinkResolution::Note(entry, _) = self.resolve_note_target(&target).await? {
                linked.push(entry.path);
            }
        }
        Ok(linked)
    }

    /// Whether any of `paths` exists.
    async fn any_exists(&self, paths: &[&VaultPath]) -> bool {
        for path in paths {
            if self.exists(path).await {
                return true;
            }
        }
        false
    }

    /// Whether `folder` exists and holds a note at any depth. An index or
    /// log note does not count: the index rewrite deletes a stale one.
    async fn holds_notes(&self, folder: &VaultPath) -> Result<bool, VaultError> {
        if !nfs::is_directory(self.workspace_path(), folder).await? {
            return Ok(false);
        }
        let options = VaultBrowseOptionsBuilder::new(folder)
            .recursive(true)
            .build();
        Ok(self
            .browse_vault(options)
            .await?
            .iter()
            .any(|e| matches!(e.rtype, ResultType::Note(_)) && !is_reserved_note(&e.path)))
    }

    /// Removes `folder` when a non-recursive browse finds nothing in it and
    /// the disk agrees (a hidden file keeps it). A missing folder is left.
    async fn remove_if_empty(&self, folder: &VaultPath) -> Result<(), VaultError> {
        if !nfs::is_directory(self.workspace_path(), folder).await? {
            return Ok(());
        }
        let options = VaultBrowseOptionsBuilder::new(folder)
            .recursive(false)
            .build();
        let holds_anything = self
            .browse_vault(options)
            .await?
            .iter()
            .any(|e| !e.path.is_like(folder) || !matches!(e.rtype, ResultType::Directory));
        if holds_anything {
            return Ok(());
        }
        if nfs::delete_empty_directory(self.workspace_path(), folder).await? {
            self.index
                .delete_directories(std::slice::from_ref(folder))
                .await?;
        }
        Ok(())
    }
}

/// `path` as a note path: the note extension added when it is missing.
fn as_note(path: &VaultPath) -> VaultPath {
    VaultPath::new(path.flatten().to_string_with_ext())
}

/// Refuses a blank description. `what` names its owner.
fn require_description(description: &str, what: &str) -> Result<(), VaultError> {
    if description.trim().is_empty() {
        return Err(VaultError::InvalidProperty {
            key: PROP_DESCRIPTION.to_string(),
            message: format!("{what} has no description. A regroup needs one for each new folder and for the old group page of a split."),
        });
    }
    Ok(())
}

/// A refused plan: `path` and what is wrong with it.
fn plan_error(path: &VaultPath, message: &str) -> VaultError {
    VaultError::FSError(FSError::InvalidPath {
        path: path.to_bare_string(),
        message: message.to_string(),
    })
}

/// `text` with `type` set when it has none, and `description` and
/// `generated` set. A new block is YAML, so the description is quoted when
/// YAML needs it. Every other key keeps its text.
fn set_group_properties(
    path: &VaultPath,
    text: &str,
    description: &str,
    generated: &YamlNode,
) -> Result<String, VaultError> {
    let error = |key: &'static str| move |e| NoteVault::frontmatter_error(path, key, e);
    let mut text = text.to_string();
    if !NoteProperties::new(&text, FrontmatterFormat::Yaml).has_key(PROP_TYPE) {
        text = NoteProperties::new(&text, FrontmatterFormat::Yaml)
            .set(PROP_TYPE, &PropertyValue::Text(GROUP_PAGE_TYPE.to_string()))
            .map_err(error(PROP_TYPE))?;
    }
    text = NoteProperties::new(&text, FrontmatterFormat::Yaml)
        .set(
            PROP_DESCRIPTION,
            &PropertyValue::Text(description.trim().to_string()),
        )
        .map_err(error(PROP_DESCRIPTION))?;
    NoteProperties::new(&text, FrontmatterFormat::Yaml)
        .set_node(PROP_GENERATED, generated)
        .map_err(error(PROP_GENERATED))
}
