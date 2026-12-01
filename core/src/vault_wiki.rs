//! Wiki mode on [`NoteVault`]. This file reads the declaration in
//! `.kimun/wiki.toml`. It also holds the four wiki operations: init, stamp,
//! catalogue and check. The public types and pure helpers are in `wiki.rs`.

use std::collections::{BTreeMap, HashSet};

use crate::error::{FSError, VaultError};
use crate::nfs::wiki_declaration::{self, PROP_SOURCES, PROP_SUMMARY, PROP_TYPE, PROP_UPDATED};
use crate::nfs::{self, VaultPath};
use crate::note::properties::NoteProperties;
use crate::note::property_keys_match;
use crate::note::{
    FrontmatterFormat, LinkType, NoteDetails, NoteTarget, PropertyEntry, PropertyValue,
};
use crate::wiki::{
    body_hash, clip_title, is_stale, log_template, schema_template, source_slug, with_heading,
    CATALOGUE_CAP, CATALOGUE_SUMMARY_CHARS, OVERVIEW_SAMPLE_TITLES, SOURCE_URL,
};
use crate::{
    Catalogue, CatalogueEntry, CatalogueGroup, CatalogueView, LinkResolution, NoteVault,
    ResultType, SaveSourceRequest, SkippedSource, StampReport, VaultBrowseOptionsBuilder,
    WikiDeclaration, WikiFinding, WikiInitEntry, WikiInitOptions, WikiInitReport, WikiReport,
    WikiRule,
};

const CONTENT_HASH: &str = "content_hash";
const DECLARATION_LABEL: &str = ".kimun/wiki.toml";
const INGESTED_AT: &str = "ingested_at";
const CONTENT_TYPE: &str = "content_type";

impl NoteVault {
    /// The vault's wiki declaration, or `None` when the vault is not a wiki.
    /// A file that does not parse, or breaks a declaration rule, gives
    /// `InvalidWikiDeclaration`.
    pub async fn wiki_declaration(&self) -> Result<Option<WikiDeclaration>, VaultError> {
        let declaration = match wiki_declaration::read_wiki_declaration(self.workspace_path()).await
        {
            Ok(d) => d,
            Err(FSError::SerializationError(message)) => {
                return Err(invalid(message));
            }
            Err(e) => return Err(e.into()),
        };
        if let Some(d) = &declaration {
            d.validate().map_err(invalid)?;
        }
        Ok(declaration)
    }

    /// Sets up a wiki. It never overwrites. When a declaration exists, it
    /// keeps it, ignores `options`, and creates only the folders and notes the
    /// declaration names that are missing. Otherwise it checks the new
    /// declaration, writes it, and creates the two folders, the schema note
    /// and the log note.
    pub async fn wiki_init(&self, options: WikiInitOptions) -> Result<WikiInitReport, VaultError> {
        let mut report = WikiInitReport::default();
        let declaration = match self.wiki_declaration().await? {
            Some(d) => {
                report.entries.push(WikiInitEntry {
                    what: DECLARATION_LABEL.to_string(),
                    created: false,
                });
                d
            }
            None => {
                let defaults = WikiDeclaration::defaults();
                let d = WikiDeclaration::with_folders(
                    &options.sources.unwrap_or_else(|| defaults.sources_path()),
                    &options.wiki.unwrap_or_else(|| defaults.wiki_path()),
                );
                d.validate().map_err(invalid)?;
                wiki_declaration::write_wiki_declaration(self.workspace_path(), &d).await?;
                report.entries.push(WikiInitEntry {
                    what: DECLARATION_LABEL.to_string(),
                    created: true,
                });
                d
            }
        };
        self.ensure_wiki_layout(&declaration, &mut report).await?;
        Ok(report)
    }

    /// Sets the wiki declaration to `declaration`, from a settings screen.
    /// Unlike [`Self::wiki_init`] it replaces an existing declaration. It
    /// checks the declaration, cleans the property list, creates the folders
    /// and notes that are missing, and writes `.kimun/wiki.toml` last. It
    /// never reads the old file, so a broken file can be replaced. It never
    /// moves, renames or deletes a folder or a note. When a step fails, the
    /// old file is not changed.
    pub async fn wiki_configure(
        &self,
        declaration: WikiDeclaration,
    ) -> Result<WikiInitReport, VaultError> {
        let mut declaration = declaration;
        let mut properties: Vec<String> = Vec::new();
        for name in &declaration.required_properties {
            if name.trim().is_empty() {
                continue;
            }
            let key = Self::property_key(name)?;
            if !properties.iter().any(|p| property_keys_match(p, &key)) {
                properties.push(key);
            }
        }
        declaration.required_properties = properties;
        declaration.validate().map_err(invalid)?;
        let mut report = WikiInitReport::default();
        self.ensure_wiki_layout(&declaration, &mut report).await?;
        wiki_declaration::write_wiki_declaration(self.workspace_path(), &declaration).await?;
        Ok(report)
    }

    /// Creates the sources and wiki folders and the schema and log notes
    /// that are missing, and adds one report entry for each. It keeps what
    /// exists. `create_note` makes the parent folder of a note.
    async fn ensure_wiki_layout(
        &self,
        declaration: &WikiDeclaration,
        report: &mut WikiInitReport,
    ) -> Result<(), VaultError> {
        for folder in [declaration.sources_path(), declaration.wiki_path()] {
            let created = match self.create_directory(&folder).await {
                Ok(_) => true,
                // A plain file in the way also reads as "exists". It is not a
                // folder, so it is an error. Never report it as kept.
                Err(VaultError::DirectoryExists { .. })
                    if nfs::is_directory(self.workspace_path(), &folder).await? =>
                {
                    false
                }
                Err(e) => return Err(e),
            };
            report.entries.push(WikiInitEntry {
                what: format!("folder {folder}"),
                created,
            });
        }
        let notes = [
            (declaration.schema_path(), schema_template(declaration)),
            (declaration.log_path(), log_template()),
        ];
        for (path, text) in notes {
            let created = match self.create_note(&path, text).await {
                Ok(_) => true,
                Err(VaultError::NoteExists { .. }) => false,
                Err(e) => return Err(e),
            };
            report.entries.push(WikiInitEntry {
                what: format!("note {path}"),
                created,
            });
        }
        Ok(())
    }

    /// Saves `request` as a new, stamped note in the sources folder. The path
    /// is the folder plus the local day and a slug of the title. When that
    /// name is taken, a free one is picked. The note gets `source_url`,
    /// `ingested_at`, `content_type` and `content_hash`, so `wiki check` finds
    /// it stamped and unmodified. Source protection allows this, because the
    /// note is new. It returns the path used. Without a declaration it gives
    /// `WikiNotDeclared`. This makes no network call. It only saves the text
    /// it gets.
    pub async fn save_source(&self, request: &SaveSourceRequest) -> Result<VaultPath, VaultError> {
        self.save_source_on(chrono::Local::now().date_naive(), request)
            .await
    }

    /// [`Self::save_source`] with `today` as the day in the path and in
    /// `ingested_at`.
    pub(crate) async fn save_source_on(
        &self,
        today: chrono::NaiveDate,
        request: &SaveSourceRequest,
    ) -> Result<VaultPath, VaultError> {
        let declaration = self
            .wiki_declaration()
            .await?
            .ok_or(VaultError::WikiNotDeclared)?;
        let title = clip_title(request.title.as_deref(), &request.url, "source");
        let slug = source_slug(&title, &request.url);
        let name = VaultPath::note_path_from(format!("{}-{slug}", today.format("%Y-%m-%d")));
        let path = declaration.sources_path().append(&name);

        let body = with_heading(&request.markdown, &title);
        // The hash covers the text below the frontmatter. Build the block
        // with a placeholder, hash the whole text, then build it again with
        // the real hash. A body that starts with `---` is read as body, as
        // the block is closed before it.
        let with_hash = |hash: &str| -> Result<String, VaultError> {
            let mut text = String::new();
            let values = [
                (SOURCE_URL, PropertyValue::Text(request.url.clone())),
                (INGESTED_AT, PropertyValue::Date(today)),
                (
                    CONTENT_TYPE,
                    PropertyValue::Text(request.content_type.clone()),
                ),
                (CONTENT_HASH, PropertyValue::Text(hash.to_string())),
            ];
            for (key, value) in &values {
                text = NoteProperties::new(&text, FrontmatterFormat::Yaml)
                    .set(key, value)
                    .map_err(|e| Self::frontmatter_error(&path, key, e))?;
            }
            Ok(text)
        };
        let hash = body_hash(&format!("{}{body}", with_hash(&"0".repeat(16))?));
        let text = format!("{}{body}", with_hash(&hash)?);
        self.create_note_avoiding_conflicts(&path, text).await
    }

    /// Stamps every source that has no `content_hash`: sets `content_hash` to
    /// the hash of its body and, when `ingested_at` is absent, sets it to the
    /// local day. It writes past source protection and backs up first. Sources
    /// that already have a `content_hash` are left alone. A source whose
    /// frontmatter does not parse is left alone and listed in `skipped`.
    pub async fn wiki_stamp(&self) -> Result<StampReport, VaultError> {
        // The local day, not the UTC day. An agent writes `updated` with the
        // local date. A UTC date can be one day ahead in the evening west of
        // UTC, and then every page that cites the source looks stale.
        self.wiki_stamp_on(chrono::Local::now().date_naive()).await
    }

    /// [`Self::wiki_stamp`] with `today` as the ingest date.
    pub(crate) async fn wiki_stamp_on(
        &self,
        today: chrono::NaiveDate,
    ) -> Result<StampReport, VaultError> {
        let declaration = self
            .wiki_declaration()
            .await?
            .ok_or(VaultError::WikiNotDeclared)?;
        let mut report = StampReport::default();
        for path in self.notes_under(&declaration.sources_path()).await? {
            match self.stamp_note(&path, today).await? {
                Stamp::Written => report.stamped.push(path),
                Stamp::AlreadyStamped => {}
                Stamp::BrokenFrontmatter => report.skipped.push(SkippedSource {
                    path,
                    reason: "The frontmatter does not parse. Fix it by hand, then stamp again."
                        .to_string(),
                }),
                Stamp::Uneditable(key) => report.skipped.push(SkippedSource {
                    path,
                    reason: format!(
                        "The frontmatter cannot be edited to add {key}. Rewrite it as plain key: value lines, then stamp again."
                    ),
                }),
            }
        }
        Ok(report)
    }

    /// The wiki catalogue. The log and schema notes are left out.
    ///
    /// With a `group` folder, the result is that group's pages without the
    /// group page. Without one, it is every page. Either way `total` counts
    /// the pages and `entries` keeps the first `limit`. Without a `group`
    /// and with more pages than `limit`, the result is an overview of the
    /// groups instead, unless the pages form one group only: then it is
    /// the first `limit` pages, as an overview of one group says nothing.
    pub async fn wiki_catalogue(
        &self,
        group: Option<&VaultPath>,
        limit: usize,
    ) -> Result<CatalogueView, VaultError> {
        let declaration = self
            .wiki_declaration()
            .await?
            .ok_or(VaultError::WikiNotDeclared)?;
        let wiki = declaration.wiki_path();
        let mut pages = self.wiki_pages(&declaration).await?;
        if let Some(group) = group {
            pages.retain(|p| group_folder_of(&wiki, p).is_like(group) && !group_page_of(&wiki, p));
        } else if pages.len() > limit {
            let mut folders = pages.iter().map(|p| group_folder_of(&wiki, p).canonical());
            let first = folders.next();
            if folders.any(|f| Some(&f) != first.as_ref()) {
                return self.catalogue_overview(&wiki, pages).await;
            }
        }
        let total = pages.len();
        let mut entries = Vec::new();
        for path in pages.into_iter().take(limit) {
            let group = group_folder_of(&wiki, &path);
            let (title, properties) = self.title_and_properties(&path).await?;
            entries.push(CatalogueEntry {
                title,
                summary: text_property(&properties, PROP_SUMMARY),
                page_type: text_property(&properties, PROP_TYPE),
                group,
                path,
            });
        }
        Ok(CatalogueView::Pages(Catalogue { entries, total }))
    }

    /// The overview of `pages`, which are sorted by path.
    async fn catalogue_overview(
        &self,
        wiki: &VaultPath,
        pages: Vec<VaultPath>,
    ) -> Result<CatalogueView, VaultError> {
        let total = pages.len();
        let mut folders: BTreeMap<VaultPath, Vec<VaultPath>> = BTreeMap::new();
        let mut group_pages: BTreeMap<VaultPath, VaultPath> = BTreeMap::new();
        for page in pages {
            let folder = group_folder_of(wiki, &page);
            if group_page_of(wiki, &page) {
                folders.entry(folder.clone()).or_default();
                group_pages.insert(folder, page);
            } else {
                folders.entry(folder).or_default().push(page);
            }
        }
        let mut groups = Vec::new();
        for (folder, members) in folders {
            let group_page = group_pages.remove(&folder);
            let mut summary = None;
            if let Some(page) = &group_page {
                let (_, properties) = self.title_and_properties(page).await?;
                summary = text_property(&properties, PROP_SUMMARY);
            }
            let mut sample_titles = Vec::new();
            if summary.is_none() {
                for page in members.iter().take(OVERVIEW_SAMPLE_TITLES) {
                    sample_titles.push(self.title_and_properties(page).await?.0);
                }
            }
            groups.push(CatalogueGroup {
                folder,
                group_page,
                summary,
                pages: members.len(),
                sample_titles,
            });
        }
        Ok(CatalogueView::Overview { groups, total })
    }

    /// The title of a note and its frontmatter properties.
    async fn title_and_properties(
        &self,
        path: &VaultPath,
    ) -> Result<(String, Vec<PropertyEntry>), VaultError> {
        let text = self.get_note_text(path).await?;
        let properties = NoteDetails::properties_of(text.clone());
        Ok((NoteDetails::get_title_from_text(&text), properties))
    }

    /// Checks the vault against the wiki rules. It makes no change.
    ///
    /// With a declaration, the wiki pages get the orphan, link, required
    /// property, `sources` and stale page rules, and the sources get the
    /// `content_hash` rules. Without one, every note outside the journal and
    /// inbox folders gets the orphan and link rules. Findings sort by rule,
    /// then by path.
    pub async fn wiki_check(&self) -> Result<WikiReport, VaultError> {
        let declaration = self.wiki_declaration().await?;
        let mut findings = Vec::new();
        let mut notes_checked = 0;
        match &declaration {
            Some(d) => {
                let wiki = d.wiki_path();
                let mut groups: BTreeMap<VaultPath, (usize, bool)> = BTreeMap::new();
                for path in self.wiki_pages(d).await? {
                    let page = self.load_note(&path).await?;
                    let is_group_page = group_page_of(&wiki, &path);
                    let links = self.check_links(&page, &mut findings).await?;
                    let kind = if is_group_page {
                        PageKind::Group
                    } else if is_parent_page(&wiki, &path, &links.targets) {
                        PageKind::Parent
                    } else {
                        PageKind::Plain
                    };
                    if kind == PageKind::Plain && !links.linked_from_another {
                        findings.push(orphan(&path));
                    }
                    self.check_page(d, &page, kind, &mut findings).await?;
                    notes_checked += 1;
                    let folder = group_folder_of(&wiki, &path);
                    let (size, has_group_page) = groups.entry(folder).or_default();
                    if is_group_page {
                        *has_group_page = true;
                    } else {
                        *size += 1;
                    }
                }
                for (folder, (size, has_group_page)) in groups {
                    if size > CATALOGUE_CAP {
                        findings.push(finding(
                            WikiRule::CatalogueTooLarge,
                            &folder,
                            format!(
                                "The group has {size} pages, and the catalogue lists at most {CATALOGUE_CAP}. Split it into folders."
                            ),
                        ));
                    }
                    if folder != wiki && !has_group_page {
                        findings.push(finding(
                            WikiRule::MissingGroupPage,
                            &folder,
                            "The folder has no group page. Add a note with the folder's name and a summary.".to_string(),
                        ));
                    }
                }
                for path in self.notes_under(&d.sources_path()).await? {
                    self.check_source(&path, &mut findings).await?;
                    notes_checked += 1;
                }
            }
            None => {
                for path in self.notes_under(&VaultPath::root()).await? {
                    if self.journal_path.is_ancestor_of(&path)
                        || self.inbox_path.is_ancestor_of(&path)
                    {
                        continue;
                    }
                    let note = self.load_note(&path).await?;
                    if !self
                        .check_links(&note, &mut findings)
                        .await?
                        .linked_from_another
                    {
                        findings.push(orphan(&path));
                    }
                    notes_checked += 1;
                }
            }
        }
        findings.sort_by(|a, b| (a.rule, &a.path).cmp(&(b.rule, &b.path)));
        Ok(WikiReport {
            declared: declaration.is_some(),
            notes_checked,
            findings,
        })
    }

    /// The unresolved and ambiguous link rules. It returns what the orphan
    /// rule and the parent page rule need, so the caller decides on them.
    async fn check_links(
        &self,
        note: &NoteDetails,
        findings: &mut Vec<WikiFinding>,
    ) -> Result<NoteLinks, VaultError> {
        let path = &note.path;
        let linked_from_another = self
            .get_backlinks(path)
            .await?
            .iter()
            .any(|(entry, _)| !entry.path.is_like(path));
        let mut targets = Vec::new();
        let (_, links) = note.get_markdown_and_links();
        let mut seen = HashSet::new();
        for link in links {
            let LinkType::Note(target) = link.ltype else {
                continue;
            };
            if !seen.insert(link.raw_link.clone()) {
                continue;
            }
            let raw = &link.raw_link;
            match self.resolve_note_target(&target).await? {
                LinkResolution::Note(entry, _) => targets.push(entry.path),
                LinkResolution::Missing(_) => findings.push(finding(
                    WikiRule::UnresolvedLink,
                    path,
                    format!("The link \"{raw}\" points to no note."),
                )),
                LinkResolution::Ambiguous(hits) => findings.push(finding(
                    WikiRule::AmbiguousLink,
                    path,
                    format!("The link \"{raw}\" matches {} notes.", hits.len()),
                )),
            }
        }
        Ok(NoteLinks {
            linked_from_another,
            targets,
        })
    }

    /// The page rules: missing property, missing source and stale page.
    async fn check_page(
        &self,
        d: &WikiDeclaration,
        page: &NoteDetails,
        kind: PageKind,
        findings: &mut Vec<WikiFinding>,
    ) -> Result<(), VaultError> {
        let path = &page.path;
        if let Some(message) = NoteProperties::yaml_parse_problem(
            &page.raw_text,
            "The frontmatter does not parse, so no property can be read.",
        ) {
            // No property can be read from a block that does not parse.
            // One clear finding beats a "has no property" finding for each
            // required name, which would send the author looking for a
            // property that is there.
            findings.push(finding(WikiRule::MissingProperty, path, message));
            return Ok(());
        }
        let properties = page.get_properties();
        let is_group_page = kind == PageKind::Group;
        if is_group_page && value_of(&properties, PROP_SUMMARY).is_none() {
            findings.push(finding(
                WikiRule::MissingGroupPage,
                path,
                "The group page has no \"summary\" property.".to_string(),
            ));
        }
        if let Some(PropertyValue::Text(summary)) = value_of(&properties, PROP_SUMMARY) {
            let length = summary.chars().count();
            if length > CATALOGUE_SUMMARY_CHARS {
                findings.push(finding(
                    WikiRule::LongSummary,
                    path,
                    format!(
                        "The summary has {length} characters, and the catalogue shows {CATALOGUE_SUMMARY_CHARS}."
                    ),
                ));
            }
        }
        for name in &d.required_properties {
            // A group page and a parent page have no sources: they need a
            // summary and `updated` only. The missing summary of a group
            // page has its own rule above.
            let needed = match kind {
                PageKind::Plain => true,
                PageKind::Group => property_keys_match(name, PROP_UPDATED),
                PageKind::Parent => {
                    property_keys_match(name, PROP_UPDATED)
                        || property_keys_match(name, PROP_SUMMARY)
                }
            };
            if !needed {
                continue;
            }
            if value_of(&properties, name).is_none() {
                findings.push(finding(
                    WikiRule::MissingProperty,
                    path,
                    format!("The page has no \"{name}\" property."),
                ));
            }
        }
        let items = match value_of(&properties, PROP_SOURCES) {
            Some(PropertyValue::List(items)) => items.clone(),
            Some(PropertyValue::Text(item)) => vec![item.clone()],
            _ => Vec::new(),
        };
        if NoteProperties::new(&page.raw_text, FrontmatterFormat::Yaml)
            .has_non_scalar_items(PROP_SOURCES)
        {
            findings.push(finding(
                WikiRule::MissingSource,
                path,
                "The sources list has an item that is not quoted text. Write it as \"[[name]]\"."
                    .to_string(),
            ));
        }
        let updated = value_of(&properties, PROP_UPDATED);
        let mut seen = HashSet::new();
        for item in items {
            if !seen.insert(item.clone()) {
                continue;
            }
            let Some(target) = NoteTarget::from_wikilink(link_text(&item), path) else {
                findings.push(finding(
                    WikiRule::MissingSource,
                    path,
                    format!("The source \"{item}\" is not a note link."),
                ));
                continue;
            };
            let source = match self.resolve_note_target(&target).await? {
                LinkResolution::Note(entry, _) => entry.path,
                LinkResolution::Missing(_) => {
                    findings.push(finding(
                        WikiRule::MissingSource,
                        path,
                        format!("The source \"{item}\" names no note."),
                    ));
                    continue;
                }
                LinkResolution::Ambiguous(hits) => {
                    findings.push(finding(
                        WikiRule::AmbiguousLink,
                        path,
                        format!("The source \"{item}\" matches {} notes.", hits.len()),
                    ));
                    continue;
                }
            };
            let Some(updated) = updated else {
                continue;
            };
            let source_properties = self.get_properties(&source).await?;
            if let Some(ingested) = value_of(&source_properties, INGESTED_AT) {
                if is_stale(updated, ingested) {
                    findings.push(finding(
                        WikiRule::StalePage,
                        path,
                        format!(
                            "The source {source} was ingested after the page was last updated."
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// The source rules: source modified and unstamped.
    async fn check_source(
        &self,
        path: &VaultPath,
        findings: &mut Vec<WikiFinding>,
    ) -> Result<(), VaultError> {
        let text = self.get_note_text(path).await?;
        if !NoteProperties::new(&text, FrontmatterFormat::Yaml).parses() {
            findings.push(finding(
                WikiRule::SourceModified,
                path,
                "The source frontmatter does not parse, so its content_hash cannot be read."
                    .to_string(),
            ));
            return Ok(());
        }
        let properties = NoteDetails::properties_of(&text);
        match value_of(&properties, CONTENT_HASH) {
            Some(PropertyValue::Text(hash)) => {
                if *hash != body_hash(&text) {
                    findings.push(finding(
                        WikiRule::SourceModified,
                        path,
                        "The source text no longer matches its content_hash.".to_string(),
                    ));
                }
            }
            _ => findings.push(finding(
                WikiRule::Unstamped,
                path,
                "The source has no content_hash, so a change to it cannot be found.".to_string(),
            )),
        }
        Ok(())
    }

    /// The notes under the wiki folder, sorted by path, without the declared
    /// log and schema notes. A missing wiki folder gives an empty list.
    async fn wiki_pages(&self, d: &WikiDeclaration) -> Result<Vec<VaultPath>, VaultError> {
        let (log, schema) = (d.log_path(), d.schema_path());
        let mut pages = self.notes_under(&d.wiki_path()).await?;
        pages.retain(|p| !p.is_like(&log) && !p.is_like(&schema));
        Ok(pages)
    }

    /// Every note under `folder`, at any depth, sorted by path. A missing
    /// folder gives an empty list.
    async fn notes_under(&self, folder: &VaultPath) -> Result<Vec<VaultPath>, VaultError> {
        if !self.exists(folder).await {
            return Ok(Vec::new());
        }
        let options = VaultBrowseOptionsBuilder::new(folder)
            .recursive(true)
            .build();
        let mut notes: Vec<VaultPath> = self
            .browse_vault(options)
            .await?
            .into_iter()
            .filter(|e| matches!(e.rtype, ResultType::Note(_)))
            .map(|e| e.path)
            .collect();
        notes.sort();
        Ok(notes)
    }

    /// Stamps one note. A note whose frontmatter does not parse, or parses but
    /// refuses the property edit, is left alone. A read or write error is
    /// still an error.
    async fn stamp_note(
        &self,
        path: &VaultPath,
        today: chrono::NaiveDate,
    ) -> Result<Stamp, VaultError> {
        let _guard = self.lock_note(path).await;
        let text = nfs::to_lf(&self.get_note_text(path).await?);
        if !NoteProperties::new(&text, FrontmatterFormat::Yaml).parses() {
            return Ok(Stamp::BrokenFrontmatter);
        }
        let properties = NoteDetails::properties_of(text.clone());
        if value_of(&properties, CONTENT_HASH).is_some() {
            return Ok(Stamp::AlreadyStamped);
        }
        let hash = PropertyValue::Text(body_hash(&text));
        // Both edits happen in memory. A refusal returns before anything is
        // written, so the file stays as it was.
        let set = |text: &str, key: &str, value: &PropertyValue| {
            NoteProperties::new(text, FrontmatterFormat::Yaml).set(key, value)
        };
        let refused = |key: &str, e| match Self::frontmatter_error(path, key, e) {
            VaultError::InvalidProperty { .. } => Ok(Stamp::Uneditable(key.to_string())),
            other => Err(other),
        };
        let mut updated = match set(&text, CONTENT_HASH, &hash) {
            Ok(t) => t,
            Err(e) => return refused(CONTENT_HASH, e),
        };
        if value_of(&properties, INGESTED_AT).is_none() {
            updated = match set(&updated, INGESTED_AT, &PropertyValue::Date(today)) {
                Ok(t) => t,
                Err(e) => return refused(INGESTED_AT, e),
            };
        }
        self.save_note_unchecked(path, updated).await?;
        Ok(Stamp::Written)
    }
}

/// What the page rules of [`NoteVault::wiki_check`] see in a wiki page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageKind {
    /// An ordinary page.
    Plain,
    /// The group page of a subfolder, `<wiki>/<f>/<f>`.
    Group,
    /// A page at the top of the wiki folder that links a group page, such
    /// as the old group page of a split.
    Parent,
}

/// What [`NoteVault::check_links`] found in one note.
struct NoteLinks {
    /// Whether another note links to it.
    linked_from_another: bool,
    /// The notes its links lead to. Ambiguous and missing links are left out.
    targets: Vec<VaultPath>,
}

/// Whether `page` is a parent page: it lies directly in `wiki`, and one of
/// `targets`, the notes it links to, is a group page.
fn is_parent_page(wiki: &VaultPath, page: &VaultPath, targets: &[VaultPath]) -> bool {
    page.get_parent_path().0.is_like(wiki) && targets.iter().any(|t| group_page_of(wiki, t))
}

fn orphan(path: &VaultPath) -> WikiFinding {
    finding(
        WikiRule::Orphan,
        path,
        "No other note links to this note.".to_string(),
    )
}

/// What [`NoteVault::stamp_note`] did with one note.
enum Stamp {
    Written,
    AlreadyStamped,
    BrokenFrontmatter,
    /// The frontmatter parses but refused an edit of this property.
    Uneditable(String),
}

fn finding(rule: WikiRule, path: &VaultPath, message: String) -> WikiFinding {
    WikiFinding {
        rule,
        severity: rule.severity(),
        path: path.clone(),
        message,
    }
}

/// The value of property `key`, matched case-insensitively. A key with no
/// value counts as absent.
fn value_of<'a>(properties: &'a [PropertyEntry], key: &str) -> Option<&'a PropertyValue> {
    properties
        .iter()
        .find(|(k, _)| crate::note::property_keys_match(k, key))
        .and_then(|(_, v)| v.as_ref())
}

/// The link target in a `sources` item: the text inside `[[` and `]]`, with
/// any `|alias` cut off. An item without the brackets stays as it is.
fn link_text(item: &str) -> &str {
    let item = item.trim();
    let inner = item
        .strip_prefix("[[")
        .and_then(|s| s.strip_suffix("]]"))
        .unwrap_or(item);
    inner.split('|').next().unwrap_or(inner)
}

fn invalid(detail: String) -> VaultError {
    VaultError::InvalidWikiDeclaration {
        message: format!("Invalid .kimun/wiki.toml: {detail}"),
    }
}

/// The text value of property `key`, cut to the catalogue summary length.
fn text_property(properties: &[PropertyEntry], key: &str) -> Option<String> {
    match value_of(properties, key) {
        Some(PropertyValue::Text(t)) => Some(cut_text(t, CATALOGUE_SUMMARY_CHARS)),
        _ => None,
    }
}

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
pub(crate) fn group_page_of(wiki: &VaultPath, page: &VaultPath) -> bool {
    let folder = group_folder_of(wiki, page);
    !folder.is_like(wiki)
        && page.is_like(&folder.append(&VaultPath::note_path_from(folder.get_name())))
}
